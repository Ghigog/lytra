// Five minutes of sound through both sample rate changes, in the pieces the
// live path uses: none may get lost, or playback slowly runs out of sound.
import Foundation
setvbuf(stdout, nil, _IOLBF, 0)
func report(_ values: [String: Any]) {}
func reportLater(_ values: @escaping () -> [String: Any]) {}
var failed = false
for rate in [48_000.0, 44_100.0, 96_000.0] {
    for hopSeconds in [0.4, 1.39] {
        let down = try Resampler(from: rate, to: VoiceModel.sampleRate)
        let up = try Resampler(from: VoiceModel.sampleRate, to: rate)
        let hop = Int(hopSeconds * VoiceModel.sampleRate)
        var given = 0, waiting = 0, back = 0, report = 60.0
        var line = "\(Int(rate)) Hz, hop \(hopSeconds) s, seconds missing at each minute:"
        while Double(given) < rate * 301 {
            let count = [256, 480, 512, 1024].randomElement()!
            given += count
            waiting += try down.convert(([Float](repeating: 0.1, count: count), [Float](repeating: 0.1, count: count))).left.count
            while waiting >= hop {
                waiting -= hop
                back += try up.convert(([Float](repeating: 0.1, count: hop), [Float](repeating: 0.1, count: hop))).left.count
            }
            if Double(given) >= rate * report {
                let missing = Double(given) / rate - Double(waiting) / VoiceModel.sampleRate - Double(back) / rate
                line += String(format: " %.3f", missing)
                if missing > 0.05 { failed = true }
                report += 60
            }
        }
        print(line)
    }
}
exit(failed ? 1 : 0)
