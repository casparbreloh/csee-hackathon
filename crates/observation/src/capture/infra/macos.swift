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

struct ChangeOptions: Decodable {
    let deniedBundleIds: [String]
    let numbersBundleIds: [String]
    let numbersDocumentIds: Bool
    let numbersTableOnly: String?
    let fileRoot: String?

    static func load(_ arguments: [String]) throws -> Self? {
        guard !arguments.contains("--check-permission"), let index = arguments.firstIndex(of: "--changes") else { return nil }
        guard index + 1 < arguments.count else { throw CocoaError(.fileReadCorruptFile) }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(Self.self, from: Data(arguments[index + 1].utf8))
    }

    func denies(_ app: NSRunningApplication) -> Bool {
        guard let bundleId = app.bundleIdentifier else { return true }
        return deniedBundleIds.contains(bundleId)
    }

    func isNumbers(_ app: NSRunningApplication) -> Bool {
        app.bundleIdentifier.map(numbersBundleIds.contains) ?? false
    }
}

// Reads the table that holds the selection in the front Numbers document, with the same
// cell text rules as Desktop's trusted read. Separator is U+001F.
let numbersProbe = """
tell application id "BUNDLE"
    try
        set book to front document
        repeat with grid in tables of active sheet of book
            set picked to missing value
            try
                set picked to selection range of grid
            end try
            if picked is not missing value and (TABLE_FILTER) then return (BOOK_KEY) & (character id 31) & (name of grid) & (character id 31) & (name of picked)
        end repeat
    end try
    return ""
end tell
"""

// Reads the single selected Finder item as a POSIX path, or "" when there is none.
let finderPicked = """
tell application "Finder"
    try
        if (count of Finder windows) is 0 then return ""
        set picked to selection
        if (count of picked) is not 1 then return ""
        return POSIX path of (item 1 of picked as alias)
    end try
    return ""
end tell
"""

let finderBundleId = "com.apple.finder"

let numbersRead = """
tell application id "BUNDLE"
    try
        set book to front document
        repeat with grid in tables of active sheet of book
            set picked to missing value
            try
                set picked to selection range of grid
            end try
            if picked is not missing value and (TABLE_FILTER) then
                set bookName to BOOK_KEY
                set gridName to name of grid
                tell grid
                    set across to column count
                    if across * (row count) > 20000 then return ""
                    set headers to header row count
                    set firstCell to cell 1 of picked
                    set firstRow to address of row of firstCell
                    set firstColumn to address of column of firstCell
                    set pickedRows to count of rows of picked
                    set pickedColumns to count of columns of picked
                    set flat to value of every cell
                end tell
                set texts to {}
                repeat with entry in flat
                    set end of texts to my cellText(contents of entry)
                end repeat
                set AppleScript's text item delimiters to (character id 31)
                return ({bookName, gridName, headers, firstRow, firstColumn, pickedRows, pickedColumns, across} as text) & (character id 31) & (texts as text)
            end if
        end repeat
    end try
    return ""
end tell

on cellText(entry)
    if entry is missing value then return ""
    return entry as text
end cellText
"""

let editableRoles: Set<String> = ["AXTextField", "AXTextArea", "AXComboBox"]
let gridRoles: Set<String> = ["AXCell", "AXRow", "AXColumn", "AXTable", "AXGrid"]
let maxFieldBytes = 256 * 1024

final class Collector {
    struct Watch {
        let element: AXUIElement
        let role: String
        let label: String?
        let observer: AXObserver?
    }

    enum Update {
        case activate(NSRunningApplication)
        case focus(windowChanged: Bool)
        case value(AXUIElement)
        case finder
        case numbers
    }

