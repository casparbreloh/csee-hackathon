import AppKit

let fields = ["Supplier", "Category", "Owner"]

func formsFolder() -> URL {
    if CommandLine.arguments.count > 1 {
        return URL(fileURLWithPath: CommandLine.arguments[1])
    }
    return Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("requests-form")
}

func quoted(_ text: String) -> String {
    let data = try! JSONSerialization.data(withJSONObject: [text], options: [])
    let array = String(data: data, encoding: .utf8)!
    return String(array.dropFirst().dropLast())
}

final class Form: NSObject {
    let url: URL
    var values: [String: String]
    var inputs: [String: NSTextField] = [:]
    let status = NSTextField(labelWithString: "")
    let window: NSWindow

    init(url: URL) {
        self.url = url
        let data = (try? Data(contentsOf: url)) ?? Data()
        let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: String] ?? [:]
        values = object
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 380, height: 230),
            styleMask: [.titled], backing: .buffered, defer: false)
        super.init()
        let request = values["Request"] ?? url.deletingPathExtension().lastPathComponent
        window.title = "Request \(request) · Requests form"
        let view = window.contentView!
        var y: CGFloat = 170
        var previous: NSTextField?
        for name in fields {
            let caption = NSTextField(labelWithString: name)
            caption.frame = NSRect(x: 20, y: y, width: 80, height: 22)
            let input = NSTextField(frame: NSRect(x: 110, y: y, width: 240, height: 24))
            input.setAccessibilityLabel(name)
            input.stringValue = values[name] ?? ""
            view.addSubview(caption)
            view.addSubview(input)
            previous?.nextKeyView = input
            previous = input
            inputs[name] = input
            y -= 36
        }
        status.frame = NSRect(x: 20, y: 22, width: 150, height: 22)
        status.stringValue = "Status: \(values["Status"] ?? "Draft")"
        view.addSubview(status)
        let save = NSButton(title: "Save", target: self, action: #selector(saveForm))
        save.frame = NSRect(x: 180, y: 18, width: 80, height: 30)
        let send = NSButton(title: "Send", target: self, action: #selector(sendForm))
        send.frame = NSRect(x: 270, y: 18, width: 80, height: 30)
        view.addSubview(save)
        view.addSubview(send)
        window.initialFirstResponder = inputs[fields[0]]
    }

    func write(status next: String, shown: String) {
        for name in fields {
            values[name] = inputs[name]?.stringValue ?? ""
        }
        values["Status"] = next
        let keys = ["Request"] + fields + ["Status"]
        let lines = keys.map { "  \(quoted($0)): \(quoted(values[$0] ?? ""))" }
        let text = "{\n" + lines.joined(separator: ",\n") + "\n}\n"
        try? text.write(to: url, atomically: true, encoding: .utf8)
        status.stringValue = "Status: \(shown)"
    }

    @objc func saveForm() { write(status: values["Status"] ?? "Draft", shown: "Saved") }

    @objc func sendForm() { write(status: "Sent", shown: "Sent") }
}

final class Delegate: NSObject, NSApplicationDelegate {
    var forms: [Form] = []

    func applicationDidFinishLaunching(_ notification: Notification) {
        let folder = formsFolder()
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        for (index, name) in names.sorted().filter({ $0.hasSuffix(".json") }).enumerated() {
            let form = Form(url: folder.appendingPathComponent(name))
            form.window.setFrameOrigin(NSPoint(x: 520 + 30 * CGFloat(index), y: 380 - 30 * CGFloat(index)))
            form.window.makeKeyAndOrderFront(nil)
            forms.append(form)
        }
        NSApp.activate(ignoringOtherApps: true)
    }
}

let app = NSApplication.shared
let delegate = Delegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
