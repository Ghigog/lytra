// Resizes Lytra in several ways and prints small pictures of it, to see whether
// the page inside keeps its shape. Usage: squish <lytra pid> <folder>
import AppKit
setvbuf(stdout, nil, _IOLBF, 0)
let lytra = Int(CommandLine.arguments[1])!, folder = CommandLine.arguments[2]

func lytraWindow() -> (Int, CGRect)? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    return list.filter { $0[kCGWindowOwnerPID as String] as? Int == lytra }
        .map { ($0[kCGWindowNumber as String] as! Int, CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary)!) }
        .first { $0.1.width > 300 && $0.1.height > 100 }
}
var sizes: [CGSize] = []
var failed = false
func check(_ ok: Bool, _ what: String) { print(ok ? "ok   \(what)" : "FAIL \(what)"); if !ok { failed = true } }
/// CPU share and memory of Lytra and the web view processes, as `ps` gives them.
func load() -> (cpu: Double, mb: Double) {
    let task = Process(), pipe = Pipe(); task.launchPath = "/bin/ps"; task.arguments = ["-Axo", "pid=,%cpu=,rss=,comm="]
    task.standardOutput = pipe; try? task.run()
    let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    var cpu = 0.0, mb = 0.0
    for line in text.split(separator: "\n") {
        let f = line.split(separator: " ", maxSplits: 3, omittingEmptySubsequences: true)
        guard f.count == 4, Int(f[0]) == lytra || f[3].contains("com.apple.WebKit") else { continue }
        cpu += Double(f[1]) ?? 0; mb += (Double(f[2]) ?? 0) / 1024
    }
    return (cpu, mb)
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
            if let w = lytraWindow() { sizes.append(w.1.size) } else { sizes.append(.zero) }
        }
        last = to
    }
    post(.leftMouseUp, CGPoint(x: from.x + last.width, y: from.y + last.height)); wait(1)
}
/// The bead's shape: the bounding box of strongly coloured pixels at the top left.
func look(_ name: String) {
    guard let (_, f) = lytraWindow() else { check(false, "\(name): the window is gone"); return }
    let path = "\(folder)/\(name).png"
    let task = Process(); task.launchPath = "/usr/sbin/screencapture"
    task.arguments = ["-x", "-R\(Int(f.minX)),\(Int(f.minY)),\(Int(f.width)),\(Int(f.height))", path]
    try? task.run(); task.waitUntilExit()
    print("LOOK \(name) window \(Int(f.width))x\(Int(f.height)) at \(Int(f.minX)),\(Int(f.minY))")
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: path)), let image = NSBitmapImageRep(data: data),
          let jpeg = image.representation(using: .jpeg, properties: [.compressionFactor: 0.45]) else { print("no picture"); return }
    let text = jpeg.base64EncodedString()
    var at = text.startIndex
    while at < text.endIndex {
        let next = text.index(at, offsetBy: 4000, limitedBy: text.endIndex) ?? text.endIndex
        print("PIC \(name) \(text[at..<next])"); at = next
    }
}
/// Drags the dot again and again, and looks where the window is while the button
/// is still down: it can wait for the release, and only from the second time on.
func dotFollows(_ name: String, _ rounds: Int) {
    for round in 1...rounds {
        let start = lytraWindow()!.1, from = bead()
        post(.mouseMoved, from); wait(0.5); post(.leftMouseDown, from); wait(0.1)
        var last = CGSize.zero, off: CGFloat = 0, places = Set<Int>()
        for to in [CGSize(width: 120, height: -90), CGSize(width: -80, height: 40), CGSize(width: 10, height: 10)] {
            for i in 1...40 {
                let t = CGFloat(i) / 40
                post(.leftMouseDragged, CGPoint(x: from.x + last.width + (to.width - last.width) * t, y: from.y + last.height + (to.height - last.height) * t))
                wait(0.012)
                places.insert(Int(lytraWindow()?.1.minX ?? 0))
            }
            last = to; wait(0.3)
            let now = lytraWindow()?.1 ?? .zero
            off = max(off, abs(now.minX - start.minX - to.width), abs(now.minY - start.minY - to.height))
        }
        post(.leftMouseUp, CGPoint(x: from.x + last.width, y: from.y + last.height)); wait(1)
        let end = lytraWindow()?.1 ?? .zero
        check(off < 12, "\(name) \(round): the window follows while the button is down, off by \(off) at most, seen at \(places.count) places")
        check(places.count > 30, "\(name) \(round): it moves smoothly")
        check(abs(end.minX - start.minX - 10) < 12 && abs(end.minY - start.minY - 10) < 12 && end.size == start.size, "\(name) \(round): ends where the cursor is")
    }
}
func bead() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 13, y: f.minY + 13) }
func top() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.midX, y: f.minY + 5) }
func bottom() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.midX, y: f.maxY - 5) }

