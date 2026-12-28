// Removes the voice from a stream of 44.1 kHz stereo sound, one hop at a time.
import CoreML
import Foundation

typealias Stereo = (left: [Float], right: [Float])

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ text: String) { description = text }
}

/// HTDemucs as converted by huggingface.co/dexxdean/htdemucs-coreml: takes
/// `window` samples of the mix and returns the voice in it.
final class VoiceModel {
    static let sampleRate = 44_100.0
    let window: Int
    private let model: MLModel
    private let input: MLMultiArray

    init(package: URL) throws {
        // Compiling takes a while, so the result is kept beside the download.
        let compiled = package.deletingPathExtension().appendingPathExtension("mlmodelc")
        if !FileManager.default.fileExists(atPath: compiled.path) {
            let fresh = try MLModel.compileModel(at: package)
            try FileManager.default.moveItem(at: fresh, to: compiled)
        }
        let configuration = MLModelConfiguration()
        configuration.computeUnits = .cpuAndGPU // the model is unstable on the Neural Engine
        model = try MLModel(contentsOf: compiled, configuration: configuration)
        guard let shape = model.modelDescription.inputDescriptionsByName["audio"]?.multiArrayConstraint?.shape,
              shape.count == 3 else { throw Failure("The model has an unexpected input.") }
        window = shape[2].intValue
        input = try MLMultiArray(shape: shape, dataType: .float32)
    }

    func voice(in mix: Stereo) throws -> Stereo {
        let base = input.dataPointer.assumingMemoryBound(to: Float.self)
        let stride = input.strides[1].intValue
        for (channel, samples) in [mix.left, mix.right].enumerated() {
            samples.withUnsafeBufferPointer { (base + channel * stride).update(from: $0.baseAddress!, count: window) }
        }
        let result = try model.prediction(from: MLDictionaryFeatureProvider(dictionary: ["audio": input]))
        guard let stems = result.featureValue(for: "sources")?.multiArrayValue, stems.shape.count == 4 else {
            throw Failure("The model gave no result.")
        }
        // [1, stem, channel, sample], and the voice is stem 0.
        let strides = stems.strides.map(\.intValue)
        func channel(_ index: Int) throws -> [Float] {
            let start = index * strides[2]
            switch stems.dataType {
            case .float32:
                let p = stems.dataPointer.assumingMemoryBound(to: Float.self)
                return (0..<window).map { p[start + $0 * strides[3]] }
            #if arch(arm64)
            case .float16:
                let p = stems.dataPointer.assumingMemoryBound(to: Float16.self)
                return (0..<window).map { Float(p[start + $0 * strides[3]]) }
            #endif
            default:
                throw Failure("The model gave an unexpected number format.")
            }
        }
        return (try channel(0), try channel(1))
    }
}

/// Feeds the model overlapping windows that end at the newest sound, and joins
/// the results. Each hop leaves the last `lookahead` samples for next time,
/// because the model is less sure about sound whose continuation it has not heard.
final class Remover {
    static let lookahead = Int(0.5 * VoiceModel.sampleRate)
    static let fade = Int(0.05 * VoiceModel.sampleRate)

    let hop: Int
    /// From a sample going in to the same sample coming out, without the time the model takes.
    var delay: Int { hop + Self.lookahead + Self.fade }

    /// The voice taken out of what `process` last returned, as mono.
    private(set) var removed: [Float] = []

    private let window: Int
    private let separate: (Stereo) throws -> Stereo
    private var history: Stereo
    private var tail: Stereo

    init(window: Int, hop: Int, separate: @escaping (Stereo) throws -> Stereo) {
        self.window = window
        self.hop = hop
        self.separate = separate
        history = ([Float](repeating: 0, count: window), [Float](repeating: 0, count: window))
        tail = ([Float](repeating: 0, count: Self.fade), [Float](repeating: 0, count: Self.fade))
    }

    /// Takes exactly `hop` new samples and returns `hop` samples without the voice,
    /// which are `lookahead + fade` older than the ones going in.
    func process(_ new: Stereo) throws -> Stereo {
        precondition(new.left.count == hop && new.right.count == hop)
        history.left.replaceSubrange(0..., with: history.left[hop...] + new.left)
        history.right.replaceSubrange(0..., with: history.right[hop...] + new.right)
        let quiet = !history.left.contains { abs($0) > 1e-5 } && !history.right.contains { abs($0) > 1e-5 }
        let voice = quiet ? history : try separate(history)

        let end = window - Self.lookahead - Self.fade
        removed = [Float](repeating: 0, count: hop)
        func join(_ mix: [Float], _ voice: [Float], _ tail: inout [Float]) -> [Float] {
            var out = [Float](repeating: 0, count: hop)
            for i in 0..<hop {
                let at = end - hop + i
                var v = voice[at]
                if i < Self.fade {
                    let share = Float(i) / Float(Self.fade)
                    v = v * share + tail[i] * (1 - share)
                }
                // Rather some voice than no sound, should the model give nonsense.
                v = v.isFinite ? v : 0
                out[i] = max(-1, min(1, mix[at] - v))
                removed[i] += v / 2
            }
            tail = Array(voice[end..<(end + Self.fade)])
            return out
        }
        return (join(history.left, voice.left, &tail.left), join(history.right, voice.right, &tail.right))
    }
}
