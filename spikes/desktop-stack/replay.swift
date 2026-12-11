import Foundation

#if canImport(ApplicationServices)
import ApplicationServices

if CommandLine.arguments.dropFirst().first == "--check-accessibility" {
    let trusted = AXIsProcessTrusted()
    print("macOS Accessibility granted: \(trusted)")
    exit(trusted ? 0 : 1)
}
#endif

struct Target: Equatable {
    let window: String
    let item: String
}

struct Event: Decodable {
    enum Kind: String, Decodable {
        case ready, accept, focusChanged, execute
    }

    let kind: Kind
    let window: String?
    let item: String?

    var target: Target? {
        guard let window, let item else { return nil }
        return Target(window: window, item: item)
    }
}

struct Scenario: Decodable {
    let name: String
    let events: [Event]
    let expected: [String]
}

func replay(_ events: [Event]) -> [String] {
    var offer: Target?
    var approval: Target?

    return events.map { event in
        switch event.kind {
        case .ready:
            offer = event.target
            approval = nil
            return offer == nil ? "silent" : "offer"
        case .accept:
            approval = offer
            offer = nil
            return approval == nil ? "blocked" : "approved"
        case .focusChanged:
            offer = nil
            approval = nil
            return "silent"
        case .execute:
            let allowed = approval != nil && approval == event.target
            offer = nil
            approval = nil
            return allowed ? "execute" : "blocked"
        }
    }
}

let fixture = URL(fileURLWithPath: CommandLine.arguments[1])
let scenarios = try JSONDecoder().decode([Scenario].self, from: Data(contentsOf: fixture))
for scenario in scenarios {
    let actual = replay(scenario.events)
    guard actual == scenario.expected else {
        fatalError("\(scenario.name): expected \(scenario.expected), got \(actual)")
    }
}

let iterations = 5_000
let batches = 25
var executionCount = 0
var samples: [Double] = []
for batch in 0...batches {
    let start = DispatchTime.now().uptimeNanoseconds
    for _ in 0..<iterations {
        for scenario in scenarios {
            for decision in replay(scenario.events) where decision == "execute" {
                executionCount += 1
            }
        }
    }
    let elapsed = DispatchTime.now().uptimeNanoseconds - start
    if batch > 0 {
        samples.append(Double(elapsed) / Double(iterations) / 1_000)
    }
}
samples.sort()
print("Swift: \(scenarios.count) cases passed (\(executionCount) execution decisions including warmup)")
print(String(format: "Time per full fixture replay: p50 %.2f µs, p95 %.2f µs", samples[12], samples[23]))
