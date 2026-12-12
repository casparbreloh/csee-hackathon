import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit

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

func activeDisplays() -> [CGDirectDisplayID] {
    var active = [CGDirectDisplayID](repeating: 0, count: 16)
    var activeCount: UInt32 = 0
    CGGetActiveDisplayList(16, &active, &activeCount)
    return Array(active.prefix(Int(activeCount)))
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write("input: \(message)\n".data(using: .utf8)!)
    exit(1)
}

func display(_ x: Double, _ y: Double) {
    var found = [CGDirectDisplayID](repeating: 0, count: 1)
    var foundCount: UInt32 = 0
    CGGetDisplaysWithPoint(CGPoint(x: x, y: y), 1, &found, &foundCount)
    let id = foundCount > 0 ? found[0] : CGMainDisplayID()
    let index = (activeDisplays().firstIndex(of: id) ?? 0) + 1
    let bounds = CGDisplayBounds(id)
    let mode = CGDisplayCopyDisplayMode(id)
    let scale = mode.map { Double($0.pixelWidth) / Double($0.width) } ?? 1
    print(String(format: "%d %.0f %.0f %.2f", index, bounds.origin.x, bounds.origin.y, scale))
}

@available(macOS 15.0, *)
final class Recorder: NSObject, SCStreamDelegate, SCRecordingOutputDelegate, @unchecked Sendable {
    var stream: SCStream?
    var stopping = false

    func start(index: Int, url: URL, seconds: Double) async {
        let displays = activeDisplays()
        guard index >= 1, index <= displays.count else { fail("no display \(index)") }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            guard let display = content.displays.first(where: { $0.displayID == displays[index - 1] }) else {
                fail("display \(index) is not shareable")
            }
            let mode = CGDisplayCopyDisplayMode(display.displayID)
            let config = SCStreamConfiguration()
            config.width = mode?.pixelWidth ?? display.width
            config.height = mode?.pixelHeight ?? display.height
            config.minimumFrameInterval = CMTime(value: 1, timescale: 30)
            config.showsCursor = true
            let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: config, delegate: self)
            let output = SCRecordingOutputConfiguration()
            output.outputURL = url
            output.outputFileType = .mov
            try stream.addRecordingOutput(SCRecordingOutput(configuration: output, delegate: self))
            try await stream.startCapture()
            self.stream = stream
        } catch {
            fail("recording failed to start: \(error.localizedDescription)")
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { self.stop() }
    }

    func stop() {
        if stopping { return }
        stopping = true
        guard let stream else { exit(1) }
        Task {
            try? await stream.stopCapture()
            DispatchQueue.main.asyncAfter(deadline: .now() + 10) { exit(1) }
        }
    }

    func recordingOutputDidFinishRecording(_ recordingOutput: SCRecordingOutput) { exit(0) }

    func recordingOutput(_ recordingOutput: SCRecordingOutput, didFailWithError error: Error) {
        fail("recording failed: \(error.localizedDescription)")
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        fail("stream stopped: \(error.localizedDescription)")
    }
}

func record() -> Never {
    guard args.count > 4, let index = Int(args[2]), let seconds = Double(args[4]) else { usage() }
    guard #available(macOS 15.0, *) else { fail("recording needs macOS 15") }
    let recorder = Recorder()
    var sources: [DispatchSourceSignal] = []
    for number in [SIGINT, SIGTERM] {
        signal(number, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
        source.setEventHandler { recorder.stop() }
        source.resume()
        sources.append(source)
    }
    let url = URL(fileURLWithPath: args[3])
    try? FileManager.default.removeItem(at: url)
    Task { await recorder.start(index: index, url: url, seconds: seconds) }
    let app = NSApplication.shared
    app.setActivationPolicy(.prohibited)
    withExtendedLifetime(sources) { app.run() }
    exit(0)
}

func usage() -> Never {
    FileHandle.standardError.write("usage: input click X Y | tab | esc | display X Y | record DISPLAY OUT.mov SECONDS\n".data(using: .utf8)!)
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
case "record": record()
case "display":
    let (x, y) = point()
    display(x, y)
    exit(0)
default: usage()
}
usleep(100_000)
