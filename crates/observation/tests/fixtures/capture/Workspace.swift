import ApplicationServices
import Foundation

// Compile alongside the unmodified capture executable. Every app, notification and
// AX element is local to this process, including the observer's run loop source.
typealias AXUIElement = NSString
func AXUIElementGetTypeID() -> CFTypeID { CFStringGetTypeID() }
let AXUIElementCreateApplication: (pid_t) -> AXUIElement = { "app-\($0)" as NSString }
func AXUIElementSetMessagingTimeout(_ element: AXUIElement, _ timeout: Float) {}
func AXIsProcessTrusted() -> Bool { NSWorkspace.shared.trusted }

struct NSRunningApplication {
    let processIdentifier: pid_t
    let bundleIdentifier: String?
    var localizedName: String? { bundleIdentifier }
}

final class AXObserver {
    typealias Callback = (AXObserver, AXUIElement, CFString, UnsafeMutableRawPointer?) -> Void
    let callback: Callback
    var context: UnsafeMutableRawPointer?
    var subscriptions: [String: AXUIElement] = [:]
    let source: CFRunLoopSource
    let token = NSObject()

    init(_ callback: @escaping Callback) {
        self.callback = callback
        var context = CFRunLoopSourceContext()
        context.info = Unmanaged.passUnretained(token).toOpaque()
        context.perform = { _ in }
        source = CFRunLoopSourceCreate(nil, 0, &context)
    }
}

func AXObserverCreate(_ pid: pid_t, _ callback: @escaping AXObserver.Callback, _ result: inout AXObserver?) -> AXError {
    let observer = AXObserver(callback)
    NSWorkspace.shared.observers.append(observer)
    result = observer
    return .success
}

func AXObserverGetRunLoopSource(_ observer: AXObserver) -> CFRunLoopSource { observer.source }

@discardableResult
func AXObserverAddNotification(_ observer: AXObserver, _ element: AXUIElement, _ name: CFString,
                               _ context: UnsafeMutableRawPointer) -> AXError {
    observer.context = context
    observer.subscriptions[name as String] = element
    if name as String == kAXValueChangedNotification { NSWorkspace.shared.log("subscribe \(element)") }
    return .success
}

@discardableResult
func AXObserverRemoveNotification(_ observer: AXObserver, _ element: AXUIElement, _ name: CFString) -> AXError {
    observer.subscriptions[name as String] = nil
    NSWorkspace.shared.log("unsubscribe \(element)")
    return .success
}

func AXUIElementCopyAttributeValue(_ element: AXUIElement, _ name: CFString, _ value: inout CFTypeRef?) -> AXError {
    let desk = NSWorkspace.shared
    let key = name as String
    desk.log("\(element) \(key)")
    switch key {
    case kAXFocusedWindowAttribute, kAXWindowAttribute: value = "window" as NSString
    case kAXFocusedUIElementAttribute: value = desk.focus
    case kAXRoleAttribute:
        if element == "Cell", desk.focus == element, desk.echoFocus {
            desk.echoFocus = false
            desk.notify(kAXFocusedUIElementChangedNotification, element)
        }
        value = (desk.roles[element] ?? "AXTextField") as NSString
    case kAXSubroleAttribute:
        if element == "Unknown" { return .cannotComplete }
        value = desk.subroles[element] as NSString?
    case kAXParentAttribute: value = desk.parents[element] ?? "window" as NSString
    case kAXTitleAttribute:
        if element == "Departing" { desk.focus = "Cell" }
        value = element
    case kAXValueAttribute:
        if !desk.trusted {
            desk.log("untrusted read \(element)")
        } else if element != desk.focus || desk.frontmostApplication?.processIdentifier != desk.focusPID {
            desk.log("stale read \(element)")
        }
        if let action = desk.onRead {
            desk.onRead = nil
            action()
        }
        value = desk.values[element] as NSString?
    default: return .attributeUnsupported
    }
    return value == nil ? .noValue : .success
}

func AXUIElementCopyAttributeValues(_ element: AXUIElement, _ key: CFString, _ index: Int, _ count: Int,
                                    _ values: inout CFArray?) -> AXError { fatalError("unexpected tree scan") }
func AXUIElementGetAttributeValueCount(_ element: AXUIElement, _ key: CFString, _ count: inout CFIndex) -> AXError {
    fatalError("unexpected selection read")
}

