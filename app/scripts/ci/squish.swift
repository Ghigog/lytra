// Resizes Lytra in several ways and prints small pictures of it, to see whether
// the page inside keeps its shape. Usage: squish <lytra pid> <folder>
import AppKit
setvbuf(stdout, nil, _IOLBF, 0)
let lytra = Int(CommandLine.arguments[1])!, folder = CommandLine.arguments[2]

func lytraWindow() -> (Int, CGRect)? {
    let list = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as! [[String: Any]]
    return list.filter { $0[kCGWindowOwnerPID as String] as? Int == lytra }
        .map { ($0[kCGWindowNumber as String] as! Int, CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary)!) }
        .first { $0.1.width > 300 && $0.1.height > 100 }
}
func post(_ type: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
}
func wait(_ s: Double) { Thread.sleep(forTimeInterval: s) }
func click(_ p: CGPoint) { post(.mouseMoved, p); wait(0.5); post(.leftMouseDown, p); wait(0.08); post(.leftMouseUp, p); wait(0.5) }
func drag(_ from: CGPoint, _ path: [CGSize], step: Double) {
    post(.mouseMoved, from); wait(0.5); post(.leftMouseDown, from); wait(0.08)
    var last = CGSize.zero
    for to in path {
        for i in 1...12 {
            let t = CGFloat(i) / 12
            post(.leftMouseDragged, CGPoint(x: from.x + last.width + (to.width - last.width) * t, y: from.y + last.height + (to.height - last.height) * t))
            wait(step)
        }
        last = to
    }
    post(.leftMouseUp, CGPoint(x: from.x + last.width, y: from.y + last.height)); wait(1)
}
/// The bead's shape: the bounding box of strongly coloured pixels at the top left.
func look(_ name: String) {
    let (_, f) = lytraWindow()!
    let path = "\(folder)/\(name).png"
    let task = Process(); task.launchPath = "/usr/sbin/screencapture"
    task.arguments = ["-x", "-R\(Int(f.minX)),\(Int(f.minY)),\(Int(f.width)),\(Int(f.height))", path]
    try? task.run(); task.waitUntilExit()
    print("LOOK \(name) window \(Int(f.width))x\(Int(f.height))")
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)), let image = NSBitmapImageRep(data: data),
          let jpeg = image.representation(using: .jpeg, properties: [.compressionFactor: 0.45]) else { print("no picture"); return }
    let text = jpeg.base64EncodedString()
    var at = text.startIndex
    while at < text.endIndex {
        let next = text.index(at, offsetBy: 4000, limitedBy: text.endIndex) ?? text.endIndex
        print("PIC \(name) \(text[at..<next])"); at = next
    }
}
func bead() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 13, y: f.minY + 13) }
func top() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.midX, y: f.minY + 5) }
func bottom() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.midX, y: f.maxY - 5) }

func beside() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 34, y: f.minY + 5) }
func below() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 5, y: f.minY + 34) }

look("1-start")
drag(bead(), [CGSize(width: 60, height: -120)], step: 0.01); look("2-moved-by-dot")
click(bead()); look("3-resizing")
drag(beside(), [CGSize(width: 0, height: 90), CGSize(width: 0, height: 0)], step: 0.016); look("4-beside-dot-down-and-up")
drag(beside(), [CGSize(width: 10, height: 90), CGSize(width: -20, height: 10)], step: 0.004); look("5-beside-dot-fast")
drag(below(), [CGSize(width: 90, height: 0), CGSize(width: 0, height: 0)], step: 0.004); look("6-below-dot")
drag(bead(), [CGSize(width: 40, height: 60), CGSize(width: 0, height: 0)], step: 0.004); look("7-dot-while-resizing")
click(bead()); look("8-done")
drag(bead(), [CGSize(width: -40, height: -40)], step: 0.004); look("9-moved-again")
