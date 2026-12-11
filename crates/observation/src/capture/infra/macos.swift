import AppKit
import ApplicationServices
import Foundation

// Native-only transport. Rust owns normalization, context and session identity.
final class Collector {
    var workspaceToken: NSObjectProtocol?
    var observer: AXObserver?
    var application: AXUIElement?
    var focusedElement: AXUIElement?
    var currentApp: NSRunningApplication?
    var trusted = false

    func emit(_ kind: String, _ fields: [String: Any] = [:]) {
        var payload = fields
        payload["kind"] = kind
        payload["observed_at_ms"] = UInt64(Date().timeIntervalSince1970 * 1000)
        do {
            var data = try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
            data.append(0x0a)
            try FileHandle.standardOutput.write(contentsOf: data)
        } catch {
            // A disconnected consumer must not leave a background watcher behind.
            exit(1)
        }
    }

    func identity(_ app: NSRunningApplication) -> [String: Any] {
        ["pid": Int(app.processIdentifier),
         "bundle_id": app.bundleIdentifier as Any? ?? NSNull(),
         "name": app.localizedName ?? "Unknown application"]
    }

    func reportPermission(request: Bool = false) {
        if request {
            let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
            trusted = AXIsProcessTrustedWithOptions(options)
        } else {
            trusted = AXIsProcessTrusted()
        }
        emit("accessibility_permission", ["granted": trusted])
    }

    func start() {
        reportPermission(request: CommandLine.arguments.contains("--request-permission"))
        if CommandLine.arguments.contains("--check-permission") { return }
        workspaceToken = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil, queue: .main
        ) { [weak self] notification in
            guard let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            self?.activate(app)
        }
        if let app = NSWorkspace.shared.frontmostApplication { activate(app) }
    }

    func detach() {
        if let observer = observer {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
        }
        observer = nil
        application = nil
        focusedElement = nil
    }

    func activate(_ app: NSRunningApplication) {
        detach()
        currentApp = app
        emit("app_activated", ["app": identity(app)])
        if AXIsProcessTrusted() != trusted { reportPermission() }
        guard trusted else { return }
        let element = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(element, 0.5)
        application = element
        var created: AXObserver?
        let status = AXObserverCreate(app.processIdentifier, { _, _, _, context in
            guard let context = context else { return }
            Unmanaged<Collector>.fromOpaque(context).takeUnretainedValue().refresh()
        }, &created)
        guard status == .success, let created = created else {
            unavailable("AXObserverCreate: \(status.rawValue)")
            return
        }
        observer = created
        let context = Unmanaged.passUnretained(self).toOpaque()
        for name in [kAXFocusedWindowChangedNotification, kAXFocusedUIElementChangedNotification] {
            let result = AXObserverAddNotification(created, element, name as CFString, context)
            guard result == .success || result == .notificationAlreadyRegistered else {
                unavailable("AXObserverAddNotification \(name): \(result.rawValue)")
                detach()
                return
            }
        }
        CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(created), .commonModes)
        refresh()
    }

    func unavailable(_ reason: String) {
        guard let app = currentApp else { return }
        emit("accessibility_unavailable", ["app": identity(app), "reason": reason])
    }

    func attribute(_ element: AXUIElement, _ name: String) -> (AXError, CFTypeRef?) {
        var value: CFTypeRef?
        let result = AXUIElementCopyAttributeValue(element, name as CFString, &value)
        return (result, value)
    }

    func elementAttribute(_ element: AXUIElement, _ name: String) -> (AXError, AXUIElement?) {
        let (result, value) = attribute(element, name)
        guard result == .success, let value = value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
            return (result, nil)
        }
        return (result, (value as! AXUIElement))
    }

    func stringAttribute(_ element: AXUIElement, _ name: String) -> String? {
        let (result, value) = attribute(element, name)
        guard result == .success else { return nil }
        return value as? String
    }

    func readable(_ result: AXError) -> Bool {
        result == .success || result == .noValue || result == .attributeUnsupported
    }

    func refresh() {
        guard let app = currentApp, let application = application,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier else { return }
        guard AXIsProcessTrusted() else {
            reportPermission()
            detach()
            return
        }
        let (windowStatus, window) = elementAttribute(application, kAXFocusedWindowAttribute)
        guard readable(windowStatus) else {
            unavailable("AXFocusedWindow: \(windowStatus.rawValue)")
            return
        }
        emit("window_focused", [
            "app": identity(app),
            "title": window.flatMap { stringAttribute($0, kAXTitleAttribute) } as Any? ?? NSNull()
        ])
        let (focusStatus, element) = elementAttribute(application, kAXFocusedUIElementAttribute)
        guard readable(focusStatus) else {
            unavailable("AXFocusedUIElement: \(focusStatus.rawValue)")
            return
        }
        if let old = focusedElement, let observer = observer {
            AXObserverRemoveNotification(observer, old, kAXValueChangedNotification as CFString)
        }
        focusedElement = element
        guard let element = element else {
            emit("element_focused", ["app": identity(app), "element": NSNull()])
            return
        }
        if let observer = observer {
            // Some controls do not support value-change notifications; focus capture still works.
            _ = AXObserverAddNotification(observer, element, kAXValueChangedNotification as CFString,
                                          Unmanaged.passUnretained(self).toOpaque())
        }
        let role = stringAttribute(element, kAXRoleAttribute)
        let subrole = stringAttribute(element, kAXSubroleAttribute)
        let label = stringAttribute(element, kAXTitleAttribute)
            ?? stringAttribute(element, kAXDescriptionAttribute)
        // Never request AXValue from a secure text field. Ordinary editable values are retained.
        let value = subrole == kAXSecureTextFieldSubrole ? nil : stringAttribute(element, kAXValueAttribute)
        emit("element_focused", ["app": identity(app), "element": [
            "role": role as Any? ?? NSNull(),
            "label": label as Any? ?? NSNull(),
            "value": value as Any? ?? NSNull()
        ]])
    }

    deinit {
        detach()
        if let token = workspaceToken { NSWorkspace.shared.notificationCenter.removeObserver(token) }
    }
}

// Rust holds the stdin pipe open. Parent exit closes it, even on abrupt termination.
// This also stops an idle helper that would otherwise never write to a broken stdout.
DispatchQueue.global().async {
    _ = FileHandle.standardInput.readDataToEndOfFile()
    exit(0)
}

let collector = Collector()
collector.start()
if !CommandLine.arguments.contains("--check-permission") {
    if let index = CommandLine.arguments.firstIndex(of: "--duration-seconds"),
       index + 1 < CommandLine.arguments.count,
       let duration = Double(CommandLine.arguments[index + 1]), duration > 0 {
        _ = Timer.scheduledTimer(withTimeInterval: duration, repeats: false) { _ in exit(0) }
    }
    RunLoop.main.run()
}
