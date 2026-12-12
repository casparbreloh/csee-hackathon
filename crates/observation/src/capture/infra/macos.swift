import AppKit
import ApplicationServices
import Foundation

// Native-only transport. Rust owns normalization, context and session identity.
enum CapturedSelection: Equatable {
    case unknown
    case empty
    case selected(String)

    var payload: [String: String] {
        switch self {
        case .unknown: return ["state": "unknown"]
        case .empty: return ["state": "empty"]
        case .selected(let value): return ["state": "selected", "value": value]
        }
    }
}

struct RequestProfiles: Decodable {
    struct RequestId: Decodable {
        let prefix: String
        let digits: Int

        func matches(_ text: String) -> Bool {
            let bytes = text.utf8
            return bytes.starts(with: prefix.utf8) && bytes.count == prefix.utf8.count + digits &&
                bytes.dropFirst(prefix.utf8.count).allSatisfy { (48...57).contains($0) }
        }
    }

    struct Mail: Decodable {
        let bundleIds: [String]
        let windowSubrole: String
        let subjectPrefix: String
    }

    struct Numbers: Decodable {
        let bundleIds: [String]
        let windowTitles: [String]
        let focusRole: String
        let parentRole: String
        let summaryRole: String
        let summaryChildRole: String
        let summaryLabel: String
        let summaryLabelIndex: Int
        let summaryValueIndex: Int
    }

    struct Finder: Decodable {
        let bundleIds: [String]
        let windowTitles: [String]
        let focusRole: String
        let selectedRowsAttribute: String
        let selectedCellsAttribute: String
        let filenameRole: String
        let filenameSuffix: String
    }

    let version: Int
    let requestId: RequestId
    let mail: Mail
    let numbers: Numbers
    let finder: Finder

    static func load(_ arguments: [String]) throws -> Self? {
        guard !arguments.contains("--check-permission"),
              arguments.contains("--purchase-selections") || arguments.contains("--mail-numbers") else { return nil }
        guard let index = arguments.firstIndex(of: "--request-profiles"), index + 1 < arguments.count else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let profiles = try decoder.decode(Self.self, from: Data(arguments[index + 1].utf8))
        guard profiles.version == 1 else { throw CocoaError(.fileReadCorruptFile) }
        return profiles
    }
}

final class Collector {
    var workspaceToken: NSObjectProtocol?
    var observer: AXObserver?
    var application: AXUIElement?
    var focusedElement: AXUIElement?
    var currentApp: NSRunningApplication?
    var trusted = false
    let purchaseSelections = CommandLine.arguments.contains("--purchase-selections")
    let mailNumbers = CommandLine.arguments.contains("--mail-numbers")
    let profiles: RequestProfiles?
    var scopedCapture: Bool { profiles != nil }
    var selectionSampled = false
    var selectedWindow: String?
    var lastSelection = CapturedSelection.unknown

