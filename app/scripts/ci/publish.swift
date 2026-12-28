// Pretends to be a music player: plays silence and publishes a song.
import AVFoundation
import AppKit
import MediaPlayer

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

let engine = AVAudioEngine()
let player = AVAudioPlayerNode()
let format = AVAudioFormat(standardFormatWithSampleRate: 44100, channels: 2)!
let silence = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44100)!
silence.frameLength = 44100
engine.attach(player)
engine.connect(player, to: engine.mainMixerNode, format: format)
do {
    try engine.start()
    player.scheduleBuffer(silence, at: nil, options: .loops)
    player.play()
} catch {
    print("publish: no sound output: \(error)")
}

let commands = MPRemoteCommandCenter.shared()
commands.playCommand.addTarget { _ in .success }
commands.pauseCommand.addTarget { _ in .success }
let center = MPNowPlayingInfoCenter.default()
center.nowPlayingInfo = [
    MPMediaItemPropertyTitle: "Glasshouse Tide",
    MPMediaItemPropertyArtist: "The Paper Lanterns",
    MPMediaItemPropertyPlaybackDuration: 200.0,
    MPNowPlayingInfoPropertyElapsedPlaybackTime: 12.0,
    MPNowPlayingInfoPropertyPlaybackRate: 1.0,
]
center.playbackState = .playing
app.run()
