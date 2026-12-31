// Takes the sound every other app plays, silences the original, and plays it
// again without the voice. Works through a Core Audio process tap (macOS 14.2).
import AVFoundation
import AudioToolbox
import CoreAudio
import os

/// Stereo sound addressed by its position since the start. One thread writes, another reads.
final class Ring {
    private let size: Int
    private var left: [Float]
    private var right: [Float]
    private var end = 0
    private let lock = OSAllocatedUnfairLock()

    init(size: Int) {
        self.size = size
        left = [Float](repeating: 0, count: size)
        right = left
    }

    var written: Int { lock.withLockUnchecked { end } }

    func write(_ count: Int, _ sample: (Int) -> (Float, Float)) {
        lock.withLockUnchecked {
            for i in 0..<count { (left[(end + i) % size], right[(end + i) % size]) = sample(i) }
            end += count
        }
    }

    /// Calls `take` for each sample. Sound that is not there yet, or already gone, is silence.
    func read(from start: Int, _ count: Int, _ take: (Int, Float, Float) -> Void) {
        lock.withLockUnchecked {
            for i in 0..<count {
                let at = start + i
                if at >= 0, at < end, at >= end - size {
                    take(i, left[at % size], right[at % size])
                } else {
                    take(i, 0, 0)
                }
            }
        }
    }
}

/// Changes the sample rate of a stream that arrives in pieces.
final class Resampler {
    private let converter: AVAudioConverter
    private let from: AVAudioFormat
    private let to: AVAudioFormat

    init(from: Double, to: Double) throws {
        self.from = AVAudioFormat(standardFormatWithSampleRate: from, channels: 2)!
        self.to = AVAudioFormat(standardFormatWithSampleRate: to, channels: 2)!
        guard let converter = AVAudioConverter(from: self.from, to: self.to) else {
            throw Failure("Cannot convert from \(from) to \(to) Hz.")
        }
        converter.primeMethod = .none
        self.converter = converter
    }

    func convert(_ sound: Stereo) throws -> Stereo {
        let count = sound.left.count
        guard count > 0 else { return ([], []) }
        let input = AVAudioPCMBuffer(pcmFormat: from, frameCapacity: AVAudioFrameCount(count))!
        input.frameLength = AVAudioFrameCount(count)
        input.floatChannelData![0].update(from: sound.left, count: count)
        input.floatChannelData![1].update(from: sound.right, count: count)
        let room = Double(count) * to.sampleRate / from.sampleRate + 1024
        let output = AVAudioPCMBuffer(pcmFormat: to, frameCapacity: AVAudioFrameCount(room))!
        var given = false
        var problem: NSError?
        converter.convert(to: output, error: &problem) { _, status in
            status.pointee = given ? .noDataNow : .haveData
            defer { given = true }
            return given ? nil : input
        }
        if let problem { throw problem }
        let frames = Int(output.frameLength)
        let data = output.floatChannelData!
        return (Array(UnsafeBufferPointer(start: data[0], count: frames)),
                Array(UnsafeBufferPointer(start: data[1], count: frames)))
    }
}

func check(_ status: OSStatus, _ what: String) throws {
    if status != noErr { throw Failure("\(what) failed (\(status)).") }
}

func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal,
                               mElement: kAudioObjectPropertyElementMain)
}

let system = AudioObjectID(kAudioObjectSystemObject)

func defaultOutput() throws -> AudioObjectID {
    var where_ = address(kAudioHardwarePropertyDefaultOutputDevice)
    var device = AudioObjectID(kAudioObjectUnknown)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    try check(AudioObjectGetPropertyData(system, &where_, 0, nil, &size, &device), "Finding the sound output")
    if device == kAudioObjectUnknown { throw Failure("This Mac has no sound output.") }
    return device
}

private func uid(of device: AudioObjectID) throws -> String {
    var where_ = address(kAudioDevicePropertyDeviceUID)
    var name: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    try check(AudioObjectGetPropertyData(device, &where_, 0, nil, &size, &name), "Reading the sound output")
    return name!.takeRetainedValue() as String
}

