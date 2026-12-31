// Sends what the app needs to score singing: the original singer's voice, what
// is played instead, and what the microphone hears, all as 16 kHz mono sound on
// one timeline that counts what is heard. Nothing is stored.
import AVFoundation
import CoreAudio
import os

private let sentRate = 16_000.0

/// 16-bit samples as text.
private func encode(_ sound: [Float]) -> String {
    sound.map { Int16(max(-1, min(1, $0)) * 32_767).littleEndian }.withUnsafeBytes { Data($0).base64EncodedString() }
}

private func property<T>(_ selector: AudioObjectPropertySelector, of device: AudioObjectID, _ value: T,
                         scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> T? {
    var where_ = AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    var value = value
    var size = UInt32(MemoryLayout<T>.size)
    return withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(device, &where_, 0, nil, &size, $0) } == noErr
        ? value : nil
}

private func hasInput(_ device: AudioObjectID) -> Bool {
    var where_ = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreams, mScope: kAudioObjectPropertyScopeInput,
                                            mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    return AudioObjectGetPropertyDataSize(device, &where_, 0, nil, &size) == noErr && size > 0
}

/// The person's microphone, except one in Bluetooth headphones: using that makes
/// macOS play everything in telephone quality. Then the Mac's own, if it has one.
private func bestMicrophone() -> AudioObjectID? {
    let chosen = property(kAudioHardwarePropertyDefaultInputDevice, of: system, AudioObjectID(kAudioObjectUnknown))
        .flatMap { $0 == kAudioObjectUnknown ? nil : $0 }
    let transport = chosen.flatMap { property(kAudioDevicePropertyTransportType, of: $0, UInt32(0)) }
    if let chosen, transport != kAudioDeviceTransportTypeBluetooth, transport != kAudioDeviceTransportTypeBluetoothLE {
        return chosen
    }
    var where_ = address(kAudioHardwarePropertyDevices)
    var size: UInt32 = 0
    AudioObjectGetPropertyDataSize(system, &where_, 0, nil, &size)
    var devices = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
    AudioObjectGetPropertyData(system, &where_, 0, nil, &size, &devices)
    return devices.first {
        hasInput($0) && property(kAudioDevicePropertyTransportType, of: $0, UInt32(0)) == kAudioDeviceTransportTypeBuiltIn
    } ?? chosen
}

/// Hands over what a microphone hears, with the time on the Mac's clock.
private final class Microphone {
    let device: AudioObjectID
    let rate: Double
    private var io: AudioDeviceIOProcID?
    private let queue = DispatchQueue(label: "lytra.vocals.microphone", qos: .userInitiated)

    init(_ device: AudioObjectID, _ heard: @escaping (UInt64, [Float]) -> Void) throws {
        self.device = device
        rate = try sampleRate(of: device)
        try check(AudioDeviceCreateIOProcIDWithBlock(&io, device, queue) { _, input, time, _, _ in
            let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
            guard let first = buffers.first, first.mNumberChannels > 0,
                  let data = first.mData?.assumingMemoryBound(to: Float.self) else { return }
            let channels = Int(first.mNumberChannels)
            let frames = Int(first.mDataByteSize) / 4 / channels
            // Someone's microphone may be on any of the channels.
            heard(time.pointee.mHostTime, (0..<frames).map { frame in
                (0..<channels).reduce(Float(0)) { $0 + data[frame * channels + $1] } / Float(channels)
            })
        }, "Preparing the microphone")
        do {
            try check(AudioDeviceStart(device, io), "Starting the microphone")
        } catch {
            stop()
            throw error
        }
    }

    func stop() {
        guard let io else { return }
        AudioDeviceStop(device, io)
        AudioDeviceDestroyIOProcID(device, io)
        self.io = nil
        queue.sync {} // nothing is handed over after this
    }
}

/// For testing: LYTRA_SINGER=<file> adds a recording to what the microphone
/// hears, from the moment the first sound is heard. 16 kHz mono 32-bit floats.
private let recordedSinger: [Float] = ProcessInfo.processInfo.environment["LYTRA_SINGER"]
    .flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0)) }
    .map { data in data.withUnsafeBytes { Array($0.bindMemory(to: Float.self)) } } ?? []

/// Use from the main thread.
final class Scoring {
    private var wanted = false
    private var live: Live?
    private var microphone: Microphone?

    func want(_ on: Bool) {
        guard on != wanted else { return }
        wanted = on
        if !on { return stop() }
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: start()
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { _ in DispatchQueue.main.async { if self.wanted { self.start() } } }
        default: start()
        }
    }

    /// The sound to listen to, which changes with the output.
    func follow(_ live: Live?) {
        stop()
        self.live = live
        if wanted { start() }
    }

    /// Follows the person to another microphone. Call now and then.
    func checkMicrophone() {
        guard let now = microphone, let best = bestMicrophone() else { return }
        if best != now.device || (try? sampleRate(of: best)) ?? now.rate != now.rate { stop(); start() }
    }

    private func stop() {
        microphone?.stop()
        microphone = nil
        live?.listen(nil)
    }

    private func start() {
        guard let live, microphone == nil else { return }
        let status = AVCaptureDevice.authorizationStatus(for: .audio)
        if status == .notDetermined { return } // `want` is asking
        do {
            guard status == .authorized else {
                throw Failure("Allow Lytra in System Settings, Privacy & Security, Microphone.")
            }
            guard let device = bestMicrophone() else { throw Failure("No microphone found.") }
            microphone = try listen(to: device, live)
            try sendOriginal(of: live)
            var name: Unmanaged<CFString>?
            name = property(kAudioObjectPropertyName, of: device, name) ?? nil
            report(["state": "microphone", "name": name.map { $0.takeRetainedValue() as String } ?? "Microphone"])
        } catch {
            stop()
            report(["state": "noMicrophone", "message": (error as? Failure)?.description ?? error.localizedDescription])
        }
    }

    private func sendOriginal(of live: Live) throws {
        let resampler = try Resampler(from: VoiceModel.sampleRate, to: sentRate)
        live.listen { start, voice, played in
            guard let sound = try? resampler.convert((voice, played)) else { return }
            reportLater {
                ["state": "original", "at": Int(start * sentRate), "voice": encode(sound.left), "played": encode(sound.right)]
            }
        }
    }

    private func listen(to device: AudioObjectID, _ live: Live) throws -> Microphone {
        let resampler = try Resampler(from: try sampleRate(of: device), to: sentRate)
        let rate = try sampleRate(of: device)
        var waiting: [Float] = []
        return try Microphone(device) { host, sound in
            let already = Double(waiting.count) / rate
            waiting += sound
            guard Double(waiting.count) >= rate / 10, let now = live.position(at: host),
                  let heard = try? resampler.convert((waiting, waiting)) else { return }
            waiting = []
            let start = now - already
            var samples = heard.left
            if !recordedSinger.isEmpty, let first = live.firstSoundAt {
                for i in samples.indices {
                    let at = Int((start - first) * sentRate) + i
                    if recordedSinger.indices.contains(at) { samples[i] += recordedSinger[at] }
                }
            }
            reportLater { ["state": "singer", "at": Int((start * sentRate).rounded()), "sound": encode(samples)] }
        }
    }
}
