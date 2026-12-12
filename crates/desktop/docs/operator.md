# Operator mode (spike)

Adapters are fast and verified, but they only cover the apps we support. Operator mode is the fallback for unfamiliar work. The model uses the computer the way a person would: it looks at a screenshot, picks one action, and repeats. Success is still claimed only after the shared executor reads back the expected typed changes through the same adapters Tab uses.

```sh
carry-desktop --operator crates/desktop/scenarios/operator-p104-queue.json
```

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
2. **Observe** (`Screen`). `screencapture` of the main display is scaled to 1280 px wide JPEG with `sips`. Cheap Accessibility text from the frontmost app's focused window is added: up to 160 labelled elements with their centers in screenshot pixels, within a 1.5 s deadline.
3. **Decide** (`Pilot`). The model gets the goal, the expected changes, the previous actions with their reasons and any refusals, the Accessibility text, and the image. It returns **one** action as strict structured output: `{"action": {"kind": "click", "x", "y"} | {"kind": "type", "text"} | {"kind": "key", "name"} | {"kind": "done"}, "reason"}`. Keys are `return`, `tab`, `delete` and the arrows. Escape is deliberately absent because Esc is the user's stop key.
4. **Guard.** Abort and the wall-clock budget are checked again after the model answers, so Esc during a model call stops **before** the next action. A click outside the screenshot is refused, not performed, and the refusal goes back to the model in the history.
5. **Act** (`Hands`). CGEvent posts at the HID tap: move then click, Unicode typing in chunks of 16 UTF-16 units, or one key press. Screenshot pixels map to points by the display's width ratio. A 350 ms settle follows each action.
6. **Read back.** After each performed action, every expected change is read through its adapter's `holds`. When all of them hold, the loop ends without asking the model for `done`. This saves one screenshot and one model call (about 2.3 s), and success still rests only on a fresh read.
7. **Repeat** until all changes hold, the model says `done`, Esc, the step limit (default 20) or the budget (default 120 s).

## Finish

When the loop ends with all changes holding or with `done`, the expected changes run through the shared `execute()` wrapped as "already performed": precheck and apply are no-ops, and `holds` is the adapter's real read-back. Executor semantics stay identical: every change is read in order, and earlier changes are read again before joint success. The receipt is the shared `receipt()`, so it only says verified if every change holds. `done` without the changes holding reports "Check Numbers". A stop for any other reason (Esc, step limit, budget, error) reads nothing back and claims nothing.

## Card

A non-activating panel near the bottom right shows the goal, the last six steps and "Operator · step n of N · Esc stops". It ignores mouse events. It shows up in the screenshots, and the instructions tell the model never to touch it. After the run, the shared receipt card replaces it for 3 s.

## Model

Probed on 1280×720 VM screenshots with strict JSON-schema output through the Responses API (the API rig uses), for two click targets (a Dock icon and a template thumbnail):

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

The key has no `computer-use-preview` model. **gpt-6-luna with low reasoning** is the default. It's already the project's model, it was accurate to within 2 px, and it was the fastest. Everything goes through `rig-core`'s OpenAI provider: `UserContent::Image` with base64 JPEG and `detail: high`, `output_schema` for the action, and `reasoning.effort` via `additional_params`. No new provider was added.

Settings (environment): `CARRY_OPERATOR_MODEL` (falls back to `CARRY_MODEL`, then `gpt-6-luna`), `CARRY_OPERATOR_EFFORT` (`low`; empty omits it), `CARRY_OPERATOR_STEPS` (20), `CARRY_OPERATOR_SECONDS` (120), `CARRY_OPERATOR_SETTLE` (2 s for setup before the first screenshot), and `CARRY_OPERATOR_SHOTS=<dir>` to save every model screenshot as `step-NN.jpg`.

The last stdout line is `OPERATOR {json}` with stop, verified, steps, total time and per-step think, act and observe times.

## Live results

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
- No modifier keys, drag or scroll yet. Add them as new `Act` variants with tests first.
- Esc is polled every 10 ms through `CGEventSourceKeyState`. An in-flight model call isn't cancelled; the action it returns is dropped.
- No Langfuse trace yet. `Trace` has no constructor without a decision, and adding one belongs to W0.
