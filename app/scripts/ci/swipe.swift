// Films the screen while macOS slides from a full-screen app to the desktop and
// back, and checks that Lytra is in place, unmoved, in every frame.
// Usage: swipe <lytra pid> <folder for the film>
import AVFoundation
import AppKit

let lytra = Int(CommandLine.arguments[1])!
let film = URL(fileURLWithPath: CommandLine.arguments[2]).appendingPathComponent("switching.mov")
var failed = false

func report(_ name: String, _ passed: Bool) {
    print("\(passed ? "ok  " : "FAIL") \(name)")
    if !passed { failed = true }
}

func lytraFrame() -> CGRect? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    return list.filter { $0[kCGWindowOwnerPID as String] as? Int == lytra }
        .compactMap { CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary) }
        .first { $0.width > 300 && $0.height > 100 }
}

func pump(_ seconds: Double) {
    let end = Date(timeIntervalSinceNow: seconds)
    while Date() < end {
        if let event = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.05), inMode: .default, dequeue: true) {
            app.sendEvent(event)
        }
    }
}

/// Control and an arrow key: the same switch and animation as a swipe.
func switchDesktop(left: Bool) {
    func key(_ code: CGKeyCode, _ down: Bool, _ flags: CGEventFlags) {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
        event.flags = flags
        event.post(tap: .cghidEventTap)
    }
    let arrow: CGKeyCode = left ? 123 : 124
    key(59, true, .maskControl)
    key(arrow, true, [.maskControl, .maskSecondaryFn, .maskNumericPad])
    key(arrow, false, [.maskControl, .maskSecondaryFn, .maskNumericPad])
    // Let go of Control, or later clicks count as right-clicks.
    key(59, false, [])
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let screen = NSScreen.main!.frame
// Dark on both sides, so that pale glass stands out when it is there.
let desktop = NSWindow(contentRect: screen, styleMask: [.borderless], backing: .buffered, defer: false)
desktop.backgroundColor = NSColor(srgbRed: 0, green: 0, blue: 0.4, alpha: 1)
desktop.orderFrontRegardless()
let full = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 700, height: 500),
                    styleMask: [.titled, .resizable, .closable], backing: .buffered, defer: false)
full.collectionBehavior = [.fullScreenPrimary]
full.backgroundColor = NSColor(srgbRed: 0.4, green: 0, blue: 0, alpha: 1)
full.titlebarAppearsTransparent = true
full.makeKeyAndOrderFront(nil)
app.finishLaunching()
app.activate(ignoringOtherApps: true)
pump(1)
full.toggleFullScreen(nil)
pump(4)

guard let frame = lytraFrame() else {
    report("Lytra is on screen before switching", false)
    exit(1)
}
try? FileManager.default.removeItem(at: film)
let camera = Process()
camera.launchPath = "/usr/sbin/screencapture"
camera.arguments = ["-x", "-v", "-V", "9", film.path]
try! camera.run()
pump(3)
switchDesktop(left: true)
pump(2.5)
switchDesktop(left: false)
while camera.isRunning { pump(0.2) }

let asset = AVURLAsset(url: film)
guard let track = asset.tracks(withMediaType: .video).first, let reader = try? AVAssetReader(asset: asset) else {
    report("the screen could be filmed", false)
    exit(1)
}
let output = AVAssetReaderTrackOutput(track: track, outputSettings: [
    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
])
reader.add(output)
reader.startReading()

// Spots on the glass without text or logo, near its outer edge on every side,
// so that a missing, faded or shifted window changes at least one of them.
let spots = [
    CGPoint(x: frame.minX + 60, y: frame.minY + 14), CGPoint(x: frame.midX, y: frame.minY + 12),
    CGPoint(x: frame.maxX - 40, y: frame.minY + 14), CGPoint(x: frame.maxX - 16, y: frame.midY),
    CGPoint(x: frame.minX + 14, y: frame.midY), CGPoint(x: frame.maxX - 50, y: frame.maxY - 16),
]
let outside = CGPoint(x: frame.midX, y: frame.minY - 80)
var lowest = spots.map { _ in 255 }
var frames = 0, sides: Set<String> = [], bad: [String] = []
while let sample = output.copyNextSampleBuffer() {
    guard let image = CMSampleBufferGetImageBuffer(sample) else { continue }
    CVPixelBufferLockBaseAddress(image, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
    let bytes = CVPixelBufferGetBaseAddress(image)!.assumingMemoryBound(to: UInt8.self)
    let row = CVPixelBufferGetBytesPerRow(image)
    let scale = CGFloat(CVPixelBufferGetWidth(image)) / screen.width
    func colour(_ p: CGPoint) -> (r: Int, g: Int, b: Int) {
        let at = Int(p.y * scale) * row + Int(p.x * scale) * 4
        return (Int(bytes[at + 2]), Int(bytes[at + 1]), Int(bytes[at]))
    }
    frames += 1
    let behind = colour(outside)
    sides.insert(behind.r > behind.b ? "full screen" : "desktop")
    // The backgrounds have no green; the glass, though almost clear, has some everywhere.
    let greens = spots.map { colour($0).g }
    lowest = zip(lowest, greens).map(min)
    if greens.min()! < 14 {
        let time = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample))
        bad.append(String(format: "%.2f s: %@", time, "\(greens)"))
    }
}
print("\(frames) frames, seen: \(sides.sorted()), without Lytra in place: \(bad.count)")
print("least green at each spot over all frames: \(lowest)")
bad.prefix(12).forEach { print("  \($0)") }
report("the film shows both sides of the switch (checks the test itself)", sides.count == 2 && frames > 30)
report("Lytra stays in place in every frame", bad.isEmpty)
exit(failed ? 1 : 0)
