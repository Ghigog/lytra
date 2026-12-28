// Lytra's helper for removing vocals. Reports what it does as JSON lines.
//
//   lytra-vocals <model.mlpackage>                  other apps' sound, until standard input closes
//   lytra-vocals <model.mlpackage> <in> <out.wav>   a file, for testing
import AVFoundation
import CoreAudio
import Foundation

setvbuf(stdout, nil, _IOLBF, 0)

func report(_ values: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: values, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
}

func fail(_ error: Error) -> Never {
    let message = (error as? Failure)?.description ?? error.localizedDescription
    report(["state": "failed", "message": message])
    exit(1)
}

/// How long the model takes, from a few runs on noise. The first is slower and does not count.
func measure(_ model: VoiceModel) throws -> Double {
    let noise = (0..<model.window).map { _ in Float.random(in: -0.1...0.1) }
    var slowest = 0.0
    for run in 0..<4 {
        let start = Date()
        _ = try autoreleasepool { try model.voice(in: (noise, noise)) }
        if run > 0 { slowest = max(slowest, Date().timeIntervalSince(start)) }
    }
    return slowest
}

/// Short hops mean less delay, but each one must finish before the next is due.
func hop(for modelTime: Double) throws -> Int {
    let seconds = max(0.4, modelTime * 1.6)
    let anySpeed = ProcessInfo.processInfo.environment["LYTRA_VOCALS_ANY_SPEED"] != nil // for testing
    if seconds > (anySpeed ? 9 : 4) { throw Failure("This Mac is too slow to remove vocals while a song plays.") }
    return Int(seconds * VoiceModel.sampleRate)
}

func convert(_ model: VoiceModel, _ source: URL, _ target: URL, _ hop: Int) throws {
    let file = try AVAudioFile(forReading: source)
    guard file.processingFormat.sampleRate == VoiceModel.sampleRate, file.processingFormat.channelCount == 2 else {
        throw Failure("The file must be 44.1 kHz stereo.")
    }
    let frames = Int(file.length)
    let input = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(frames))!
    try file.read(into: input)
    let data = input.floatChannelData!
    let sample = { (channel: Int, at: Int) in at < frames ? data[channel][at] : 0 }
    let remover = Remover(window: model.window, hop: hop, separate: model.voice)
    var out: Stereo = ([], [])
    // Aligned with the input: skip what the first hop returns from before the start.
    let skip = Remover.lookahead + Remover.fade
    for start in stride(from: 0, to: frames + skip, by: hop) {
        let piece = try remover.process(((start..<start + hop).map { sample(0, $0) },
                                         (start..<start + hop).map { sample(1, $0) }))
        out.left += piece.left
        out.right += piece.right
    }
    let output = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(frames))!
    output.frameLength = AVAudioFrameCount(frames)
    for i in 0..<frames {
        output.floatChannelData![0][i] = out.left[i + skip]
        output.floatChannelData![1][i] = out.right[i + skip]
    }
    let settings: [String: Any] = [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: VoiceModel.sampleRate,
                                   AVNumberOfChannelsKey: 2, AVLinearPCMBitDepthKey: 16]
    try AVAudioFile(forWriting: target, settings: settings).write(from: output)
}

let arguments = CommandLine.arguments
guard arguments.count == 2 || arguments.count == 4 else { fail(Failure("usage: lytra-vocals <model> [<in> <out>]")) }

if arguments.count == 2 {
    // The app closes our input when it wants us to stop, and so does its death.
    Thread.detachNewThread {
        while !FileHandle.standardInput.availableData.isEmpty {}
        exit(0)
    }
}

func prepare() -> (VoiceModel, Double, Int) {
    report(["state": "preparing"])
    do {
        let model = try VoiceModel(package: URL(fileURLWithPath: arguments[1]))
        let time = try measure(model)
        report(["state": "measured", "modelMs": Int(time * 1000)])
        return (model, time, try hop(for: time))
    } catch {
        fail(error)
    }
}

let (model, modelTime, step) = prepare()
if arguments.count == 4 {
    let start = Date()
    do {
        try convert(model, URL(fileURLWithPath: arguments[2]), URL(fileURLWithPath: arguments[3]), step)
    } catch {
        fail(error)
    }
    report(["state": "converted", "ms": Int(Date().timeIntervalSince(start) * 1000)])
    exit(0)
}

var live: Live?
var lastMissed = 0
func restart() {
    live?.close()
    live = nil
    do {
        let next = try Live(model: model, hop: step, modelTime: modelTime, failed: { fail($0) })
        live = next
        lastMissed = 0
        report(["state": "on", "delayMs": Int(next.delay * 1000)])
    } catch {
        fail(error)
    }
}
restart()

// Follow the person to another output, such as headphones.
let timer = DispatchSource.makeTimerSource(queue: .main)
var reportedSound = false
timer.schedule(deadline: .now() + 1, repeating: 1)
timer.setEventHandler {
    if let device = try? defaultOutput(), device != live?.device {
        reportedSound = false
        restart()
    }
    guard let live else { return }
    if live.hasHeardSound, !reportedSound {
        reportedSound = true
        report(["state": "hearing"])
    }
    if live.missedSamples > lastMissed {
        lastMissed = live.missedSamples
        report(["state": "late", "samples": lastMissed])
    }
}
timer.resume()
dispatchMain()
