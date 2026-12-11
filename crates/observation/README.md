# Observation capture

- Standalone library and CLI diagnostic; no desktop or agent changes required.
- macOS build prerequisite: Xcode Command Line Tools (`xcrun swiftc`). Other platforms can use normalization and run synthetic tests, but live capture returns `Unsupported`.
- Check permission without reading app content or opening settings: `cargo run --locked -p carry-observation --example capture -- --check-permission`.
- Stream normalized NDJSON: `cargo run --locked -p carry-observation --example capture -- --duration-seconds 10`.
- Request Accessibility permission explicitly: add `--request-permission`. Grant the launching application/helper access in System Settings → Privacy & Security → Accessibility, then restart capture.
- Omit the duration to stream until Ctrl-C; `--max-events N` also limits output. This CLI is not the planned graphical inspector.

## Capture and ownership

- Swift helper observes workspace app activation and AX focused-window/focused-element notifications, takes an initial focused snapshot, and reads ordinary field values. Value updates are observed when the focused control supports AX value-change notifications.
- No screenshots, UI-tree traversal, global keyboard hooks, model calls or actions. Secure text-field values are not requested.
- Native transport parses bounded NDJSON and owns helper cleanup. Dropping the Rust stream stops/reaps the helper; parent exit closes its control pipe and stops an idle helper too.
- `CaptureSession` owns normalization and current `Context`; it clears stale focus on app/window changes, permission loss and unavailable AX data. Late background focus notifications are ignored.
- `MacosCapture` combines the source and session. Consumers pull observations and can inspect `context()`; no UI or unbounded event history is required.

## Contract and limitations

- Schema version 1 includes session/event IDs, delivery sequence, source (`live_macos`), observed/captured Unix milliseconds and a typed change. Sequence defines order even if the wall clock changes.
- Missing bundle IDs, titles, labels and values remain absent; they are not inferred. Unavailable AX data is explicit and app activation continues without Accessibility permission.
- Ordinary editable values **can contain sensitive information**. Output stays local but is not redacted or encrypted; share only fictional data and protect any redirected recordings.
- Native lines over 1 MiB, malformed events and helper failures terminate the stream with an error; they are not silently skipped.
- App-specific AX support varies. Unsupported app focus subscriptions are reported, with another attempt on the next app activation. No polling fallback is implemented.
- The build compiles a development helper under Cargo's output directory; distributing/packaging it and macOS cross-compilation are not covered.
- Serialization is ready for consumers and local recordings, but historical import/replay, inferred signals and inspector UI are separate slices, not implemented here.

## Verification

- [Approved acceptance scenarios](tests/capture_scenarios.rs) use a synthetic source through the real processor; they do not prove native notification delivery or OS permission prompts.
- Unit coverage includes stale events, context clearing, permission gating, JSON parsing/round trips, source failure and cleanup.
- Manual native check: stream events; switch between two apps; focus a window and an ordinary text field. Expect app/window/element observations with the field value when the app exposes it.
- Permission recovery check: deny access → permission-required event with app observation still available; grant access and restart → focus observations. No permission settings are changed by tests.