private func ownProcess() throws -> AudioObjectID {
    var where_ = address(kAudioHardwarePropertyTranslatePIDToProcessObject)
    var pid = ProcessInfo.processInfo.processIdentifier
    var object = AudioObjectID(kAudioObjectUnknown)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    try check(AudioObjectGetPropertyData(system, &where_, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &object),
              "Finding this process")
    // Without this the tap would record and silence what we play.
    if object == kAudioObjectUnknown { throw Failure("macOS does not know this process yet.") }
    return object
}

func sampleRate(of device: AudioObjectID) throws -> Double {
    var rate = 0.0
    var size = UInt32(MemoryLayout<Double>.size)
    var where_ = address(kAudioDevicePropertyNominalSampleRate)
    try check(AudioObjectGetPropertyData(device, &where_, 0, nil, &size, &rate), "Reading the sample rate")
    return rate
}

/// Whether any other app has its sound running. It may still be playing silence.
func othersPlay() -> Bool {
    var list = address(kAudioHardwarePropertyProcessObjectList), size: UInt32 = 0
    guard let own = try? ownProcess(), AudioObjectGetPropertyDataSize(system, &list, 0, nil, &size) == noErr else { return false }
    var processes = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(system, &list, 0, nil, &size, &processes) == noErr else { return false }
    return processes.contains { process in
        var running: UInt32 = 0, bytes = UInt32(4), where_ = address(kAudioProcessPropertyIsRunningOutput)
        return process != own && AudioObjectGetPropertyData(process, &where_, 0, nil, &bytes, &running) == noErr && running != 0
    }
}

/// Seconds on a clock that stands still while the Mac sleeps.
func uptime() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e9 }

final class Live {
    /// Seconds between a sound being played by the app and being heard.
    let delay: Double
    let device: AudioObjectID
    /// Of the output. Everything must start again if it changes.
    private(set) var rate = 0.0
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var aggregate = AudioObjectID(kAudioObjectUnknown)
    private var io: AudioDeviceIOProcID?
    private let queue = DispatchQueue(label: "lytra.vocals.io", qos: .userInteractive)
    private let stopping = OSAllocatedUnfairLock(initialState: false)
    private let done = DispatchSemaphore(value: 0)
    private let heard = OSAllocatedUnfairLock(initialState: false)
    private let missed = OSAllocatedUnfairLock(initialState: 0)
    private let lastPlayed = OSAllocatedUnfairLock(initialState: uptime())
    private let lastSound = OSAllocatedUnfairLock(initialState: uptime())
    private let slowest = OSAllocatedUnfairLock(initialState: 0.0)

    /// Where in the processed sound the output is, and when that is heard.
    private let heardAt = OSAllocatedUnfairLock<(index: Int, host: UInt64)?>(initialState: nil)
    /// Processed sound before this is not played: the person skipped it.
    private let playFrom = OSAllocatedUnfairLock(initialState: 0)
    private var capturedNow: () -> Int = { 0 }
    private let firstSound = OSAllocatedUnfairLock<Int?>(initialState: nil)
    /// Gets each piece of processed sound, with where it starts in seconds: the
    /// voice that was removed and what is left, both as mono at 44.1 kHz.
    private let listener = OSAllocatedUnfairLock<((Double, [Float], [Float]) -> Void)?>(uncheckedState: nil)

    func listen(_ to: ((Double, [Float], [Float]) -> Void)?) { listener.withLockUnchecked { $0 = to } }

    /// What is heard at a time of the Mac's clock, in seconds from the start of the processed sound.
    func position(at host: UInt64) -> Double? {
        guard let (index, then) = heardAt.withLock({ $0 }) else { return nil }
        let apart = Double(AudioConvertHostTimeToNanos(max(host, then) - min(host, then))) / 1e9
        return Double(index) / rate + (host < then ? -apart : apart)
    }

    /// Where the first sound that is not silence will be heard.
    var firstSoundAt: Double? { firstSound.withLock { $0 }.map { Double($0) / rate } }

    /// Leaves out all sound from before `ago` seconds that is not heard yet.
    func skip(_ ago: Double) {
        let from = capturedNow() - Int(ago * rate)
        playFrom.withLock { $0 = max($0, from) }
    }

