// A full-screen app that counts clicks, with Lytra floating over it.
// Usage: backdrop <lytra pid> <screenshot folder>
import AppKit

let lytra = Int(CommandLine.arguments[1])!
let folder = CommandLine.arguments[2]
var clicks = 0
var failed = false

final class View: NSView {
    override func draw(_ rect: NSRect) {
        NSGradient(colors: [.systemRed, .black, .systemYellow])!.draw(in: bounds, angle: 20)
    }
    override func mouseDown(with event: NSEvent) { clicks += 1 }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

func report(_ name: String, _ passed: Bool) {
    print("\(passed ? "ok  " : "FAIL") \(name)")
    if !passed { failed = true }
}

/// Lytra's window in screen coordinates from the top left.
func lytraFrame() -> CGRect? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    return list.filter { $0[kCGWindowOwnerPID as String] as? Int == lytra }
        .compactMap { CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary) }
        .first { $0.width > 300 && $0.height > 100 }
}



/// RunLoop alone does not hand mouse events to windows.
func pump(_ seconds: Double) {
    let end = Date(timeIntervalSinceNow: seconds)
    while Date() < end {
        if let event = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.05), inMode: .default, dequeue: true) {
            app.sendEvent(event)
        }
    }
}

func post(_ type: CGEventType, _ point: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!
        .post(tap: .cghidEventTap)
}

func click(_ point: CGPoint) {
    post(.mouseMoved, point); pump(0.6)
    post(.leftMouseDown, point); pump(0.1)
    post(.leftMouseUp, point); pump(0.6)
}

func drag(from start: CGPoint, by delta: CGSize) {
    post(.mouseMoved, start); pump(0.6)
    post(.leftMouseDown, start); pump(0.1)
    for step in 1...20 {
        let part = CGFloat(step) / 20
        post(.leftMouseDragged, CGPoint(x: start.x + delta.width * part, y: start.y + delta.height * part))
        pump(0.03)
    }
    post(.leftMouseUp, CGPoint(x: start.x + delta.width, y: start.y + delta.height)); pump(0.8)
}

func screenshot(_ name: String) {
    let task = Process()
    task.launchPath = "/usr/sbin/screencapture"
    task.arguments = ["-x", "\(folder)/\(name).png"]
    try? task.run()
    task.waitUntilExit()
}

/// The colour at a point of a saved screenshot, as red, green and blue from 0 to 1.
func colour(_ name: String, _ point: CGPoint) -> [CGFloat]? {
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: "\(folder)/\(name).png")),
          let image = NSBitmapImageRep(data: data) else { return nil }
    let scale = CGFloat(image.pixelsWide) / NSScreen.main!.frame.width
    guard let found = image.colorAt(x: Int(point.x * scale), y: Int(point.y * scale))?.usingColorSpace(.sRGB)
    else { return nil }
    return [found.redComponent, found.greenComponent, found.blueComponent]
}

func alike(_ a: [CGFloat]?, _ b: [CGFloat]?) -> Bool {
    guard let a, let b else { return false }
    return zip(a, b).allSatisfy { abs($0 - $1) < 0.06 }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 700, height: 500),
                      styleMask: [.titled, .resizable, .closable], backing: .buffered, defer: false)
window.collectionBehavior = [.fullScreenPrimary]
window.contentView = View()
window.makeKeyAndOrderFront(nil)
app.finishLaunching()
app.activate(ignoringOtherApps: true)
pump(1)
window.toggleFullScreen(nil)
pump(4)
print("full screen: \(window.styleMask.contains(.fullScreen)), may send clicks: \(CGPreflightPostEventAccess())")
report("the test window is full screen", window.styleMask.contains(.fullScreen))
screenshot("fullscreen")

guard let frame = lytraFrame() else {
    report("Lytra is on screen over a full-screen app", false)
    exit(1)
}
report("Lytra is on screen over a full-screen app", true)
print("Lytra at \(frame)")
// The glass is rounded, so the very corner of the window shows what is behind.
let corner = colour("fullscreen", CGPoint(x: frame.maxX - 2, y: frame.maxY - 2))
let beside = colour("fullscreen", CGPoint(x: frame.maxX + 3, y: frame.maxY + 3))
let glass = colour("fullscreen", CGPoint(x: frame.midX, y: frame.minY + 12))
print("corner \(corner ?? []), beside \(beside ?? []), glass \(glass ?? [])")
report("the window is transparent around the glass", alike(corner, beside) && !alike(glass, beside))

click(CGPoint(x: frame.midX, y: frame.minY - 60))
let working = clicks == 1
report("a click beside Lytra reaches the app (checks the test itself)", working)
clicks = 0
click(CGPoint(x: frame.midX, y: frame.midY))
report("a click on the lyrics reaches the app underneath", clicks == 1)
clicks = 0
click(CGPoint(x: frame.minX + 14, y: frame.minY + 14))
report("a click on the handle stays in Lytra", working && clicks == 0)
screenshot("resizing")
drag(from: CGPoint(x: frame.minX + 5, y: frame.midY), by: CGSize(width: 60, height: 0))
let resized = lytraFrame() ?? .zero
print("Lytra at \(resized)")
report("dragging the left edge resizes and keeps the right edge",
       abs(resized.width - (frame.width - 60)) < 4 && abs(resized.maxX - frame.maxX) < 4)
click(CGPoint(x: resized.minX + 14, y: resized.minY + 14))
drag(from: CGPoint(x: resized.minX + 14, y: resized.minY + 14), by: CGSize(width: -40, height: -120))
let moved = lytraFrame() ?? .zero
print("Lytra at \(moved)")
report("dragging the handle moves the window",
       abs(moved.minX - (resized.minX - 40)) < 12 && abs(moved.minY - (resized.minY - 120)) < 12)
report("the full-screen app kept the focus", app.isActive)
screenshot("moved")
exit(failed ? 1 : 0)