func beside() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 34, y: f.minY + 5) }
func below() -> CGPoint { let f = lytraWindow()!.1; return CGPoint(x: f.minX + 5, y: f.minY + 34) }

let screen = CGDisplayBounds(CGMainDisplayID())
print("screen \(screen)")
for _ in 0..<60 where lytraWindow() == nil { wait(1) }
wait(3)
look("1-start")
dotFollows("dot", 4)
if CommandLine.arguments.last == "dot" { click(bead()); dotFollows("dot while resizing", 2); exit(failed ? 1 : 0) }
drag(bead(), [CGSize(width: 60, height: -120)], step: 0.01); look("2-moved-by-dot")
click(bead()); look("3-resizing")
let before = lytraWindow()!.1
/// Drags out and back, so the window must end as it began, and on the way the
/// size must never leave what the cursor asked for.
func outAndBack(_ name: String, _ from: CGPoint, _ to: CGSize, step: Double) {
    let start = lytraWindow()!.1; sizes = []
    drag(from, [to, .zero], step: step)
    let end = lytraWindow()?.1 ?? .zero
    check(abs(end.width - start.width) < 3 && abs(end.height - start.height) < 3 && abs(end.minX - start.minX) < 3 && abs(end.minY - start.minY) < 3,
          "\(name): ends as it began, \(start) then \(end)")
    let w = sizes.map(\.width), h = sizes.map(\.height)
    check(w.min()! >= 419 && h.min()! >= 119 && w.max()! <= max(start.width, start.width + abs(to.width)) + 3 && h.max()! <= max(start.height, start.height + abs(to.height)) + 3,
          "\(name): went from \(w.min()!)x\(h.min()!) to \(w.max()!)x\(h.max()!)")
    look(name)
}
/// Drags an edge to several places, waits at each, and checks that the size macOS
/// shows is what the cursor asked for. That can go wrong while the app is content.
func follows(_ name: String, _ from: CGPoint, _ stops: [CGSize], _ grow: (CGSize) -> CGSize) {
    let start = lytraWindow()!.1
    post(.mouseMoved, from); wait(0.5); post(.leftMouseDown, from); wait(0.1)
    var last = CGSize.zero, off: CGFloat = 0
    for to in stops {
        for i in 1...40 {
            let t = CGFloat(i) / 40
            post(.leftMouseDragged, CGPoint(x: from.x + last.width + (to.width - last.width) * t, y: from.y + last.height + (to.height - last.height) * t))
            wait(0.012)
        }
        last = to; wait(0.4)
        let now = lytraWindow()?.1 ?? .zero, more = grow(to)
        off = max(off, abs(now.width - max(420, start.width + more.width)), abs(now.height - max(120, start.height + more.height)))
        look("\(name)-held")
    }
    post(.leftMouseUp, CGPoint(x: from.x + last.width, y: from.y + last.height)); wait(1)
    check(off < 4, "\(name): follows the cursor, off by \(off) at most")
    look(name)
}
/// As in a recording from a real Mac: to the top left of the screen, then the right edge.
func likeTheRecording(_ round: Int) {
    let f = lytraWindow()!.1
    drag(bead(), [CGSize(width: 24 - f.minX, height: 40 - f.minY)], step: 0.02)
    look("\(round)-top-left")
    let g = lytraWindow()!.1
    follows("\(round)-right-edge", CGPoint(x: g.maxX - 5, y: g.midY), [CGSize(width: 60, height: 0), CGSize(width: -300, height: 10), CGSize(width: 150, height: 0), .zero]) { CGSize(width: $0.width, height: 0) }
    follows("\(round)-corner", CGPoint(x: g.maxX - 5, y: g.maxY - 5), [CGSize(width: -200, height: 120), CGSize(width: 100, height: 60), .zero]) { $0 }
    follows("\(round)-bottom", CGPoint(x: g.midX, y: g.maxY - 5), [CGSize(width: 0, height: 200), .zero]) { CGSize(width: 0, height: $0.height) }
}
likeTheRecording(1)
// Right at the edge, where macOS has a resizing of its own that must stay off.
let quick = CommandLine.arguments.count > 3
for inset in quick ? [3.0, 9.0] : [0.5, 1.5, 3.0, 9.0] {
    let g = lytraWindow()!.1
    follows("edge-\(inset)", CGPoint(x: g.maxX - inset, y: g.midY), [CGSize(width: 60, height: 0), CGSize(width: -200, height: 0), .zero]) { CGSize(width: $0.width, height: 0) }
    follows("corner-\(inset)", CGPoint(x: g.maxX - inset, y: g.maxY - inset), [CGSize(width: -150, height: 90), .zero]) { $0 }
    follows("top-\(inset)", CGPoint(x: g.midX, y: g.minY + inset), [CGSize(width: 0, height: 40), .zero]) { CGSize(width: 0, height: -$0.height) }
    // The dot moves the window and must not change its size.
    let from = CGPoint(x: g.minX + inset + 1, y: g.minY + inset + 1)
    drag(from, [CGSize(width: 90, height: 70)], step: 0.02)
    let moved = lytraWindow()?.1 ?? .zero
    check(abs(moved.width - g.width) < 2 && abs(moved.height - g.height) < 2, "dot-\(inset): keeps the size, \(g) then \(moved)")
    look("dot-\(inset)")
}
if quick { exit(failed ? 1 : 0) }
drag(bead(), [CGSize(width: before.minX - lytraWindow()!.1.minX, height: before.minY - lytraWindow()!.1.minY)], step: 0.02)

