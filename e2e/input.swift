import CoreGraphics
import Foundation

let args = CommandLine.arguments
let source = CGEventSource(stateID: .hidSystemState)

func click(_ x: Double, _ y: Double) {
    let point = CGPoint(x: x, y: y)
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(150_000)
    CGEvent(mouseEventSource: source, mouseType: .leftMouseDown, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(60_000)
    CGEvent(mouseEventSource: source, mouseType: .leftMouseUp, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
}

func key(_ code: CGKeyCode) {
    CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true)?.post(tap: .cghidEventTap)
    usleep(40_000)
    CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false)?.post(tap: .cghidEventTap)
}

func hold(_ name: String, _ seconds: Double) {
    let pause = useconds_t(seconds * 1_000_000)
    switch name {
    case "tab":
        CGEvent(keyboardEventSource: source, virtualKey: 48, keyDown: true)?.post(tap: .cghidEventTap)
        usleep(pause)
        CGEvent(keyboardEventSource: source, virtualKey: 48, keyDown: false)?.post(tap: .cghidEventTap)
    case "ropt":
        let down = CGEvent(keyboardEventSource: source, virtualKey: 61, keyDown: true)
        down?.type = .flagsChanged
        down?.flags = CGEventFlags(rawValue: CGEventFlags.maskAlternate.rawValue | 0x40)
        down?.post(tap: .cghidEventTap)
        usleep(pause)
        let up = CGEvent(keyboardEventSource: source, virtualKey: 61, keyDown: false)
        up?.type = .flagsChanged
        up?.flags = CGEventFlags(rawValue: 0x100)
        up?.post(tap: .cghidEventTap)
    default: usage()
    }
}

func chord(_ code: CGKeyCode, _ held: [(CGKeyCode, CGEventFlags)]) {
    var flags = CGEventFlags()
    for (modifier, flag) in held {
        flags.insert(flag)
        let down = CGEvent(keyboardEventSource: source, virtualKey: modifier, keyDown: true)
        down?.flags = flags
        down?.post(tap: .cghidEventTap)
        usleep(20_000)
    }
    for pressed in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: pressed)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        usleep(40_000)
    }
    for (modifier, flag) in held.reversed() {
        flags.remove(flag)
        let up = CGEvent(keyboardEventSource: source, virtualKey: modifier, keyDown: false)
        up?.flags = flags
        up?.post(tap: .cghidEventTap)
        usleep(20_000)
    }
}

func type(_ text: String) {
    for unit in text.utf16 {
        var character = unit
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down)
            event?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &character)
            event?.post(tap: .cghidEventTap)
            usleep(down ? 20_000 : 30_000)
        }
    }
}

func modifiers(_ names: ArraySlice<String>) -> [(CGKeyCode, CGEventFlags)] {
    names.map { name in
        switch name {
        case "cmd": return (55, .maskCommand)
        case "opt": return (58, .maskAlternate)
        case "shift": return (56, .maskShift)
        case "ctrl": return (59, .maskControl)
        default: usage()
        }
    }
}

func display(_ x: Double, _ y: Double) {
    var found = [CGDirectDisplayID](repeating: 0, count: 1)
    var foundCount: UInt32 = 0
    CGGetDisplaysWithPoint(CGPoint(x: x, y: y), 1, &found, &foundCount)
    var active = [CGDirectDisplayID](repeating: 0, count: 16)
    var activeCount: UInt32 = 0
    CGGetActiveDisplayList(16, &active, &activeCount)
    let id = foundCount > 0 ? found[0] : CGMainDisplayID()
    let index = (active.prefix(Int(activeCount)).firstIndex(of: id) ?? 0) + 1
    let bounds = CGDisplayBounds(id)
    let mode = CGDisplayCopyDisplayMode(id)
    let scale = mode.map { Double($0.pixelWidth) / Double($0.width) } ?? 1
    print(String(format: "%d %.0f %.0f %.2f", index, bounds.origin.x, bounds.origin.y, scale))
}

func drag(_ points: [CGPoint]) {
    guard let first = points.first, let last = points.last else { usage() }
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: first, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(150_000)
    CGEvent(mouseEventSource: source, mouseType: .leftMouseDown, mouseCursorPosition: first, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(60_000)
    var previous = first
    for point in points.dropFirst() {
        let steps = max(1, Int(hypot(point.x - previous.x, point.y - previous.y) / 6))
        for step in 1...steps {
            let t = Double(step) / Double(steps)
            let at = CGPoint(x: previous.x + (point.x - previous.x) * t, y: previous.y + (point.y - previous.y) * t)
            CGEvent(mouseEventSource: source, mouseType: .leftMouseDragged, mouseCursorPosition: at, mouseButton: .left)?.post(tap: .cghidEventTap)
            usleep(6_000)
        }
        previous = point
    }
    usleep(60_000)
    CGEvent(mouseEventSource: source, mouseType: .leftMouseUp, mouseCursorPosition: last, mouseButton: .left)?.post(tap: .cghidEventTap)
}

func usage() -> Never {
    FileHandle.standardError.write("usage: input click X Y | drag X,Y X,Y... | tab | esc | return | type TEXT | key CODE [cmd|opt|shift|ctrl]... | hold tab|ropt SECONDS | display X Y\n".data(using: .utf8)!)
    exit(2)
}

func point() -> (Double, Double) {
    guard args.count > 3, let x = Double(args[2]), let y = Double(args[3]) else { usage() }
    return (x, y)
}

switch args.count > 1 ? args[1] : "" {
case "click":
    let (x, y) = point()
    click(x, y)
case "drag" where args.count > 3:
    let points = args.dropFirst(2).map { pair -> CGPoint in
        let parts = pair.split(separator: ",").compactMap { Double($0) }
        guard parts.count == 2 else { usage() }
        return CGPoint(x: parts[0], y: parts[1])
    }
    drag(points)
case "tab": key(48)
case "hold":
    guard args.count > 3, let seconds = Double(args[3]) else { usage() }
    hold(args[2], seconds)
case "esc": key(53)
case "return": key(36)
case "type" where args.count > 2: type(args[2])
case "key" where args.count > 2:
    guard let code = CGKeyCode(args[2]) else { usage() }
    chord(code, modifiers(args.dropFirst(3)))
case "display":
    let (x, y) = point()
    display(x, y)
    exit(0)
default: usage()
}
usleep(100_000)
