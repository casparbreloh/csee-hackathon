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

func usage() -> Never {
    FileHandle.standardError.write("usage: input click X Y | tab | esc | display X Y\n".data(using: .utf8)!)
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
case "tab": key(48)
case "esc": key(53)
case "display":
    let (x, y) = point()
    display(x, y)
    exit(0)
default: usage()
}
usleep(100_000)
