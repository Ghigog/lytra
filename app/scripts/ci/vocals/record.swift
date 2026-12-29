// Usage: record <device name> <seconds> <out.wav>. Makes that device the sound
// output too, so it records what a person would hear. For BlackHole.
import AVFoundation
import CoreAudio

let system = AudioObjectID(kAudioObjectSystemObject)
func address(_ s: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: s, mScope: kAudioObjectPropertyScopeGlobal, mElement: 0)
}
var list = address(kAudioHardwarePropertyDevices), size: UInt32 = 0
AudioObjectGetPropertyDataSize(system, &list, 0, nil, &size)
var ids = [AudioObjectID](repeating: 0, count: Int(size) / 4)
AudioObjectGetPropertyData(system, &list, 0, nil, &size, &ids)
var found: AudioObjectID?
for id in ids {
    var where_ = address(kAudioObjectPropertyName), name: Unmanaged<CFString>?, bytes = UInt32(8)
    AudioObjectGetPropertyData(id, &where_, 0, nil, &bytes, &name)
    let text = name!.takeRetainedValue() as String
    print("device: \(text)")
    if text.contains(CommandLine.arguments[1]) { found = id }
}
guard var device = found else { print("no such device"); exit(1) }
for selector in [kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDefaultInputDevice] {
    var where_ = address(selector)
    print("set default:", AudioObjectSetPropertyData(system, &where_, 0, nil, 4, &device))
}
var where_ = address(kAudioDevicePropertyNominalSampleRate), rate = 48_000.0
print("48 kHz:", AudioObjectSetPropertyData(device, &where_, 0, nil, 8, &rate))
guard CommandLine.arguments.count > 3 else { exit(0) }

let seconds = Double(CommandLine.arguments[2])!
let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 44100, channels: 2, interleaved: true)!
let engine = AVAudioEngine()
let from = engine.inputNode.outputFormat(forBus: 0)
var file: AVAudioFile? = try! AVAudioFile(forWriting: URL(fileURLWithPath: CommandLine.arguments[3]), settings: format.settings,
                            commonFormat: .pcmFormatInt16, interleaved: true)
let converter = AVAudioConverter(from: from, to: format)!
var loudest = 0, buffers = 0
engine.inputNode.installTap(onBus: 0, bufferSize: 4096, format: from) { buffer, _ in
    let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16384)!
    var given = false
    converter.convert(to: out, error: nil) { _, status in
        status.pointee = given ? .noDataNow : .haveData
        defer { given = true }
        return given ? nil : buffer
    }
    for sample in 0..<Int(out.frameLength) * 2 { loudest = max(loudest, abs(Int(out.int16ChannelData![0][sample]))) }
    buffers += 1
    try! file!.write(from: out)
}
try! engine.start()
print("recording from \(from)")
Thread.sleep(forTimeInterval: seconds)
engine.inputNode.removeTap(onBus: 0)
engine.stop()
Thread.sleep(forTimeInterval: 0.5)
file = nil // completes the file
print("recorded \(buffers) buffers, loudest \(loudest)")