outAndBack("4-beside-dot", beside(), CGSize(width: 0, height: 90), step: 0.016)
outAndBack("5-below-dot", below(), CGSize(width: 90, height: 0), step: 0.004)
outAndBack("6-tiny", beside(), CGSize(width: 0, height: 600), step: 0.004)
outAndBack("7-huge", beside(), CGSize(width: 0, height: -350), step: 0.004)
drag(bead(), [CGSize(width: 40, height: 60), .zero], step: 0.004); look("8-dot-while-resizing")
let calm = load(), held = lytraWindow()!.1; sizes = []
let began = Date()
var peak = (cpu: 0.0, mb: 0.0)
for n in 0..<12 {
    let from = n % 2 == 0 ? beside() : below()
    let to = n % 2 == 0 ? [CGSize(width: 0, height: 500), CGSize(width: 0, height: -350), .zero] : [CGSize(width: 700, height: 0), CGSize(width: -300, height: 0), .zero]
    drag(from, to, step: 0.004)
    let now = load(); peak = (max(peak.cpu, now.cpu), max(peak.mb, now.mb))
}
print("LOAD before \(calm), peak \(peak), over \(Int(Date().timeIntervalSince(began))) s")
check(!sizes.contains(.zero), "long drags: the window stayed on screen")
let after = lytraWindow()?.1 ?? .zero
check(abs(after.width - held.width) < 6 && abs(after.height - held.height) < 6
    && abs(after.minX - held.minX) < 12 && abs(after.minY - held.minY) < 12, "long drags: \(held) then \(after)")
check(peak.mb < calm.mb + 400, "long drags: memory stayed in bounds")
look("9-long-drags")
wait(5); print("LOAD afterwards \(load())")
click(bead()); drag(bead(), [CGSize(width: -40, height: -40)], step: 0.004); look("10-moved-again")
let moved = lytraWindow()?.1 ?? .zero
// A stretched page has its handle in the wrong place, so this fails then.
check(abs(moved.minX - after.minX + 40) < 12 && abs(moved.minY - after.minY + 40) < 12, "the handle still moves the window")
exit(failed ? 1 : 0)