final class NSWorkspace {
    static let shared = NSWorkspace()
    static let didActivateApplicationNotification = Notification.Name("activate")
    static let applicationUserInfoKey = "application"
    let notificationCenter = NotificationCenter()
    var frontmostApplication: NSRunningApplication? = .init(processIdentifier: 1, bundleIdentifier: "org.example.forms")
    var observers: [AXObserver] = []
    var trusted = true
    var echoFocus = true
    var focus: AXUIElement? = "Owner"
    var focusPID: pid_t = 1
    var roles: [AXUIElement: String] = [
        "window": "AXWindow", "Cell": "AXCell", "Group": "AXGroup", "Secret": "AXSecureTextField",
        "Status": "AXComboBox", "Draft": "AXTextArea", "Control": "AXSlider"
    ]
    var parents: [AXUIElement: AXUIElement] = ["Editor": "Group", "Group": "Cell"]
    var subroles: [AXUIElement: String] = ["Password": "AXSecureTextField"]
    var values: [AXUIElement: String] = ["Owner": "", "Status": "Open", "Cell": "hidden", "Editor": "hidden", "Password": "hidden"]
    var onRead: (() -> Void)?

    init() {
        alarm(5)
        DispatchQueue.main.async { self.run() }
    }

    func log(_ message: String) {
        FileHandle.standardError.write(Data("\(message)\n".utf8))
    }

    func notify(_ name: String, _ element: AXUIElement) {
        for observer in observers where CFRunLoopContainsSource(CFRunLoopGetMain(), observer.source, .defaultMode) {
            guard let target = observer.subscriptions[name], target == element || target.hasPrefix("app-") else { continue }
            observer.callback(observer, element, name as CFString, observer.context)
        }
    }

    func move(_ element: AXUIElement) {
        focus = element
        log("focus \(element)")
        notify(kAXFocusedUIElementChangedNotification, element)
    }

    func activate(_ pid: pid_t, _ name: String) {
        let app = NSRunningApplication(processIdentifier: pid, bundleIdentifier: "org.example.\(name)")
        frontmostApplication = app
        focusPID = pid
        notificationCenter.post(name: Self.didActivateApplicationNotification, object: nil, userInfo: [Self.applicationUserInfoKey: app])
    }

    func run() {
        let first = observers.first { $0.subscriptions[kAXValueChangedNotification] == "Owner" }!
        move("Owner")
        onRead = {
            self.notify(kAXValueChangedNotification, "Owner")
            self.notify(kAXFocusedUIElementChangedNotification, "Owner")
        }
        values["Owner"] = "Morgan"
        notify(kAXValueChangedNotification, "Owner")
        activate(1, "forms")
        values["Owner"] = "wrong"
        move("Status")
        values["Status"] = "Reviewed"
        notify(kAXValueChangedNotification, "Status")
        focus = "Cell"
        log("late")
        notify(kAXValueChangedNotification, "Status")
        move("Cell")
        move("Editor")
        move("Password")
        move("Secret")
        move("Unknown")
        values["Departing"] = "hidden"
        move("Departing")
        values["Reused"] = "initial"
        move("Reused")
        parents["Reused"] = "Cell"
        move("Reused")
        values["Reused"] = "hidden"
        notify(kAXValueChangedNotification, "Reused")
        move("Control")
        notify(kAXValueChangedNotification, "Control")
        values["Control"] = "visible"
        notify(kAXValueChangedNotification, "Control")
        values["Silent"] = "initial"
        move("Silent")
        values["Silent"] = "unobserved"
        values["Interrupted"] = "start"
        move("Interrupted")
        onRead = { self.move("Cell") }
        values["Interrupted"] = "wrong"
        notify(kAXValueChangedNotification, "Interrupted")
        values["Draft"] = ""
        move("Draft")
        values["Draft"] = "partial"
        notify(kAXValueChangedNotification, "Draft")
        values["Draft"] = nil
        notify(kAXValueChangedNotification, "Draft")
        values["Renamed"] = ""
        move("Renamed")
        values["Renamed"] = "partial"
        notify(kAXValueChangedNotification, "Renamed")
        subroles["Renamed"] = "AXSecureTextField"
        log("secure")
        values["Renamed"] = "hidden"
        notify(kAXValueChangedNotification, "Renamed")
        values["Owner"] = ""
        move("Owner")
        first.callback(first, "Owner", kAXValueChangedNotification as CFString, first.context)
        values["Owner"] = "Casey"
        notify(kAXValueChangedNotification, "Owner")
        log("activation")
        let app = NSRunningApplication(processIdentifier: 2, bundleIdentifier: "org.example.denied")
        frontmostApplication = app
        notify(kAXValueChangedNotification, "Owner")
        focus = nil
        activate(2, "denied")
        focus = "Cell"
        activate(3, "numbers")
        focus = "Owner"
        activate(1, "forms")
        values["Owner"] = "pending"
        notify(kAXValueChangedNotification, "Owner")
        trusted = false
        notify(kAXValueChangedNotification, "Owner")
        activate(2, "denied")
        log("done")
        exit(0)
    }
}
