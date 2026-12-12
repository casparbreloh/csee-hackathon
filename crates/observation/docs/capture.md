# Capture internals

## Pipeline

- In general capture, Swift observes app activation and Accessibility focus changes, reads an initial snapshot, and listens for value changes where supported. No screenshots, UI-tree traversal or keyboard hooks.
- Native transport parses NDJSON with a 1 MiB event limit. Malformed events and helper failures terminate the stream explicitly.
- `CaptureSession` normalizes events and owns current `Context`, clearing stale focus after app/window changes, permission loss or unavailable data. Background focus events are ignored.
- `MacosCapture` exposes a pull-based stream and `context()`, without an unbounded history buffer. Drop stops/reaps the helper; parent exit also stops it.

## Event contract

- Schema version 1 includes session/event IDs, delivery sequence, source (`live_macos`), observed/captured Unix milliseconds and a typed change.
- Sequence defines delivery order; wall clocks may move backwards. Missing titles, labels, bundle IDs and values are not inferred.
- Ordinary editable values are retained; secure text-field values are never requested. Protect redirected recordings: output is local, unredacted and unencrypted.

## Development and limitations

- Omit `--duration-seconds` to stream until Ctrl-C; `--max-events N` limits output. Permission checks do not prompt unless `--request-permission` is supplied.
- Accessibility support varies by app. Default capture reports unsupported subscriptions and retries on app activation; it has no polling fallback.
- The build compiles a Swift helper into Cargo's output directory. Distribution and macOS cross-compilation are not covered. Non-macOS platforms support processing tests, not live capture.
- With `--changes`, the helper also reports text-field focus, value and leave events, Numbers table reads and FSEvents file renames for [change capture](change-capture.md). It skips denied apps and never reads secure fields. In this mode it emits no general `window_focused` or `element_focused` events.
- The [event inspector](inspector.md) uses default capture unless scoped capture is requested. The [Numbers → Finder trigger](purchase-trigger.md) and [Mail → Numbers correlation](mail-numbers.md) can read recorded NDJSON or use opt-in capture with [shared request profiles](request-profiles.md).

## Live verification

- Switch between two apps and focus an ordinary text field containing fictional text; expect app/window/element events and its value where exposed.
- Deny Accessibility access: expect permission-required status and continued app observation. Grant access and restart: expect focus events.
- [Acceptance scenarios](../tests/capture_scenarios.rs) exercise processing, not OS delivery or permission prompts. [Session scenarios](../tests/session_scenarios.rs) cover context clearing and stale events. Unit tests in the native transport still cover parsing and source failure/cleanup until it has a public test seam.
