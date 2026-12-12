# The Carry companion

Start `cargo run --locked -p carry-desktop -- --companion` and choose **Try an example**. These images come from Rune rendering the real practice flow with fictional data. The example uses an in-memory form.

| Start | Review |
| --- | --- |
| ![Local text input](start.png) | ![Practice reply awaiting approval](review.png) |
| **Esc** returns to the editor without writing | **Tab** writes and checks the value |
| ![Dismissed](Escape.png) | ![Readback confirmed](Tab.png) |

## Use an unfamiliar app

Type the exact text to insert. Choose a window and an empty field. Review the destination and value. Press **Tab** or choose **Insert text**. Escape dismisses up to the point of acceptance. A failed readback means you should check the field before trying again. An app can react to an edit immediately.

- **Native windows.** Agent Desktop reads accessibility information on macOS, Linux and Windows. Give Carry access on your test desktop. Linux needs an accessible AT-SPI session. A complete tree, a readable value, a unique editable field and an identifiable window and process are required. The picker omits secure and positional controls. A process, window, title or available native field ID change can invalidate a proposal. Apps without stable element IDs can still replace a field with one sharing its label. An accessibility read and a write are separate operations.
- **Web pages.** Run `cargo run --locked -p carry-desktop -- --browser work` for a dedicated, already open Agent Browser session named `work`. Use a trusted page and CLI. Exercise the [local rehearsal](../../../../e2e/README.md#browser-form-on-loopback) first. Carry evaluates a [fixed page function](../../src/browser.js) in the active tab. It offers visible, uniquely labelled, empty text inputs and text areas on a secure HTTP(S) page. It checks the original document, URL, title, element and label again. It emits an input event only. A site may save or submit in response. Frames, masked fields and rich editors are outside this path.
- **AI drafting.** Add `--ai` to either mode. The model receives your instruction with a fixed prompt and response format. The app, page, screenshot, field label, other values and tool access stay out of the request. The model can return text or decline. Use fictional data for tests. The default local mode, dismissal, approval and readback use zero model calls. The companion does not export telemetry or store examples.

## How the paths meet

```text
typed request + chosen field → local text or one optional model call ┐
workflow cue + current facts → local match or optional description  ├─→ fresh proposal
                                                                    │
                           dismiss ← review ←───────────────────────┘
                                       ↓ approve
                              precheck → apply → read back → receipt
```

[Agent](../../../agent/src/trace.rs) owns decisions, freshness and the single-use approval contract. The [executor](../../../agent/src/execute.rs) verifies effects. The [model crate](../../../model/src/responses.rs) handles requests and response validation. The separate Observation decision replay still has its own policy.

The [macOS watcher](../live-loop.md) still uses native panels, expiry, frontmost checks and configured examples. It supplies no model. A failed reread after a match drops the proposal. The [Rune companion](../../src/companion/mod.rs) accepts a direct request without a workflow, a capture permission or a history file. Neither path learns a new workflow across restarts.

## Reproduce the practice flow

Run from the root with a local toolchain. The scripted input option requires a headless output. In this mode the companion refuses real app, browser and model operations.

```sh
cargo test --locked --offline -p carry-desktop --test companion --test native --test browser
cargo test --locked --offline -p carry-agent --test text --test live_loop --test routine_offer
d=$(mktemp -d)
printf '%s\n' '[{"t":0.1,"type":"tap","key":"example"},{"t":0.21,"type":"key","name":"Tab"}]' > "$d/steps.json"
cargo run --locked --offline -p carry-desktop -- --script "$d/steps.json" --tree "$d/result.json" --snap "$d/result.png" --at 0.6 --settle --scale 2
```

Replace `Tab` with `Escape` to inspect dismissal. The workspace pins Rune and the upstream window, font and GPU patches at the same revision. The development profile optimizes Rune so macOS can link the expanded binary.