    /// Whether anything but silence has arrived. Without permission macOS sends only zeros.
    var hasHeardSound: Bool { heard.withLock { $0 } }
    /// Samples that were not ready in time.
    var missedSamples: Int { missed.withLock { $0 } }
    /// Seconds since the output last asked for sound. It asks all the time, also in silence.
    var sinceLastPlayed: Double { uptime() - lastPlayed.withLock { $0 } }
    /// Seconds since anything but silence arrived, or since the start.
    var silentFor: Double { uptime() - lastSound.withLock { $0 } }
    /// The longest that a recent hop took the model, in seconds.
    var slowestHop: Double { slowest.withLock { $0 } }

    /// `ahead` is extra delay, so that what comes next is known that much earlier.
    init(model: VoiceModel, hop: Int, modelTime: Double, ahead: Double, failed: @escaping (Error) -> Void) throws {
        device = try defaultOutput()
        let output = try uid(of: device)

        let description = CATapDescription(stereoGlobalTapButExcludeProcesses: [try ownProcess()])
        description.name = "Lytra"
        description.isPrivate = true
        // The original comes back by itself if this program stops reading.
        description.muteBehavior = .mutedWhenTapped

        let remover = Remover(window: model.window, hop: hop, separate: model.voice)
        delay = Double(remover.delay) / VoiceModel.sampleRate + modelTime * 1.5 + 0.15 + ahead

        try check(AudioHardwareCreateProcessTap(description, &tap), "Listening to other apps")
        do {
            try start(description.uuid, output, remover, failed)
        } catch {
            close()
            throw error
        }
    }

    private func start(_ id: UUID, _ output: String, _ remover: Remover, _ failed: @escaping (Error) -> Void) throws {
        var format = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        var where_ = address(kAudioTapPropertyFormat)
        try check(AudioObjectGetPropertyData(tap, &where_, 0, nil, &size, &format), "Reading the sound format")
        guard format.mFormatFlags & kAudioFormatFlagIsFloat != 0, format.mBitsPerChannel == 32,
              format.mChannelsPerFrame == 2 else { throw Failure("Unexpected sound format.") }

        let settings: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Lytra",
            kAudioAggregateDeviceUIDKey: "com.ghigog.lytra.\(UUID().uuidString)",
            kAudioAggregateDeviceMainSubDeviceKey: output,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceSubDeviceListKey: [[kAudioSubDeviceUIDKey: output]],
            kAudioAggregateDeviceTapListKey: [
                [kAudioSubTapUIDKey: id.uuidString, kAudioSubTapDriftCompensationKey: true],
            ],
        ]
        try check(AudioHardwareCreateAggregateDevice(settings as CFDictionary, &aggregate), "Preparing the sound output")

        rate = try sampleRate(of: aggregate)

        let captured = Ring(size: Int(rate * 40)), cleaned = Ring(size: Int(rate * 40))
        let toModel = try Resampler(from: rate, to: VoiceModel.sampleRate)
        let toOutput = try Resampler(from: VoiceModel.sampleRate, to: rate)
        // `cleaned` starts with the oldest sound that a hop returns, which is
        // from before the start by the lookahead.
        let early = Int(Double(Remover.lookahead + Remover.fade) / VoiceModel.sampleRate * rate)
        let behind = Int(delay * rate) - early
        let sound = heard, gaps = missed, latest = lastPlayed, arrived = lastSound, longest = slowest
        let second = Int(rate)
        capturedNow = { captured.written + early }
        let wantedFrom = playFrom
        let clock = heardAt, first = firstSound, listener = listener, outputRate = rate

