# Operator mode (spike)

Adapters are fast and verified, but they only cover the apps we support. Operator mode is the fallback for unfamiliar work. The model uses the computer the way a person would: it looks at a screenshot, picks one action, and repeats. Success is still claimed only after the shared executor reads back the expected typed changes through the same adapters Tab uses.

```sh
carry-desktop --operator crates/desktop/scenarios/operator-p104-queue.json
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

Each change's `app` selects the surface that sets up the fictional data and reads it back:

| App | Setup | Read-back (`holds`) |
| --- | --- | --- |
| Numbers | Numbers' `create` script operation, as in `--both` | The `read` script operation: D6 of the sheet this run created |
| Finder | `Finder::alongside()` | The file is in the destination folder on disk with its content intact |
| TextEdit | A new empty `Reminder draft.txt` opened in TextEdit | Accessibility value of the document's text area |

The operator never calls an adapter's `apply`. The goal text describes the outcome, not the clicks.

## Loop

`carry_agent::operator` is platform-independent and tested offline. The desktop provides the three seams.

1. **Precheck.** If every expected change already holds, stop with `AlreadyDone` and claim nothing, so the operator never takes credit for existing state.
2. **Observe** (`Screen`). ScreenCaptureKit captures the main display in process, scaled to 1280 px wide, as a JPEG. Carry's own windows (the agent cursor and its ripple) are excluded, and so is the system cursor. Cheap Accessibility text from the frontmost app's focused window is added: up to 160 labelled elements with their centers in screenshot pixels, within a 1.5 s deadline.
3. **Decide** (`Pilot`). The model gets the goal, the expected changes, the previous actions with their reasons and any refusals, the Accessibility text, and the image. It returns **one** action as strict structured output: `{"action": {"kind": "click", "x", "y"} | {"kind": "type", "text"} | {"kind": "key", "name"} | {"kind": "done"}, "reason"}`. Keys are `return`, `tab`, `delete` and the arrows. Escape is deliberately absent because Esc is the user's stop key.
4. **Guard.** Abort and the wall-clock budget are checked again after the model answers, so Esc during a model call stops **before** the next action. A click outside the screenshot is refused, not performed, and the refusal goes back to the model in the history.
5. **Act** (`Hands`). `carry_desktop::actuate::Actuators` picks the actuator (see [Hands off](#hands-off)) and animates the agent cursor. Screenshot pixels map to points by the display's width ratio. A short settle follows each action: 0.1 s after a click plus the 0.24 s ripple, 0.3 s after keys, and 0.2 s after an Accessibility action.
6. **Read back.** After each performed action, every expected change is read through its adapter's `holds`. When all of them hold, the loop ends without asking the model for `done`. This saves one screenshot and one model call (about 2.3 s), and success still rests only on a fresh read.
7. **Repeat** until all changes hold, the model says `done`, Esc, the step limit (default 20) or the budget (default 120 s).

## Finish

When the loop ends with all changes holding or with `done`, the expected changes run through the shared `execute()` wrapped as "already performed": precheck and apply are no-ops, and `holds` is the adapter's real read-back. Executor semantics stay identical: every change is read in order, and earlier changes are read again before joint success. The receipt is the shared `receipt()`, so it only says verified if every change holds. `done` without the changes holding reports "Check Numbers". A stop for any other reason (Esc, step limit, budget, error) reads nothing back and claims nothing.

## Hands off

Each action climbs one ladder and stops at the first rung that works. The choice lives in `carry_desktop::actuate` and is covered offline by `crates/desktop/tests/actuators.rs`, which uses a fake desk and a fake pointer.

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

The gate sits at the **action boundary**, in `Hands::perform` of `carry_desktop::actuate::Actuators`, after the hit test and before the first rung. `Actuators::guarded(Guard { allowed, asker, halted })` turns it on.

1. The target is read: the app name of the element's process (`Desk::app`), its role, its label (`Desk::label`: AXTitle, else AXDescription, else AXHelp) and whether it is secure (`Desk::secure`: role or subrole `AXSecureTextField`).
2. `carry_agent::gate::check` gets `Press` for a click, `Type` for typing and `Keys` for a key.
3. Allow performs the step. Refuse returns `Handled::Refused(reason)`, so the model sees why and can try another way. Ask calls `asker.ask(question)`. Continue performs the step. Stop performs nothing, sets `halted` and refuses every later step, and the run's abort check ends it as "Stopped. Nothing claimed."

`allowed: None` is a VM run. `Some(apps)` is a foreground run and refuses other apps. Operator v2's element-id actions call the same `gate::check` with the mark's role and label in their `perform`. See the [gate table](../../agent/README.md#safety-gate) and the [VM ask channel](background.md#operator-goals).

## Agent cursor

Operator mode uses the same cursor as an offer, without the key, moving. `ui/pointer.rs` drives one #89 `Marker` (`ui/marker.rs`): the rounded kite in the user's `marker::Colour` (`CursorColour`, Slate by default), drawn by the marker's own code, with no ⇥ tab pill (`Mark::Bare`). The panel floats at status-bar level, joins all spaces, ignores the mouse and never activates Carry.

- **Glide.** Before a click, the kite's tip glides to the target with ease-in-out over 0.25 s. Only the panel moves; nothing is redrawn per frame.
- **Click.** A ring in the same colour ripples out from the tip for 0.24 s.
- **Typing.** The pill comes back as words in the cursor's colour: `typing “Vendor review”` (`Mark::Typing`, the same face as `● listening`). When the cursor has no position yet, it glides to the focused element first. The next glide drops the pill again.
- **Finish.** Like an offer, the kite settles with ✓ when the shared receipt is verified, or × in the stale colour otherwise, then fades.

**Keeping it out of the model's screenshots.** We first tried `NSWindow.sharingType = .none`. In the VM it hid the panel from `screencapture`, but also from a ScreenCaptureKit recording, so demos and screen shares wouldn't show the pointer either. The capture now runs in process with `SCContentFilter(display:excludingWindows:)` and lists Carry's own windows. The model never sees the cursor, while recordings and screen shares still show it.

## Progress and receipt

There is no card: main's #89 UI replaced cards with the marker. Progress goes to stdout as one `step n: … · ax|pid|hid (reason) think …, act …` line per turn. The shared receipt (`carry_agent::receipt`) is printed after the run, and the cursor shows it as ✓ or ×.

## Model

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

The key has no `computer-use-preview` model. **gpt-6-luna with low reasoning** is the default. It's already the project's model, it was accurate to within 2 px, and it was the fastest. The call goes through `carry_model::respond_seeing`, next to the `respond` that decisions use: the brief as text plus the screenshot as a base64 JPEG with `detail: high`, `output_schema` for the action, and `reasoning.effort`. It applies the same completed-answer check as `respond`, so a reply that isn't a completed final answer counts as no action. No new provider was added.

Settings (environment): `CARRY_OPERATOR_MODEL` (falls back to `CARRY_MODEL`, then `gpt-6-luna`), `CARRY_OPERATOR_EFFORT` (`low`; empty omits it), `CARRY_OPERATOR_STEPS` (20), `CARRY_OPERATOR_SECONDS` (120), `CARRY_OPERATOR_SETTLE` (2 s for setup before the first screenshot), and `CARRY_OPERATOR_SHOTS=<dir>` to save every model screenshot as `step-NN.jpg`.

The last stdout line is `OPERATOR {json}` with stop, verified, steps, total time and per-step think, act and observe times.

## Live results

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
- No modifier keys, drag or scroll yet. Add them as new `Act` variants with tests first.
- Esc is polled every 10 ms through `CGEventSourceKeyState`. An in-flight model call isn't cancelled; the action it returns is dropped.
- No Langfuse trace yet. `Trace` has no constructor without a decision, and adding one belongs to W0.
