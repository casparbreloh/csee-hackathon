# Observation capture

- Captures macOS app/window/focus changes and ordinary field values as normalized events and current context. Independent of desktop and agent.
- Requires macOS, Xcode Command Line Tools and Accessibility permission for focus capture; app observation works without that permission.
- Stream events: `cargo run --locked -p carry-observation --example capture -- --duration-seconds 10`.
- Check permission: add `--check-permission`; request it with `--request-permission`, then grant access in System Settings → Privacy & Security → Accessibility and restart.
- Field values may contain sensitive text; output is not redacted or encrypted. Secure text-field values are not read. Use fictional data.
- [Live event inspector](docs/inspector.md): standalone local browser UI for recent capture events.
- [Configurable event workflows](docs/event-workflows.md): offline named-signal replay and candidate handoff.
- [Live source](docs/live-source.md): one library path from capture or replay through profiles and any number of workflows to triggers and progress.
- [Change capture](docs/change-capture.md): opt-in committed field, Numbers cell and file-move changes as typed events through the live source, with replay fixtures.
- [Demonstrations](docs/demonstrations.md): opt-in local cases of the user's own steps per item, with window keyframes, a step plan, retrieval by shape and an event log.
- [Numbers → Finder purchase trigger](docs/purchase-trigger.md): observation-only decision rule for live capture or NDJSON replay.
- [Historical Marble purchase replay](docs/marble-purchase.md): offline import with time-bounded replay and separate evaluation labels.
- [Mail → Numbers request correlation](docs/mail-numbers.md): subject-only Mail capture and a matching selected request, without Finder.
- [Request profiles](docs/request-profiles.md): shared selectors for the opt-in Mail, Numbers and Finder reads.
- [Generic app profiles](docs/app-profiles.md): extract named signals from scoped Accessibility snapshots offline.
- [Observation decision step](docs/decision-step.md): opt-in provider boundary with validated branch selection and offline replay.
- [Internals and live verification](docs/capture.md); [acceptance scenarios](tests/capture_scenarios.rs).