        let thread = Thread { [stopping, done] in
            defer { done.signal() }
            var next = 0
            var waiting: Stereo = ([], [])
            do {
                while !stopping.withLock({ $0 }) {
                    let count = min(captured.written - next, second)
                    if count < 256 { Thread.sleep(forTimeInterval: 0.005); continue }
                    var piece: Stereo = ([], [])
                    piece.left.reserveCapacity(count)
                    piece.right.reserveCapacity(count)
                    for _ in stride(from: 0, to: count, by: 512) {
                        let part = min(512, count - piece.left.count)
                        captured.read(from: next, part) { _, l, r in piece.left.append(l); piece.right.append(r) }
                        next += part
                    }
                    let converted = try toModel.convert(piece)
                    waiting.left += converted.left
                    waiting.right += converted.right
                    while waiting.left.count >= remover.hop {
                        let hop = remover.hop
                        let began = uptime()
                        Stall.ifAsked()
                        let (left, out) = try autoreleasepool {
                            let left = try remover.process((Array(waiting.left[..<hop]), Array(waiting.right[..<hop])))
                            return (left, try toOutput.convert(left))
                        }
                        let start = Double(cleaned.written) / outputRate
                        let took = uptime() - began
                        Trace.hop(Array(waiting.left[..<hop]), out.left, took)
                        // Falls slowly, so that one slow hop is remembered for a while.
                        longest.withLock { $0 = max(took, $0 * 0.9) }
                        waiting.left.removeFirst(hop)
                        waiting.right.removeFirst(hop)
                        // In small pieces, so that playback never waits long for the lock.
                        for at in stride(from: 0, to: out.left.count, by: 512) {
                            cleaned.write(min(512, out.left.count - at)) { (out.left[at + $0], out.right[at + $0]) }
                        }
                        if let (heard, host) = clock.withLock({ $0 }) {
                            Voice.tell(remover.removed, in: start - Double(heard) / outputRate - secondsSince(host))
                        }
                        if let listen = listener.withLockUnchecked({ $0 }) {
                            listen(start, remover.removed, zip(left.left, left.right).map { ($0 + $1) / 2 })
                        }
                    }
                }
            } catch {
                failed(error)
            }
        }
        thread.qualityOfService = .userInitiated
        thread.stackSize = 8 << 20

        var played = 0
        try check(AudioDeviceCreateIOProcIDWithBlock(&io, aggregate, queue) { _, input, _, output, outputTime in
            let inputs = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
            let outputs = UnsafeMutableAudioBufferListPointer(output)
            latest.withLock { $0 = uptime() }
            // The output device's own inputs, if any, come before the tap.
            guard let tapped = inputs.last, let from = tapped.mData?.assumingMemoryBound(to: Float.self) else { return }
            let frames = Int(tapped.mDataByteSize) / 8
            var loud = false
            let before = captured.written
            let deaf = Deaf.now
            captured.write(frames) {
                let pair = deaf ? (0, 0) : (from[$0 * 2], from[$0 * 2 + 1])
                loud = loud || pair.0 != 0 || pair.1 != 0
                return pair
            }
            if loud {
                sound.withLock { $0 = true }
                first.withLock { $0 = $0 ?? before + early }
                arrived.withLock { $0 = uptime() }
            }

            for buffer in outputs { memset(buffer.mData, 0, Int(buffer.mDataByteSize)) }
            guard let first = outputs.first, let to = first.mData?.assumingMemoryBound(to: Float.self) else { return }
            let channels = Int(first.mNumberChannels)
            let other = channels == 1 && outputs.count > 1 ? outputs[1].mData?.assumingMemoryBound(to: Float.self) : nil
            let start = played - behind
            let time = outputTime.pointee
            if time.mFlags.contains(.hostTimeValid) { clock.withLock { $0 = (start, time.mHostTime) } }
            let late = start + frames - max(cleaned.written, start)
            if start >= 0, late > 0 { gaps.withLock { $0 += late } }
            let skipTo = wantedFrom.withLock { $0 } - start
            cleaned.read(from: start, min(frames, Int(first.mDataByteSize) / (4 * channels))) { i, l, r in
                if i < skipTo { return } // it is silent already
                to[i * channels] = l
                if channels > 1 { to[i * channels + 1] = r } else { other?[i] = r }
            }
            Trace.played(to, frames * channels, captured.written, cleaned.written, start)
            played += frames
        }, "Preparing playback")
        thread.start()
        started = true
        try check(AudioDeviceStart(aggregate, io), "Starting playback")
    }

    private var started = false

    /// Gives the original sound back, then waits for the last hop. False if that
    /// does not end, which means that the model hangs.
    @discardableResult
    func close() -> Bool {
        if let io {
            AudioDeviceStop(aggregate, io)
            AudioDeviceDestroyIOProcID(aggregate, io)
        }
        io = nil
        if aggregate != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(aggregate) }
        if tap != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tap) }
        aggregate = AudioObjectID(kAudioObjectUnknown)
        tap = AudioObjectID(kAudioObjectUnknown)
        guard started else { return true }
        started = false
        stopping.withLock { $0 = true }
        return done.wait(timeout: .now() + 8) == .success
    }
}