    var workspaceToken: NSObjectProtocol?
    var observer: AXObserver?
    var application: AXUIElement?
    var watch: Watch?
    var collecting = false
    var pending: Update?
    var currentApp: NSRunningApplication?
    var trusted = false
    let purchaseSelections = CommandLine.arguments.contains("--purchase-selections")
    let mailNumbers = CommandLine.arguments.contains("--mail-numbers")
    let profiles: RequestProfiles?
    var scopedCapture: Bool { profiles != nil }
    var selectionSampled = false
    var selectedWindow: String?
    var lastSelection = CapturedSelection.unknown
    let changes: ChangeOptions?
    var generalCapture: Bool { !scopedCapture && changes == nil }
    var tableKey: String?
    var numbersRefreshQueued = false
    var scripts: [String: NSAppleScript] = [:]
    var reportedScriptErrors: Set<Int> = []
    var fileStream: FSEventStreamRef?
    var pendingRenames: [UInt64: (path: String, at: Date)] = [:]
    var finderPath: String?

    init(profiles: RequestProfiles?, changes: ChangeOptions?) {
        self.profiles = profiles
        self.changes = changes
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
            self?.collect(.activate(app))
        }
        if let app = NSWorkspace.shared.frontmostApplication { collect(.activate(app)) }
        if let changes = changes {
            if let root = changes.fileRoot { watchFiles(root) }
            _ = Timer.scheduledTimer(withTimeInterval: 0.3, repeats: true) { [weak self] _ in
                self?.collect(.numbers)
            }
        }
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
        stopWatching()
    }

    func watchesFields(_ app: NSRunningApplication) -> Bool {
        guard let changes = changes else { return false }
        return changes.numbersTableOnly == nil && !changes.denies(app) && !changes.isNumbers(app)
    }

    func notified(_ source: AXObserver, _ element: AXUIElement, _ name: String) {
        if observer === source, let app = currentApp, changes?.isNumbers(app) == true {
            queueNumbersRefresh()
        } else if name == kAXValueChangedNotification as String {
            guard let watch = watch, watch.observer === source, CFEqual(watch.element, element) else { return }
            collect(.value(element))
        } else if observer === source {
            if changes != nil, name == kAXSelectedRowsChangedNotification as String
                || name == kAXSelectedChildrenChangedNotification as String {
                collect(.finder)
            } else {
                collect(.focus(windowChanged: name == kAXFocusedWindowChangedNotification as String))
            }
        }
    }

    // AX and Apple Events can run a nested event loop. Finish the current read before
    // following new focus. A value notification raised by the read itself needs no second read.
    func collect(_ update: Update) {
        if collecting {
            switch update {
            case .activate: pending = update
            case .focus, .numbers: if pending == nil { pending = update }
            case .value, .finder: break
            }
            return
        }
        collecting = true
        var next: Update? = update
        while let event = next {
            pending = nil
            switch event {
            case .activate(let app): activate(app)
            case .focus(let windowChanged): refresh(windowChanged: windowChanged)
            case .value(let element): refresh(valueFrom: element)
            case .finder: refreshFinder()
            case .numbers: refreshNumbers()
            }
            next = pending
        }
        collecting = false
    }

    func makeObserver(_ app: NSRunningApplication) -> (AXError, AXObserver?) {
        var created: AXObserver?
        let status = AXObserverCreate(app.processIdentifier, { source, element, notification, context in
            guard let context = context else { return }
            Unmanaged<Collector>.fromOpaque(context).takeUnretainedValue().notified(source, element, notification as String)
        }, &created)
        return (status, created)
    }

    func isFrontmost(_ app: NSRunningApplication) -> Bool {
        NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
    }

    func activate(_ app: NSRunningApplication) {
        guard isFrontmost(app) else { return }
        if AXIsProcessTrusted() != trusted { reportPermission() }
        let watchesNumbers = changes?.isNumbers(app) == true
        if trusted, observer != nil, currentApp?.processIdentifier == app.processIdentifier,
           currentApp?.bundleIdentifier == app.bundleIdentifier {
            if watchesNumbers { queueNumbersRefresh() } else { refresh() }
            return
        }
        if changes != nil {
            if trusted {
                leaveField()
                leaveNumbers()
            } else {
                tableKey = nil
            }
        }
        detach()
        currentApp = app
        finderPath = nil
        selectionSampled = false
        emit("app_activated", ["app": identity(app)])
        if scopedCapture {
            refreshScopedCapture()
        }
        guard generalCapture || watchesFields(app) || watchesNumbers else { return }
        guard trusted else { return }
        let element = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(element, 0.5)
        application = element
        let (status, created) = makeObserver(app)
        guard status == .success, let created = created else {
            unavailable("AXObserverCreate: \(status.rawValue)")
            return
        }
        observer = created
        let context = Unmanaged.passUnretained(self).toOpaque()
        if watchesNumbers {
            for name in [kAXFocusedWindowChangedNotification, kAXFocusedUIElementChangedNotification,
                         kAXSelectedCellsChangedNotification, kAXSelectedChildrenChangedNotification,
                         kAXSelectedRowsChangedNotification] {
                _ = AXObserverAddNotification(created, element, name as CFString, context)
            }
            CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(created), .commonModes)
            queueNumbersRefresh()
            return
        }
        for name in [kAXFocusedWindowChangedNotification, kAXFocusedUIElementChangedNotification] {
            let result = AXObserverAddNotification(created, element, name as CFString, context)
            guard result == .success || result == .notificationAlreadyRegistered else {
                unavailable("AXObserverAddNotification \(name): \(result.rawValue)")
                detach()
                return
            }
        }
        if changes != nil, app.bundleIdentifier == finderBundleId {
            for name in [kAXSelectedRowsChangedNotification, kAXSelectedChildrenChangedNotification] {
                _ = AXObserverAddNotification(created, element, name as CFString, context)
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

    func stillFocused(_ element: AXUIElement, _ app: NSRunningApplication, verify: Bool = false) -> Bool {
        guard isFrontmost(app), let application = application else { return false }
        if case .activate = pending { return false }
        if verify || pending != nil {
            guard let live = elementAttribute(application, kAXFocusedUIElementAttribute).1,
                  CFEqual(live, element), isFrontmost(app) else { return false }
            if case .focus = pending { pending = nil }
        }
        return true
    }

    func refresh(valueFrom source: AXUIElement? = nil, windowChanged: Bool = false) {
        guard let app = currentApp, let application = application, isFrontmost(app) else { return }
        guard AXIsProcessTrusted() else {
            reportPermission()
            detach()
            return
        }
        let (status, element) = elementAttribute(application, kAXFocusedUIElementAttribute)
        guard readable(status) else {
            stopWatching()
            unavailable("AXFocusedUIElement: \(status.rawValue)")
            return
        }
        if let source = source {
            guard let element = element, CFEqual(source, element), let watch = watch else { return }
            valueChanged(element, watch, app)
            return
        }
        defer {
            if changes != nil { refreshFinder() }
            // Even a role-only read can echo focus on controls we do not watch.
            if case .focus = pending, let element = element { _ = stillFocused(element, app) }
        }
        if let watch = watch, let element = element, CFEqual(watch.element, element),
           changes != nil || !windowChanged {
            // A grid can reuse a previously independent editor.
            if editableRoles.contains(watch.role), !outsideGrid(element) { invalidateWatch() }
            return
        }
        if changes != nil {
            leaveField()
            if let element = element { focus(element, application, app) }
            return
        }
        let (windowStatus, window) = elementAttribute(application, kAXFocusedWindowAttribute)
        guard readable(windowStatus) else {
            stopWatching()
            unavailable("AXFocusedWindow: \(windowStatus.rawValue)")
            return
        }
        emit("window_focused", [
            "app": identity(app),
            "title": window.flatMap { stringAttribute($0, kAXTitleAttribute) } as Any? ?? NSNull()
        ])
        stopWatching()
        if let element = element {
            focus(element, application, app)
        } else {
            emit("element_focused", ["app": identity(app), "element": NSNull()])
        }
    }

    // In-cell editors can appear as ordinary text fields inside one or more groups.
    // Inspect only the bounded parent chain on focus, never the grid's children or values.
    func outsideGrid(_ element: AXUIElement) -> Bool {
        var node = element
        for _ in 0..<8 {
            let (status, parent) = elementAttribute(node, kAXParentAttribute)
            guard let parent = parent else { return status == .noValue || status == .attributeUnsupported }
            guard let role = stringAttribute(parent, kAXRoleAttribute), !gridRoles.contains(role) else { return false }
            if role == "AXWindow" || role == "AXApplication" || role == "AXWebArea" { return true }
            node = parent
        }
        return false
    }

    func safeRole(_ element: AXUIElement, _ role: String) -> (safe: Bool, subrole: String?) {
        guard role != kAXSecureTextFieldSubrole, !gridRoles.contains(role) else { return (false, nil) }
        let (status, raw) = attribute(element, kAXSubroleAttribute)
        let subrole = raw as? String
        return (readable(status) && (raw == nil || subrole != nil) &&
                subrole != kAXSecureTextFieldSubrole && !gridRoles.contains(subrole ?? ""), subrole)
    }

    func fieldLabel(_ element: AXUIElement) -> String? {
        for name in [kAXTitleAttribute, kAXDescriptionAttribute, kAXPlaceholderValueAttribute] {
            if let text = stringAttribute(element, name), !text.isEmpty { return text }
        }
        if let title = elementAttribute(element, kAXTitleUIElementAttribute).1,
           stringAttribute(title, kAXRoleAttribute) == kAXStaticTextRole,
           safeRole(title, kAXStaticTextRole).safe {
            return stringAttribute(title, kAXValueAttribute) ?? stringAttribute(title, kAXTitleAttribute)
        }
        return nil
    }

    func focus(_ element: AXUIElement, _ application: AXUIElement, _ app: NSRunningApplication) {
        let role = stringAttribute(element, kAXRoleAttribute)
        guard let role = role, generalCapture || editableRoles.contains(role) else {
            if generalCapture { emitElement(app, role, nil, nil) }
            return
        }
        let (safe, subrole) = safeRole(element, role)
        guard safe, !editableRoles.contains(role) || outsideGrid(element) else {
            if generalCapture { emitElement(app, role, nil, nil) }
            return
        }
        let label = generalCapture
            ? stringAttribute(element, kAXTitleAttribute) ?? stringAttribute(element, kAXDescriptionAttribute)
            : fieldLabel(element)
        guard stillFocused(element, app, verify: true) else { return }
        let value = stringAttribute(element, kAXValueAttribute)
        guard stillFocused(element, app) else { return }
        if generalCapture {
            watchValue(element, role, label, app)
            emitElement(app, role, label, value)
            return
        }
        guard let value = value, value.utf8.count <= maxFieldBytes else { return }
        watchValue(element, role, label, app)
        let window = elementAttribute(element, kAXWindowAttribute).1
            ?? elementAttribute(application, kAXFocusedWindowAttribute).1
        emit("field_focused", [
            "app": identity(app),
            "window_title": window.flatMap { stringAttribute($0, kAXTitleAttribute) } as Any? ?? NSNull(),
            "field": [
                "role": role,
                "subrole": subrole as Any? ?? NSNull(),
                "label": label as Any? ?? NSNull(),
                "value": value
            ]
        ])
    }

    func emitElement(_ app: NSRunningApplication, _ role: String?, _ label: String?, _ value: String?) {
        emit("element_focused", ["app": identity(app), "element": [
            "role": role as Any? ?? NSNull(),
            "label": label as Any? ?? NSNull(),
            "value": value as Any? ?? NSNull()
        ]])
    }

    // A separate run loop source lets us retire the subscription locally, without
    // messaging the previous control once it has lost focus.
    func watchValue(_ element: AXUIElement, _ role: String, _ label: String?, _ app: NSRunningApplication) {
        let (_, source) = makeObserver(app)
        if let source = source,
           AXObserverAddNotification(source, element, kAXValueChangedNotification as CFString,
                                     Unmanaged.passUnretained(self).toOpaque()) == .success {
            CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(source), .commonModes)
            watch = Watch(element: element, role: role, label: label, observer: source)
        } else {
            watch = Watch(element: element, role: role, label: label, observer: nil)
        }
    }

    func stopWatching() {
        if let source = watch?.observer {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(source), .commonModes)
        }
        watch = nil
    }

    func invalidateWatch() {
        // A null FieldValue would still commit a previous, possibly partial edit.
        stopWatching()
        unavailable("Focused value unavailable")
    }

    func valueChanged(_ element: AXUIElement, _ watch: Watch, _ app: NSRunningApplication) {
        guard stringAttribute(element, kAXRoleAttribute) == watch.role,
              safeRole(element, watch.role).safe, stillFocused(element, app) else {
            invalidateWatch()
            return
        }
        let value = stringAttribute(element, kAXValueAttribute)
        guard stillFocused(element, app) else {
            invalidateWatch()
            return
        }
        if generalCapture {
            emitElement(app, watch.role, watch.label, value)
        } else if let value = value, value.utf8.count <= maxFieldBytes {
            emit("field_value", ["app": identity(app), "value": value])
        } else {
            invalidateWatch()
        }
    }

    func leaveField() {
        guard watch != nil, let app = currentApp else { return }
        stopWatching()
        // Changes already holds the last observed value. Never ask a departed control for a final value.
        emit("field_left", ["app": identity(app), "value": NSNull()])
    }

    func appleScriptString(_ text: String) -> String {
        "\"" + text.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"") + "\""
    }

    func runNumbers(_ template: String, _ bundleId: String) -> String? {
        let filter = changes?.numbersTableOnly.map { "name of grid is " + appleScriptString($0) } ?? "true"
        return runScript(template.replacingOccurrences(of: "BUNDLE", with: bundleId)
            .replacingOccurrences(of: "TABLE_FILTER", with: filter)
            .replacingOccurrences(of: "BOOK_KEY", with: changes?.numbersDocumentIds == true ? "id of book" : "name of book"))
    }

    func refreshFinder() {
        guard changes != nil, trusted, let app = currentApp, app.bundleIdentifier == finderBundleId,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
              let path = runScript(finderPicked), path != finderPath else { return }
        finderPath = path
        guard !path.isEmpty else { return }
        emit("file_selected", ["app": identity(app), "path": path])
    }

    func runScript(_ source: String) -> String? {
        let script: NSAppleScript
        if let cached = scripts[source] {
            script = cached
        } else {
            guard let created = NSAppleScript(source: source) else { return nil }
            var error: NSDictionary?
            created.compileAndReturnError(&error)
            scripts[source] = created
            script = created
        }
        var error: NSDictionary?
        let reply = script.executeAndReturnError(&error)
        if let error = error {
            let code = (error[NSAppleScript.errorNumber] as? NSNumber)?.intValue ?? 0
            if reportedScriptErrors.insert(code).inserted {
                FileHandle.standardError.write(Data("Script read failed: AppleScript error \(code)\n".utf8))
            }
            return nil
        }
        return reply.stringValue
    }

    func queueNumbersRefresh() {
        guard !numbersRefreshQueued else { return }
        numbersRefreshQueued = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.numbersRefreshQueued = false
            self.collect(.numbers)
        }
    }

    func refreshNumbers() {
        if changes?.numbersDocumentIds == true && AXIsProcessTrusted() != trusted {
            reportPermission()
            tableKey = nil
        }
        guard let changes = changes, trusted, let app = currentApp, changes.isNumbers(app),
              let bundleId = app.bundleIdentifier,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
              let key = runNumbers(numbersProbe, bundleId) else { return }
        if key.isEmpty {
            tableKey = nil
            return
        }
        guard key != tableKey else { return }
        let previous = tableKey
        tableKey = key
        if !readTable(app, bundleId), changes.numbersDocumentIds {
            tableKey = nil
            if previous != nil {
                unavailable("Numbers table could not be read")
            }
        }
    }

    func leaveNumbers() {
        guard tableKey != nil, let app = currentApp, let bundleId = app.bundleIdentifier else { return }
        tableKey = nil
        if changes?.numbersTableOnly == nil {
            readTable(app, bundleId)
        }
    }

    @discardableResult
    func readTable(_ app: NSRunningApplication, _ bundleId: String) -> Bool {
        guard let reply = runNumbers(numbersRead, bundleId), !reply.isEmpty else { return false }
        let parts = reply.components(separatedBy: "\u{1F}")
        guard parts.count >= 8, let headers = Int(parts[2]), let firstRow = Int(parts[3]),
              let firstColumn = Int(parts[4]), let pickedRows = Int(parts[5]),
              let pickedColumns = Int(parts[6]), let across = Int(parts[7]), across > 0 else { return false }
        let cells = Array(parts.dropFirst(8))
        guard cells.count % across == 0 else { return false }
        let rows = stride(from: 0, to: cells.count, by: across).map { Array(cells[$0..<($0 + across)]) }
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 0.2)
        let title = elementAttribute(root, kAXFocusedWindowAttribute).1.flatMap { stringAttribute($0, kAXTitleAttribute) }
        emit("table_read", [
            "app": identity(app),
            "window_title": title as Any? ?? NSNull(),
            "table": [
                "document": parts[0],
                "table": parts[1],
                "header_rows": headers,
                "selection": ["row": firstRow - 1, "column": firstColumn - 1,
                              "rows": pickedRows, "columns": pickedColumns],
                "rows": rows
            ]
        ])
        return true
    }

    func watchFiles(_ root: String) {
        var context = FSEventStreamContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
                                           retain: nil, release: nil, copyDescription: nil)
        let flags = FSEventStreamCreateFlags(kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagUseCFTypes |
                                             kFSEventStreamCreateFlagUseExtendedData | kFSEventStreamCreateFlagNoDefer)
        guard let stream = FSEventStreamCreate(nil, { _, info, count, paths, flags, _ in
            guard let info = info else { return }
            Unmanaged<Collector>.fromOpaque(info).takeUnretainedValue().filesChanged(count, paths, flags)
        }, &context, [root] as CFArray, FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 0.2, flags) else { return }
        FSEventStreamSetDispatchQueue(stream, DispatchQueue.main)
        FSEventStreamStart(stream)
        fileStream = stream
    }

    func filesChanged(_ count: Int, _ paths: UnsafeMutableRawPointer, _ flags: UnsafePointer<FSEventStreamEventFlags>) {
        guard let entries = Unmanaged<CFArray>.fromOpaque(paths).takeUnretainedValue() as? [[String: Any]] else { return }
        let now = Date()
        pendingRenames = pendingRenames.filter { now.timeIntervalSince($0.value.at) < 5 }
        for index in 0..<min(count, entries.count) {
            let flag = Int(flags[index])
            guard flag & kFSEventStreamEventFlagItemRenamed != 0, flag & kFSEventStreamEventFlagItemIsFile != 0,
                  flag & kFSEventStreamEventFlagItemIsSymlink == 0,
                  let path = entries[index]["path"] as? String,
                  let id = (entries[index]["fileID"] as? NSNumber)?.uint64Value else { continue }
            guard let other = pendingRenames[id], other.path != path else {
                pendingRenames[id] = (path, now)
                continue
            }
            pendingRenames[id] = nil
            let otherExists = FileManager.default.fileExists(atPath: other.path)
            let pathExists = FileManager.default.fileExists(atPath: path)
            if pathExists && !otherExists {
                emit("file_moved", ["from": other.path, "to": path])
            } else if otherExists && !pathExists {
                emit("file_moved", ["from": path, "to": other.path])
            }
        }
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
    collector = Collector(profiles: try RequestProfiles.load(CommandLine.arguments),
                          changes: try ChangeOptions.load(CommandLine.arguments))
} catch {
    FileHandle.standardError.write(Data("Invalid capture options: \(error)\n".utf8))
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
