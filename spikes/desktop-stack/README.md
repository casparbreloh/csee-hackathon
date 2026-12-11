# Desktop stack spike

Replay the same fictional desktop events in Swift, TypeScript, and Rust. All three assert the expected decisions, including blocking stale and repeated approvals. They run without a desktop session.

```sh
cd spikes/desktop-stack
swift_bin="$(mktemp -d)/replay"
swiftc -O replay.swift -o "$swift_bin"
"$swift_bin" cases.json
node replay.ts cases.json
cargo run --release --locked --target-dir "$(mktemp -d)" -- cases.json
```

Use Swift, Node 24 or later, and Rust with Cargo. The Accessibility probe is macOS-only. Times are per full five-case replay, excluding process startup, decoding, Accessibility, UI rendering, and model calls.

On a dedicated Mac desktop or VM, use `"$swift_bin" --check-accessibility` and `agent-desktop status` to check the session and grants. Then use synthetic documents in the two demo apps to check focus, action delivery, and readback. Separate Git worktrees share the host desktop. An [Agent Desktop macOS guest](https://agent-browser.dev/desktop/sandboxes/macos) or [Tart VM](https://tart.run/) provides its own session.
