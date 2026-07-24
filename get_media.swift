import Foundation

// Queries the private MediaRemote framework for the system-wide "Now Playing" session
// (the same source Control Center reads from), so we detect whatever app currently owns
// playback - Spotify, Apple Music, TIDAL, a browser tab, anything - not just
// AppleScript-scriptable apps.

guard let handle = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_NOW) else {
    print("ERROR::dlopen failed")
    exit(1)
}

typealias GetNowPlayingInfoFn = @convention(c) (DispatchQueue, @escaping ([String: Any]) -> Void) -> Void
typealias GetIsPlayingFn = @convention(c) (DispatchQueue, @escaping (Bool) -> Void) -> Void

guard let getInfoSym = dlsym(handle, "MRMediaRemoteGetNowPlayingInfo"),
      let getPlayingSym = dlsym(handle, "MRMediaRemoteGetNowPlayingApplicationIsPlaying") else {
    print("ERROR::missing MediaRemote symbols")
    exit(1)
}

let getNowPlayingInfo = unsafeBitCast(getInfoSym, to: GetNowPlayingInfoFn.self)
let getIsPlaying = unsafeBitCast(getPlayingSym, to: GetIsPlayingFn.self)

let queue = DispatchQueue(label: "com.lytra.mediaremote")

var info: [String: Any] = [:]
let infoSem = DispatchSemaphore(value: 0)
getNowPlayingInfo(queue) { result in
    info = result
    infoSem.signal()
}
if infoSem.wait(timeout: .now() + 2.0) == .timedOut || info.isEmpty {
    print("NONE")
    exit(0)
}

var isPlaying = false
let playingSem = DispatchSemaphore(value: 0)
getIsPlaying(queue) { result in
    isPlaying = result
    playingSem.signal()
}
_ = playingSem.wait(timeout: .now() + 2.0)

let artist = (info["kMRMediaRemoteNowPlayingInfoArtist"] as? String) ?? ""
let title = (info["kMRMediaRemoteNowPlayingInfoTitle"] as? String) ?? ""
let album = (info["kMRMediaRemoteNowPlayingInfoAlbum"] as? String) ?? ""
let duration = (info["kMRMediaRemoteNowPlayingInfoDuration"] as? Double) ?? 0.0
let elapsed = (info["kMRMediaRemoteNowPlayingInfoElapsedTime"] as? Double) ?? 0.0
let rate = (info["kMRMediaRemoteNowPlayingInfoPlaybackRate"] as? Double) ?? (isPlaying ? 1.0 : 0.0)
let timestamp = info["kMRMediaRemoteNowPlayingInfoTimestamp"] as? Date

if title.isEmpty {
    print("NONE")
    exit(0)
}

// Reconcile position: the dict gives a snapshot of elapsed time as of `timestamp`, so we
// project forward by however long has passed since then (mirrors the Windows SMTC
// reconciliation math in get_media.ps1).
var position = elapsed
if let ts = timestamp {
    position += Date().timeIntervalSince(ts) * rate
}
position = max(0, min(position, duration))

func sanitize(_ s: String) -> String {
    return s.replacingOccurrences(of: "::", with: ":").replacingOccurrences(of: "\n", with: " ")
}

print("\(sanitize(artist))::\(sanitize(title))::\(sanitize(album))::\(position)::\(duration)::\(isPlaying)")