private func secondsSince(_ host: UInt64) -> Double {
    let now = mach_absolute_time()
    let apart = Double(AudioConvertHostTimeToNanos(max(host, now) - min(host, now))) / 1e9
    return host < now ? apart : -apart
}

/// Tells the app how loud the voice is, for lining the lyrics up with it.
enum Voice {
    private static let step = Int(VoiceModel.sampleRate / 10)

    /// `ahead` is how many seconds from now the voice begins to be heard, or would be.
    static func tell(_ voice: [Float], in ahead: Double) {
        let levels = stride(from: 0, to: voice.count - step + 1, by: step).map { at in
            let power = voice[at..<(at + step)].reduce(0) { $0 + $1 * $1 } / Float(step)
            return power.isFinite ? Int((10 * log10(power + 1e-9)).rounded()) : -90
        }
        reportLater { ["state": "voice", "ahead": Int(ahead * 1000), "levels": levels] }
    }
}

/// For testing: LYTRA_VOCALS_STALL=20:4 holds the model up once, for 4 seconds, 20 seconds after the start.
enum Stall {
    private static let plan = ProcessInfo.processInfo.environment["LYTRA_VOCALS_STALL"]?.split(separator: ":").compactMap { Double($0) }
    private static let start = uptime()
    nonisolated(unsafe) private static var over = false

    static func ifAsked() {
        guard let plan, plan.count == 2, !over, uptime() - start > plan[0] else { return }
        over = true
        Thread.sleep(forTimeInterval: plan[1])
    }
}

/// For testing: LYTRA_VOCALS_DEAF=20 makes the capture go silent 20 seconds after
/// the start, until it is made again. macOS does that by itself now and then.
enum Deaf {
    private static let at = ProcessInfo.processInfo.environment["LYTRA_VOCALS_DEAF"].flatMap { Double($0) }
    private static let start = uptime()
    private static let cured = OSAllocatedUnfairLock(initialState: false)

    static var now: Bool {
        guard let at else { return false }
        return uptime() - start > at && !cured.withLock { $0 }
    }
    static func rebuilt() { if now { cured.withLock { $0 = true } } }
}

/// For testing: with LYTRA_VOCALS_TRACE set, reports how loud the sound is at each stage.
enum Trace {
    static let on = ProcessInfo.processInfo.environment["LYTRA_VOCALS_TRACE"] != nil
    private static let begin = uptime()
    // Only used by the output's own queue.
    nonisolated(unsafe) private static var sum: Float = 0
    nonisolated(unsafe) private static var count = 0

    private static func text(_ x: Double) -> String { String(format: "%.4f", x) }

    static func hop(_ mix: [Float], _ out: [Float], _ took: Double) {
        guard on else { return }
        let level = { (x: [Float]) in text(Double(x.reduce(0) { $0 + $1 * $1 } / Float(max(x.count, 1))).squareRoot()) }
        report(["state": "trace-hop", "at": text(uptime() - begin), "in": level(mix), "out": level(out), "took": text(took)])
    }

    static func played(_ sound: UnsafePointer<Float>, _ samples: Int, _ captured: Int, _ cleaned: Int, _ start: Int) {
        guard on else { return }
        for i in 0..<samples { sum += sound[i] * sound[i] }
        count += samples
        guard count >= 96_000 else { return }
        report(["state": "trace-played", "at": text(uptime() - begin), "level": text(Double(sum / Float(count)).squareRoot()),
                "captured": captured, "cleaned": cleaned, "start": start])
        (sum, count) = (0, 0)
    }
}
