// Lytra's helper for removing vocals. Reports what it does as JSON lines.
//
//   lytra-vocals <model.mlpackage>                  other apps' sound, until standard input closes
//                                                   the lines "score on" and "score off" turn the microphone on and off
//   lytra-vocals <model.mlpackage> <in> <out.wav>   a file, for testing
import AVFoundation
import CoreAudio
import Foundation
import os

setvbuf(stdout, nil, _IOLBF, 0)

private let reports = DispatchQueue(label: "lytra.vocals.reports")

private func line(_ values: [String: Any]) -> String {
    String(decoding: try! JSONSerialization.data(withJSONObject: values, options: [.sortedKeys]), as: UTF8.self)
}

func report(_ values: [String: Any]) { reports.sync { print(line(values)) } }

/// Like `report`, but never keeps the sound waiting for the reader. In the same order.
func reportLater(_ values: @escaping () -> [String: Any]) { reports.async { print(line(values())) } }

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
    var seconds = max(0.4, modelTime * 1.6)
    if ProcessInfo.processInfo.environment["LYTRA_VOCALS_ANY_SPEED"] != nil {
        // For testing on slow Macs: starts anyway, but may have gaps. A hop has to fit in the model's window.
        seconds = min(seconds, 7)
    } else if seconds > 4 {
        throw Failure("This Mac is too slow to remove vocals while a song plays.")
    }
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

let scoring = Scoring()
/// While scoring, the sound waits this much longer, in seconds, so that the
/// singer sees 2 seconds of the melody before it is heard.
let melodyAhead = 2.2
let wantsScore = OSAllocatedUnfairLock(initialState: false)
let arguments = CommandLine.arguments
guard arguments.count == 2 || arguments.count == 4 else { fail(Failure("usage: lytra-vocals <model> [<in> <out>]")) }

if arguments.count == 2 {
    // The app closes our input when it wants us to stop, and so does its death.
    Thread.detachNewThread {
        while let command = readLine() {
            if command.hasPrefix("skip "), let ms = Double(command.dropFirst(5)) {
                DispatchQueue.main.async { skip(ms / 1000) }
                continue
            }
            let on = command == "score on"
            wantsScore.withLock { $0 = on }
            DispatchQueue.main.async { scoring.want(on) }
        }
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

// Without this macOS may slow a program down that has no window.
let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical], reason: "Playing sound")

// The original sound is silenced for as long as this program listens, so the
// rule is: when the processed sound does not come, stop listening. Try again a
// few times with more room, then give up and leave the original playing.
let tooSlow = Failure("This Mac could not keep up, so the original sound is back.")
var live: Live?
func skip(_ ago: Double) { live?.skip(ago) }
var startedForScore = false
var lastMissed = 0
var reportedSound = false
var starved: [(at: Double, samples: Int)] = []
var recoveries: [Double] = []

func start(modelTime: Double) {
    scoring.follow(nil)
    if live?.close() == false { fail(tooSlow) }
    live = nil
    startedForScore = wantsScore.withLock { $0 }
    do {
        let next = try Live(model: model, hop: try hop(for: modelTime), modelTime: modelTime,
                            ahead: startedForScore ? melodyAhead : 0, failed: { fail($0) })
        live = next
        lastMissed = 0
        starved = []
        reportedSound = false
        report(["state": "on", "delayMs": Int(next.delay * 1000)])
        scoring.follow(next)
    } catch {
        fail(error)
    }
}
start(modelTime: modelTime)

func recover(_ why: String, _ live: Live) {
    let now = uptime()
    recoveries = recoveries.filter { now - $0 < 300 } + [now]
    report(["state": "recovering", "why": why, "slowestMs": Int(live.slowestHop * 1000)])
    if recoveries.count > 3 { fail(tooSlow) }
    // A single long pause says little about the speed from here on.
    start(modelTime: min(max(modelTime, live.slowestHop), modelTime * 1.5))
}

// macOS sometimes gives a capture nothing but zeros after a while, with no error,
// and keeps the original silenced. Only making it again helps. That cannot be told
// from an app that plays silence, so wait until all sound so far has been heard:
// then nothing gets lost if it was a pause. Less and less often while it stays quiet.
var everHeard = false
var quietTries = 0
let quietWaits = [0.0, 10, 30, 60]

func listenAgainIfDeaf(_ live: Live) -> Bool {
    if live.hasHeardSound { everHeard = true; if live.silentFor < 1 { quietTries = 0 } }
    let wait = max(live.delay + 0.3, quietWaits[min(quietTries, quietWaits.count - 1)])
    guard everHeard, live.silentFor > wait, othersPlay() else { return false }
    quietTries += 1
    report(["state": "reconnecting", "silentMs": Int(live.silentFor * 1000)])
    start(modelTime: modelTime)
    Deaf.rebuilt()
    // It has been allowed, so the app need not tell the person that nothing arrives.
    reportedSound = true
    report(["state": "hearing"])
    return true
}

// Ends the program, and with it the silence, if the checks below hang.
let checked = OSAllocatedUnfairLock(initialState: uptime())
Thread.detachNewThread {
    while uptime() - checked.withLock({ $0 }) < 15 { Thread.sleep(forTimeInterval: 1) }
    fail(tooSlow)
}

var lastLoad = uptime()
let timer = DispatchSource.makeTimerSource(queue: .main)
timer.schedule(deadline: .now() + 0.5, repeating: 0.5)
timer.setEventHandler {
    checked.withLock { $0 = uptime() }
    guard let now = live else { return }
    // Follow the person to another output, such as headphones.
    if let device = try? defaultOutput(), device != now.device || (try? sampleRate(of: device)) ?? now.rate != now.rate {
        start(modelTime: modelTime)
        return
    }
    if wantsScore.withLock({ $0 }) != startedForScore {
        start(modelTime: modelTime) // with the other delay
        return
    }
    scoring.checkMicrophone()
    if listenAgainIfDeaf(now) { return }
    if now.hasHeardSound, !reportedSound {
        reportedSound = true
        report(["state": "hearing"])
    }
    if uptime() - lastLoad > 30 {
        lastLoad = uptime()
        // For the log: how much time there is, and how much of it is needed.
        report(["state": "load", "slowestMs": Int(now.slowestHop * 1000), "hopMs": Int(Double(try! hop(for: modelTime)) / 44.1),
                "missed": now.missedSamples, "silentMs": Int(now.silentFor * 1000), "heat": ProcessInfo.processInfo.thermalState.rawValue])
    }
    let missed = now.missedSamples - lastMissed
    if missed > 0 {
        lastMissed = now.missedSamples
        report(["state": "late", "samples": lastMissed])
        starved.append((uptime(), missed))
    }
    starved.removeAll { uptime() - $0.at > 5 }
    if Double(starved.reduce(0) { $0 + $1.samples }) > now.rate {
        recover("late", now)
    } else if now.sinceLastPlayed > 3 {
        recover("stopped", now)
    }
}
timer.resume()
dispatchMain()
