# Operator mode

Adapters are fast and verified, but they only cover the apps we support. Operator mode is the fallback for unfamiliar work. The model looks at the front window, plans a few actions on numbered elements, and Carry checks each one before it goes on. Where a typed adapter can make a planned change, Carry makes it through the adapter instead of typing. Success is still claimed only after the shared executor reads back the expected typed changes through the same adapters Tab uses.

```sh
carry-desktop --operator crates/desktop/scenarios/operator-p104-queue.json
carry-desktop --operator crates/desktop/scenarios/operator-form-r502.json
carry-desktop --operator crates/desktop/scenarios/operator-p104-queue.json --real-mouse
```

By default the operator never touches the user's mouse or keyboard. Your cursor stays where it is, and Carry draws its own pointer instead. `--real-mouse` allows real HID input, but only as a last resort (see [Hands off](#hands-off)).

## Input

A scenario names a goal and the typed `Change`s that prove it, using the same `Change` contract as offers:

```json
{"goal": "In the open Numbers sheet \"Purchase requests\", set the Queue of request P-104 to Vendor review.",
 "changes": [{"app": "Numbers", "summary": "Set P-104's queue to Vendor review",
   "target": {"kind": "cells", "table": "Purchase requests", "row": "P-104",
     "values": [{"column": "Queue", "value": "Vendor review", "before": ""}]}}]}
```

Two optional keys:

- **`window`** binds a text change in any other app to one window title. The read-back and any adapter write then require that window to be in front, so filling the wrong window of the same form is never verified. `operator-form-r502.json` uses it for the fictional *Carry Requests* app (`e2e/requests.swift`), which opens three identical forms.
- **`demonstration`**: `{"steps": ["…"], "keyframes": ["frame-1.jpg"]}`, with paths relative to the scenario. It becomes `carry_agent::operator::Demonstration { steps: Vec<String>, keyframes: Vec<Vec<u8>> }`. `feat/demonstrations` produces this shape: steps are short plan lines in order, and a step that has a frame ends with ` [keyframe N]`. Keyframes are window-cropped JPEGs, at most 1280 px wide.
- **`demonstration.edits`**: `[{"app", "window", "role", "label"}]`, the recorded edits in order (from a #106 case, each `Step`'s app, window and field label and role, or the cell's column). When present, Carry first **replays** them without the model (`carry_agent::operator::Replay`): an edit maps to the task's expected change with the same app and field label (or column), takes its value from the task, never from the demonstration, and becomes `write n` when that change is writable, or `set` on the one mark with the same label and role. With `window`, the replay first raises that window's `AXWindow` mark; without it, an edit recorded in another window isn't replayed. Anything that doesn't match, and every batch after a mismatch, goes to the model. `CARRY_OPERATOR_REPLAY=0` turns it off.
- **`demonstration_case`**: the id of a case recorded with `--record-demonstrations` (#106). Carry opens the store (`CARRY_DEMONSTRATIONS_DIR`) and passes `Store::demonstration(case).operator_input()` as the demonstration.

Each change's `app` selects the surface that sets up the fictional data, reads it back and, if it can, writes it:

| App | Setup | Read-back (`holds`) | Adapter write |
| --- | --- | --- | --- |
| Numbers | Numbers' `create` script operation, as in `--both` | The `read` script operation: D6 of the sheet this run created | yes |
| Finder | `Finder::alongside()` | The file is in the destination folder on disk with its content intact | yes |
| TextEdit | A new empty `Reminder draft.txt` opened in TextEdit | Accessibility value of the document's text area | no |
| Any app, text fields, with `window` | none (the app is already open) | The text adapter (`Text<Accessibility>`) on that window | yes |

`CARRY_OPERATOR_WRITES=0` turns every adapter write off, so the model has to operate the GUI.

## Loop

`carry_agent::operator` is platform-independent and tested offline (`crates/agent/tests/operator.rs`). The desktop provides one desk that both observes (`Screen`) and acts (`Hands`), plus the model (`Pilot`).

1. **Observe.** See [Marks](#marks). The model sees only the front window, with numbered boxes on its interactive elements, and the same elements as text.
2. **Plan, streamed.** One model call returns a **batch** of up to 4 actions (more are cut), each with an optional expected post-condition, and one reason. The request starts right after the first observation and runs on `carry_model`'s background runtime, so it keeps streaming while the main thread acts.
3. **Precheck, overlapped.** While that first request is in flight, every expected change is read. If all already hold, the request is dropped, the run stops with `AlreadyDone`, and nothing is operated or claimed.
4. **Act and check, in order, as steps arrive.** A step runs as soon as its JSON object is complete in the stream (`operator/partial.rs`), while later steps and `reason` are still being generated. When the `steps` array closes, the batch is over without waiting for `reason`. Before each action: Esc, step limit (20 actions) and budget (120 s). After each performed action:
   - The action's `expect` is checked against a fresh read: the element's Accessibility value (`{"id": 7, "value": "Sam"}`) or the front window's title (`{"window": "Request R-502"}`). This is one or two Accessibility calls.
   - Every expected change is read through its adapter's `holds` after the batch's last action, after an action with no `expect`, after an adapter write, and after a mismatch. If all hold, the run ends at once without asking the model for `done`. A met `expect` in the middle of a batch skips this read: adapter read-backs take 0.3–2 s (the text adapter walks the window), and the batch's own checks already say it's on track.
   - A refusal (unknown id, secure field, click outside the window, no hands-off way, adapter precheck or read-back failed) counts as a mismatch, and so does an empty plan.
   - **Fresh reads are reused.** A change read as holding after the last action, or written and read back by the executor, is *fresh*. The final verification reads only changes that aren't fresh, so a run that ends on a read-back reads once, not twice. Any hands action makes every earlier read stale; a failed or partial adapter write makes its own change stale.
   - An action without `expect` (or an adapter write, or a mismatch) is read back before the loop waits for the next streamed step, so a run that is already done never waits for the rest of the reply.
5. **Mismatch rules.** The first mismatch stops the batch. Carry re-observes and replans **once**, with the mismatch text in the prompt and the reasoning effort raised from `low` to `medium`. If the replanned batch also mismatches, the run stops with `Mismatch` and claims nothing. A batch that runs clean resets this, so two independent hiccups far apart don't end a long run. A run gets at most four replans in total. Set `CARRY_OPERATOR_REPLANS` to a lower value to reduce this limit. Asking for one more stops it with `Replans` ("Stopped after 4 replans. Nothing claimed.").
6. **Repeat** until all changes hold, the model says `done`, Esc, the step limit or the budget.

## Marks

`Actuators::survey` (platform-independent, `src/actuate.rs` and `src/marks.rs`, tested in `tests/marks.rs`) asks the desk for the front window and turns it into marks.

- **Walk.** `MacDesk::window` walks the focused window of the frontmost app through Accessibility: at most 1500 nodes, depth 30, 1.5 s. Subtrees whose frame lies outside the window are skipped. `AXSecureTextField` nodes are skipped before any value is read, so a secure value never enters Carry. A row is one mark: its label is its first text, and its cells are not walked. The app's other windows are added as `AXWindow` marks so the model can raise them.
- **Pick.** Enabled elements with an interactive role (buttons, checkboxes, radios, pop-ups, menu items, links, text fields and areas, combo and search fields, sliders, tabs, rows, cells, other windows) or an `AXPress` action, and a frame inside the window. Scroll areas, splitters and groups without `AXPress` are left out. Ids run 1, 2, 3 … in tree order, up to 120.
- **Label and value.** The label is the first non-blank of title, description, placeholder and the linked title element. The value is shown for text and value roles only, clipped to 80 characters. `Mark::new` drops the value of any secure role, as a second guard.
- **Crop.** The capture is cropped to the window (clamped to the main display) with ScreenCaptureKit's `sourceRect` and scaled down to at most 1280 × 960 px, never up.
- **Boxes.** Each mark gets a 2 px magenta box and a numbered tag, drawn by `marks::Canvas` into the model's copy of the frame only. Nothing is drawn on screen. The capture already excludes Carry's own windows.
- The model gets the elements as one line each: `[7] AXTextField "Owner" = ""`, `[3] AXButton "Save"`, `[9] AXWindow "Request R-501"`.

## Actions

The model answers with strict structured output: `{"steps": [{"act": …, "expect": … | null}], "reason": "…"}`.

| `act` | Meaning |
| --- | --- |
| `{"press": 7}` | Press a button, checkbox, pop-up, link or tab. On an `AXWindow` mark it raises that window. |
| `{"set": 7, "text": "Sam"}` | Replace the whole value of a text field or area |
| `{"focus": 7}` | Focus the element |
| `{"select_row": 3}` | Select a row or cell |
| `{"type": "…"}` | Type into the focused element |
| `{"key": "return"}` | `return`, `tab`, `delete`, `space` or an arrow. Escape is absent because Esc is the user's stop key. |
| `{"write": 0}` | Apply expected change 0 through its adapter (only when the prompt lists it with `write: true`) |
| `{"file": {"from": "Inbox/Scan-01.pdf", "to": "Invoices/INV-4101.pdf"}}` | Rename or move one file inside the folder of copies (VM jobs only) |
| `{"click": {"x": 600, "y": 240}}` | Pixel fallback, in window pixels |
| `{"done": true}` | Finished |

**Adapter writes.** `write` runs the change through the shared `execute()`: precheck, apply, read-back. A `set` whose element label matches a field of a writable text change, with the same value, is also routed there as a one-field `Change`, so it's verified the same way. A `set` with a different value goes to the GUI. The turn's actuator is then `adapter`.

**File action.** In a VM job the hands get a `filing::Root` on the folder of copies. `file` takes two paths relative to it and runs `Root::relocate`: the precheck opens every folder without following symlinks, requires a regular source file and a free destination name in an existing folder, and fingerprints the file. The apply is one `renameat` with `NOREPLACE`. The read-back requires the same inode at the destination, nothing left at the source, and the same fingerprint. Anything else is a refusal the model sees, and nothing is created or overwritten. The turn's actuator is `adapter`. Without a folder of copies `file` is refused. `tests/relocate.rs` covers it offline. Finder renames and moves need drag or modifier chords, which the hands don't have, so the model files through this action instead of Finder keys.

**Pixel fallback.** A click inside a marked element acts on that element, like `press` (or `focus` for a text field). Only a click on unmarked pixels (a spreadsheet canvas, an app without Accessibility) takes the hit-test ladder below.

## Hands off

Each action climbs one ladder and stops at the first rung that works. The choice lives in `carry_desktop::actuate` and is covered offline by `tests/actuators.rs` and `tests/marks.rs`, which use a fake desk and a fake pointer.

| Action on a mark | 1. Accessibility (`ax`) | 2. The app's process (`pid`) | 3. Real input (`hid`) |
| --- | --- | --- | --- |
| press | `AXPress` if offered; a text field gets `AXFocused`; a window gets `AXRaise` and `AXMain` | Click at the element's centre | Only with `--real-mouse` |
| set | `AXValue`, counted only if the value reads back equal | `AXFocused`, then Unicode key events | Only with `--real-mouse` |
| focus | `AXFocused` | Click at the centre | Only with `--real-mouse` |
| select_row | `AXSelected`, counted only if it reads back true; then `AXPress` | Click at the centre | Only with `--real-mouse` |

Pixel clicks, `type` and `key` keep the v1 ladder:

| Action | 1. Accessibility (`ax`) | 2. The app's process (`pid`) | 3. Real input (`hid`) |
| --- | --- | --- | --- |
| click x, y | The element at the point (`AXUIElementCopyElementAtPosition` on the system-wide element) gets `AXPress` if its role is pressable (button, checkbox, radio, pop-up, menu item, link, Dock item, …) and it offers `AXPress`. If its role is a text field, text area or combo box, it gets `AXFocused` instead. This happens only when the element's frame contains the point. Containers (scroll areas, tables, groups) are never pressed, and Carry never walks up to a parent. | Mouse moved, down and up, posted with `CGEventPostToPid` to the process that owns the element. Each event carries the SkyLight window stamp: window number, window-local location and target pid. | Only with `--real-mouse` |
| type text | `AXSelectedText` is set on the focused element if it's a text role and the attribute is settable. This counts only if `AXValue` changed and now contains the text. Otherwise the next rung runs. | Unicode key events, in chunks of 16 UTF-16 units, go to the frontmost app's process. | Only with `--real-mouse` |
| key | — | Key down and up go to the frontmost app's process. | Only with `--real-mouse` |

- **No silent fallback.** Without `--real-mouse`, if no rung can act, the step is *refused*: nothing happens, the model sees the reason in its history, and stdout prints it. A rung that errors or doesn't take is listed in the reason. When the hit test lands on one of Carry's own windows, it looks through to the topmost window of another app under the point and hit-tests that app instead, so Carry never clicks itself and the cursor can sit exactly on the target.
- **Every turn records its actuator.** Each `step` line on stdout shows it as `· ax`, `· pid` or `· hid` next to the step. The `OPERATOR` summary has `means` per step (for example `pid 6288 click` or `ax insert`), `mix` (counts per actuator), `tried` (the rungs that failed) and `cursor_moved`. `cursor_moved` reads the system cursor with `CGEventCreate(NULL)` before and after each step.
- **Platform facts, measured in the VM (macOS 26.6):**
  - Numbers ignores a plain `CGEventPostToPid` click: the selection stayed on D5.
  - The same click with the SkyLight window stamp (`SLEventSetIntegerValueField` and `CGEventSetWindowLocation`, as agent-desktop's window click uses) selects C6 or D6 while Numbers is frontmost and the real cursor is elsewhere.
  - Per-pid Unicode typing and Return commit the cell.
  - In Numbers, the element at a cell is `AXScrollArea`, so Numbers clicks always take the pid rung.
  - In TextEdit, the document is an `AXTextArea`. Clicks become `AXFocused` and typing becomes `AXSelectedText`.
  - `AXPress` on a system dialog button (the Contacts prompt) works without moving the cursor.
- An `AXPress` that returns `kAXErrorCannotComplete` counts as performed. Apps that open a modal from the press return it after the press has already happened, and retrying through pid would press twice.


## Safety gate

Every action passes `Hands::admit(act, frame, change)` in `Operator::act`, before any refusal check, the adapter write or the hands. This covers element-id actions, `write`, `open` and the click fallback. The default allows everything. `carry_desktop::actuate::Actuators` implements it when it is built with `.guarded(Guard { allowed, asker, halted })`.

| Action | What `carry_agent::gate::check` gets | App |
| --- | --- | --- |
| `press`, `click` | `Press { role, label }` of the mark, or of the element under the pixel (an empty role and label when nothing is there) | the frame's app |
| `set`, `type` | `Type { role, label, secure }` of the mark or of the focused element | the frame's app |
| `key` | `Keys { combo }`, for example `return` | the frame's app |
| `open` | `Keys { "" }`, so only the allowlist applies | the app being opened |
| `file` | `Keys { "" }` | Finder |
| `write` | `Keys { "" }` | the expected change's app |
| `focus`, `select_row`, `scroll` | allowlist only | the frame's app |

- **Allow** acts.
- **Refuse** returns `Handled::Refused(reason)`, which counts as a mismatch, so the model replans.
- **Ask** calls `asker.ask(question)`. Continue acts. Stop acts on nothing, sets `halted`, refuses every later action, and the run's abort check ends the run as "Stopped. Nothing claimed."

`allowed: None` is a VM run, and `Some(apps)` is a foreground run. In VM jobs the asker is the [job folder channel](background.md#operator-goals). See the [gate table](../../agent/README.md#safety-gate).

## Agent cursor

Operator mode uses the same cursor as an offer, without the key, moving. `ui/pointer.rs` drives one #89 `Marker` (`ui/marker.rs`): the rounded kite in the user's `marker::Colour` (`CursorColour`, Slate by default), drawn by the marker's own code, with no ⇥ tab pill (`Mark::Bare`). The panel floats at status-bar level, joins all spaces, ignores the mouse and never activates Carry.

- **Glide.** Before a click, the kite's tip glides to the target with ease-in-out over 0.25 s. Only the panel moves; nothing is redrawn per frame.
- **Click.** A ring in the same colour ripples out from the tip for 0.24 s.
- **Typing.** The pill comes back as words in the cursor's colour: `typing “Vendor review”` (`Mark::Typing`, the same face as `● listening`). When the cursor has no position yet, it glides to the focused element first. The next glide drops the pill again.
- **Finish.** Like an offer, the kite settles with ✓ when the shared receipt is verified, or × in the stale colour otherwise, then fades.

**Keeping it out of the model's screenshots.** We first tried `NSWindow.sharingType = .none`. In the VM it hid the panel from `screencapture`, but also from a ScreenCaptureKit recording, so demos and screen shares wouldn't show the pointer either. The capture now runs in process with `SCContentFilter(display:excludingWindows:)` and lists Carry's own windows. The model never sees the cursor, while recordings and screen shares still show it.


## Progress and receipt

Progress goes to stdout as one line per action: `step n (call c): Set [1] to “Sam” · ax, expect [1] = “Sam” (reason) think … ms, act … ms`, with ` MISMATCH …` when a check fails. The island is unchanged (`feat/chat` is reworking it). The shared receipt (`carry_agent::receipt`) is printed after the run, and the cursor shows it as ✓ or ×.

The last stdout line is `OPERATOR {json}`: stop, verified, steps, model `calls`, total time, per-step think, act and observe times, `phases` (precheck and final-verify time; per observation the walk, capture and JPEG time and size; per model call the prompt encoding, first text and first parsed step since the request, total, whether the reply finished, and tokens; per action the act, check and read-back time), `warmed`, `via` per action (`mark`, `adapter`, `pixel`, `keys`, `refused`, `done`), `means`, `mix` and `cursor_moved`.

## Model

The only model call is `ModelPilot::plan` in Agent, through `carry_model::respond_seeing`. The prompt holds the goal, the expected changes with their index and whether they're writable, the front window's app, title and pixel size, the element list, the previous actions with their expectations, refusals and mismatches, the current mismatch on a replan, and the optional demonstration's steps. The images are the demonstration keyframes (`detail: low`), labelled, then the marked window (`detail: high`). No secure value, no other window's contents and no full-screen image is sent.

Streaming: `carry_model::stream_seeing` sends the request on a one-worker background Tokio runtime and relays text deltas over a channel, so the reply keeps arriving while the main thread runs Accessibility and AppleScript calls. Dropping the plan cancels the request. A step from a reply that never finished can run, because each step is parsed on its own against the strict schema and still passes every refusal and check; a reply that fails before its first step fails the run as before. The connection is warmed during the settle (`carry_model::warm`, a `GET /models` on the same runtime and pool).

Settings (environment): `CARRY_OPERATOR_WARM` (`1`; `0` skips the warm-up), `CARRY_OPERATOR_APPS` (comma-separated allowlist: the run fails before capturing when another app is in front), `CARRY_OPERATOR_MODEL` (falls back to `CARRY_MODEL`, then `gpt-6-luna`), `CARRY_OPERATOR_EFFORT` (`low`; empty omits it), `CARRY_OPERATOR_REPLAN_EFFORT` (`medium`), `CARRY_OPERATOR_WRITES` (`1`), `CARRY_OPERATOR_STEPS` (20 actions), `CARRY_OPERATOR_SECONDS` (120), `CARRY_OPERATOR_SETTLE` (2 s for setup before the first screenshot), and `CARRY_OPERATOR_SHOTS=<dir>` to save every marked model image as `step-NN.jpg`.

#44 probed models on full 1280×720 screenshots with strict JSON-schema output, for two click targets:


Probed on 1280×720 VM screenshots with strict JSON-schema output through the Responses API, for two click targets (a Dock icon and a template thumbnail):

| Model | Reasoning | Hits | Latency |
| --- | --- | --- | --- |
| **gpt-6-luna** | low | 2/2 | 1.6–2.7 s |
| gpt-6-luna | none | 2/2 | 1.9–3.2 s |
| gpt-6-sol | low | 2/2 | 1.7–2.9 s |
| gpt-5.5 | low | 2/2 | 2.3–2.7 s |
| gpt-5.4 | low | 2/2 | 2.9–4.5 s |
| gpt-5.4 | none | 0/2 | 1.6–2.1 s |
| gpt-5.4-mini | low | 2/2 | 1.8–2.3 s |

In the live loop, gpt-6-luna with effort `none` broke the structured output (see below), so stay at `low`.

## Live results

### v2: marks, batches, adapter writes

All runs were in the `carry-play-2` VM (macOS 26.6, 2560×1440 points), with fictional data, `gpt-6-luna` at low effort and no `--real-mouse`. Time runs from the first observation to the verified receipt; setup and the 2 s settle aren't included. Media and logs are in `target/e2e/operator-v2/` on the host.

| Task | Verified | Actions | Model calls | Median total | Range | via | #44 baseline |
| --- | --- | --- | --- | --- | --- | --- | --- |
| P-104 Queue in Numbers | **5/5** | 1 | 1 | **3.2 s** | 2.3–5.4 s | 5 adapter | 6/6, 3–4 calls, 9.3 s |
| Reminder in TextEdit | **5/5** | 1 (1–2) | 1 | **4.7 s** | 3.2–15.0 s | 5 mark (`ax set value`) | 5/5, 1–2 calls, 6.2 s |
| R-502 Owner and Queue in *Carry Requests* (new) | **5/5** | 2 | 1 (1–2) | **6.0 s** | 4.2–7.5 s | 5 mark (raise window), 5 adapter | — |
| P-104, writes off | 2/3 | 3 | 1 | 4.4 s | 4.3–56.7 s | pixel click, keys | — |
| R-502, writes off | **3/3** | 3 | 2 | 8.2 s | 7.1–9.6 s | 9 mark (raise, 2 × `ax set value`) | — |

- Medians per call: observe 0.06–0.45 s (window walk plus cropped capture), model 1.6–2.2 s. The 15.0 s TextEdit run was a single 13.5 s model call.
- The real cursor never moved (`cursor_moved` false on every action), and no action used `hid`.
- **Writes off, P-104 2/3:** in the failed run the runner left *Carry Requests* in front of Numbers. The model only had the form's marks, so it raised form windows, planned nothing twice, and stopped with `Mismatch`, claiming nothing. That run led to `{"open": "App"}`. With the same setup, writes off, the build with `open` verified 2/2 in 5.9 s and 7.6 s: `open Numbers`, then click, type and Return.
- **Esc** during the first model call of the form task: 0 actions, "Stopped. Nothing claimed.", and both R-502 fields stayed empty.
- In P-104 with writes on, the first build's prompt let the model click D6 before `write` (2 calls), or type through the GUI. Saying that a writable change needs no selection made it 5/5 single `write` batches.

### Merged build, #89 cursor

These runs used the build after merging `main` through #96 (island) and #95, in the `carry-play` VM (macOS 26.6), with fictional data, `gpt-6-luna` at low effort and no `--real-mouse`. The real cursor was warped to (333, 777) before each run, and it was read after the run and before and after every step.

| Task | Verified | Actuators | Real cursor moved | Median total | Range |
| --- | --- | --- | --- | --- | --- |
| P-104 Queue in Numbers | **6/6** | 19 pid, 3 ax (dialog OK), 0 hid | never (22 steps, 6 runs) | **9.3 s** | 7.9–19.0 s |
| Reminder in TextEdit | **5/5** | 9 ax (focus, insert), 0 pid, 0 hid | never (9 steps, 5 runs) | **6.2 s** | 4.8–7.4 s |

- Per step (medians over the 31 steps): observe 0.25 s, model 1.8 s, act 0.66 s.
- In two P-104 runs, Numbers showed a "can't be opened" alert for a file left behind by another session in the shared VM. The model pressed OK through Accessibility (`ax press`), then finished the task. That added 1 and 3 steps.
- **Esc:** pressed during the first model call → 0 actions, "Stopped. Nothing claimed.", D6 empty. Pressed after step 1 (the click) → the type step never ran and D6 stayed empty.
- **The model never sees the cursor.** With the cursor set to Coral, the sheet region of the model's 4 screenshots has 0 Coral pixels. Recording frames from the same run, scaled to the same size, have 29–37.

### Hands off, first cursor (violet pointer, ax → pid)

All runs were in the `carry-play` VM (macOS 26.6), with fictional data, `gpt-6-luna` at low effort and no `--real-mouse`. Before each run the real cursor was warped to (333, 777). It was read again after the run, and also before and after every step inside Carry.

| Task | Verified | Steps | Actuators | Real cursor moved | Median total | Range |
| --- | --- | --- | --- | --- | --- | --- |
| P-104 Queue in Numbers | **5/5** | 3 (click, type, Return) | 15 pid, 0 ax, 0 hid | never (15 steps, 5 runs) | **9.2 s** | 8.8–10.7 s |
| Reminder in TextEdit | **5/5** | 1–2 (click, type) | 9 ax (focus, insert), 0 pid, 0 hid | never (9 steps, 5 runs) | **6.0 s** | 3.1–6.5 s |

Per step (medians over both tasks): observe **0.27 s** (was 0.7 s with `screencapture` plus `sips`), model 1.9 s, act 0.63 s (was 0.43 s), about **3.1 s a step**. Act is slower because of the cursor animation: pid click 0.72 s (0.25 s glide, 0.24 s ripple), pid typing 0.63 s, pid Return 0.37 s, ax focus 0.73 s, ax insert 0.47 s. Five more P-104 runs (two recorded, plus the Esc runs that weren't stopped in time) were also verified, with the cursor unmoved.

- **Esc:** pressed after setup, during the first model call → 0 actions, "Stopped. Nothing claimed.", D6 empty. Pressed after step 1 (the click) → the type step never ran, and D6 stayed empty.
- **The model never sees the overlay.** In the 29 model screenshots from these runs, at most 6 px match the cursor's violet, and that's background content present in every frame. Recording frames from the same run have 266 px (click ripple) and 771 px (typing pill).

### Before hands off (HID)

All runs were in the `carry-play` VM (macOS 26, 2560×1440 points), with fictional data and `gpt-6-luna` at low reasoning effort. Times run from the first screenshot to the verified receipt. Setup (Numbers' `create` script plus the 2 s settle) isn't included.

| Task | Build | Verified | Steps | Median total | Range |
| --- | --- | --- | --- | --- | --- |
| P-104 Queue in Numbers (D6) | final: finishes on read-back | **5/5** | 3 (click D6, type, Return) | **8.8 s** | 8.6–26.9 s |
| P-104 Queue in Numbers (D6) | model says `done` | 8/8 | 4 | 10.7 s | 10.5–11.9 s |
| Reminder in TextEdit | final | **5/5** | 2 (click, type) | **6.3 s** | 6.1–6.9 s |

Per step (medians): screenshot and Accessibility text 0.7 s, model 1.6 s, action and settle 0.43 s, so about 2.9 s a step. The 26.9 s outlier was one 19.6 s model call.

Screenshots of one successful run, exactly as the model saw them: [step 0](operator-p104/step-00.jpg) (the sheet, D6 empty), [step 1](operator-p104/step-01.jpg) (D6 selected), [step 2](operator-p104/step-02.jpg) ("Vendor review" typed, before Return). Return then committed the cell, and the read-back verified it.

**Failure modes seen, and what each now does:**

- **`done` before committing.** With the first prompt, the model typed into D6 and said `done` while the cell was still in edit mode. The read-back caught it ("Check Numbers · not confirmed"). The instructions now say to commit typed text before `done`. Finishing on read-back makes this path rare.
- **The read-back watched the wrong window.** A restored TextEdit window had the same title, so the adapter read it instead of the one being typed into. The model then wandered for 8 steps and said `done`, and the run honestly reported "Check TextEdit" (2 of 5 runs before the fix). Each run now opens a uniquely named draft (`Reminder draft <session>`).
- **Stale autosaved documents.** After `killall Numbers`, Numbers reopened an autosaved "Unsaved Numbers Document" with D6 already filled, in front of the new sheet. The Numbers read-back is bound to the new document's ID, so it couldn't be fooled. Clear `~/Library/Containers/com.apple.Numbers/Data/Library/Autosave Information/*.numbers` between runs.
- **Transient OpenAI HTTP error.** The run stopped with "Failed … Nothing claimed" after a 30 s request timeout. There's no retry yet.
- **`reasoning.effort = none`.** gpt-6-luna returned text that wasn't one JSON object (0/3, each failing on the first step). Stay at `low`.
- **Esc live.** Pressed during the first model call: 0 actions ran. Pressed after step 1: the type step never ran. D6 stayed empty both times and the run reported "Stopped. Nothing claimed." An Esc pressed during setup, before the watcher starts, is ignored.

## Limits and next steps

- Only the main display is captured and clickable.
- Hands off isn't covered for every app. A background or non-frontmost window may ignore per-pid clicks, and apps that need the mouse to hover or drag will get a refusal unless `--real-mouse` is set. The refusal and `--real-mouse` paths were checked offline only, not live.
- Typing via pid goes to the frontmost app, which is usually the app the model just clicked. A pid click may not activate a background app (not measured), so a model that clicks into a non-frontmost window and then types could type into the frontmost one. The read-back catches this.
- The cursor animation adds about 0.2 s a step. It could overlap the settle.
- No modifier keys or drag yet. Scroll posts a per-pid wheel event at the element's centre and wasn't exercised live. Add new `Act` variants with tests first.
- Marks cover the front window only. Other apps are reachable through `open`, other windows of the front app through their `AXWindow` marks.
- Long runs could move to #97's background jobs: `Operator` only needs a `Screen + Hands` desk and a `Pilot`, so a warm-VM desk can drive the same loop.
- Esc is polled every 10 ms through `CGEventSourceKeyState`. An in-flight model call isn't cancelled; the action it returns is dropped.
- No Langfuse trace yet. `Trace` has no constructor without a decision, and adding one belongs to W0.