    init(profiles: RequestProfiles?) {
        self.profiles = profiles
    }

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
        if scopedCapture {
            _ = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
                self?.refreshScopedCapture()
            }
        }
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
        selectionSampled = false
        emit("app_activated", ["app": identity(app)])
        if scopedCapture {
            refreshScopedCapture()
            return
        }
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

    func limitedElements(_ node: AXUIElement, _ key: String, _ limit: Int) -> [AXUIElement]? {
        var values: CFArray?
        let status = AXUIElementCopyAttributeValues(node, key as CFString, 0, limit + 1, &values)
        guard status == .success, let elements = values as? [AXUIElement], elements.count <= limit else { return nil }
        return elements
    }

    func numbersRequest(_ focus: AXUIElement, _ profile: RequestProfiles.Numbers, _ id: RequestProfiles.RequestId) -> String? {
        guard stringAttribute(focus, kAXRoleAttribute) == profile.focusRole,
              let parent = elementAttribute(focus, kAXParentAttribute).1,
              stringAttribute(parent, kAXRoleAttribute) == profile.parentRole,
              let siblings = limitedElements(parent, kAXChildrenAttribute, 8) else { return nil }
        let values = siblings.compactMap { sibling -> String? in
            guard !CFEqual(sibling, focus), stringAttribute(sibling, kAXRoleAttribute) == profile.summaryRole,
                  let children = limitedElements(sibling, kAXChildrenAttribute, 3), children.count == 2,
                  children.indices.contains(profile.summaryLabelIndex), children.indices.contains(profile.summaryValueIndex),
                  profile.summaryLabelIndex != profile.summaryValueIndex,
                  children.allSatisfy({ stringAttribute($0, kAXRoleAttribute) == profile.summaryChildRole &&
                      stringAttribute($0, kAXSubroleAttribute) != kAXSecureTextFieldSubrole }),
                  stringAttribute(children[profile.summaryLabelIndex], kAXValueAttribute) == profile.summaryLabel,
                  let value = stringAttribute(children[profile.summaryValueIndex], kAXValueAttribute), id.matches(value) else { return nil }
            return value
        }
        return values.count == 1 ? values[0] : nil
    }

    func finderSelection(_ focus: AXUIElement, _ profile: RequestProfiles.Finder, _ id: RequestProfiles.RequestId) -> CapturedSelection {
        guard stringAttribute(focus, kAXRoleAttribute) == profile.focusRole else { return .unknown }
        var selectedRows: CFIndex = 0
        guard AXUIElementGetAttributeValueCount(focus, profile.selectedRowsAttribute as CFString, &selectedRows) == .success else {
            return .unknown
        }
        if selectedRows == 0 { return .empty }
        guard selectedRows == 1,
              let cells = limitedElements(focus, profile.selectedCellsAttribute, 8) else { return .unknown }
        var names: [String] = []
        for cell in cells {
            guard let children = limitedElements(cell, kAXChildrenAttribute, 4) else { return .unknown }
            for child in children {
                guard stringAttribute(child, kAXRoleAttribute) == profile.filenameRole,
                      stringAttribute(child, kAXSubroleAttribute) != kAXSecureTextFieldSubrole,
                      let name = stringAttribute(child, kAXValueAttribute), name.hasSuffix(profile.filenameSuffix),
                      id.matches(String(name.dropLast(profile.filenameSuffix.count))) else { continue }
                names.append(name)
            }
        }
        return names.count == 1 ? .selected(names[0]) : .unknown
    }

    func refreshScopedCapture() {
        if AXIsProcessTrusted() != trusted {
            reportPermission()
            selectionSampled = false
        }
        guard trusted, let app = currentApp, let bundleId = app.bundleIdentifier, let profiles = profiles,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier else { return }
        if mailNumbers && profiles.mail.bundleIds.contains(bundleId) {
            refreshMailTitle(app, profiles.mail, profiles.requestId)
            return
        }
        let isNumbers = profiles.numbers.bundleIds.contains(bundleId)
        let isFinder = purchaseSelections && profiles.finder.bundleIds.contains(bundleId)
        guard isNumbers || isFinder else { return }
        let allowedTitles = isNumbers ? profiles.numbers.windowTitles : profiles.finder.windowTitles
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 0.2)
        let window = elementAttribute(root, kAXFocusedWindowAttribute).1
        let title = window.flatMap { stringAttribute($0, kAXTitleAttribute) }.flatMap { allowedTitles.contains($0) ? $0 : nil }
        var selection = CapturedSelection.unknown
        if title != nil, let focus = elementAttribute(root, kAXFocusedUIElementAttribute).1 {
            if isFinder {
                selection = finderSelection(focus, profiles.finder, profiles.requestId)
            } else if let id = numbersRequest(focus, profiles.numbers, profiles.requestId) {
                selection = .selected(id)
            }
        }
        guard recordSample(app, title, selection) else { return }
        emit("selection_changed", [
            "app": identity(app),
            "window_title": title as Any? ?? NSNull(),
            "selection": selection.payload
        ])
    }

    func refreshMailTitle(_ app: NSRunningApplication, _ profile: RequestProfiles.Mail, _ id: RequestProfiles.RequestId) {
        let prefix = profile.subjectPrefix
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 0.2)
        let title: String?
        if let window = elementAttribute(root, kAXFocusedWindowAttribute).1,
           stringAttribute(window, kAXSubroleAttribute) == profile.windowSubrole,
           let subject = stringAttribute(window, kAXTitleAttribute),
           subject.hasPrefix(prefix), id.matches(String(subject.dropFirst(prefix.count))) {
            title = subject
        } else {
            title = nil
        }
        guard recordSample(app, title, .unknown) else { return }
        emit("window_focused", ["app": identity(app), "title": title as Any? ?? NSNull()])
    }

    func recordSample(_ app: NSRunningApplication, _ title: String?, _ selection: CapturedSelection) -> Bool {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
              !selectionSampled || title != selectedWindow || selection != lastSelection else { return false }
        selectionSampled = true
        selectedWindow = title
        lastSelection = selection
        return true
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

let collector: Collector
do {
    collector = Collector(profiles: try RequestProfiles.load(CommandLine.arguments))
} catch {
    FileHandle.standardError.write(Data("Invalid scoped capture request profiles: \(error)\n".utf8))
    exit(1)
}
collector.start()
if !CommandLine.arguments.contains("--check-permission") {
    if let index = CommandLine.arguments.firstIndex(of: "--duration-seconds"),
       index + 1 < CommandLine.arguments.count,
       let duration = Double(CommandLine.arguments[index + 1]), duration > 0 {
        _ = Timer.scheduledTimer(withTimeInterval: duration, repeats: false) { _ in exit(0) }
    }
    RunLoop.main.run()
}
