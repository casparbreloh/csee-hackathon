import AppKit

let requests = CommandLine.arguments.dropFirst().isEmpty
    ? ["R-501", "R-502", "R-503"]
    : Array(CommandLine.arguments.dropFirst())

final class Delegate: NSObject, NSApplicationDelegate {
    var windows: [NSWindow] = []

    func field(_ label: String, at y: CGFloat, in view: NSView) -> NSTextField {
        let caption = NSTextField(labelWithString: label)
        caption.frame = NSRect(x: 20, y: y, width: 80, height: 22)
        let field = NSTextField(frame: NSRect(x: 110, y: y, width: 230, height: 24))
        field.setAccessibilityLabel(label)
        view.addSubview(caption)
        view.addSubview(field)
        return field
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        for (index, request) in requests.enumerated() {
            let window = NSWindow(
                contentRect: NSRect(x: 40 + 410 * CGFloat(index), y: 300, width: 360, height: 130),
                styleMask: [.titled], backing: .buffered, defer: false)
            window.title = "Request \(request)"
            let view = window.contentView!
            let owner = field("Owner", at: 80, in: view)
            let queue = field("Queue", at: 40, in: view)
            owner.nextKeyView = queue
            queue.nextKeyView = owner
            window.initialFirstResponder = owner
            window.makeKeyAndOrderFront(nil)
            windows.append(window)
        }
        NSApp.activate(ignoringOtherApps: true)
    }
}

let app = NSApplication.shared
let delegate = Delegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
