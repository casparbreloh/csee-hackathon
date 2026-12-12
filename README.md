# Carry

A desktop assistant for CSEE × OpenAI. Ask Carry to fill an empty field, or run the macOS workflow watcher to suggest a recurring task. Review the change before Carry acts.

[Vision and architecture](VISION.md) · [Contributor guide](AGENTS.md) · [Live observation inspector](crates/observation/docs/inspector.md)

## Try the companion

```sh
cargo run --locked -p carry-desktop -- --companion
```

Choose **Try an example** for an offline rehearsal. **Esc** dismisses the proposal. **Tab** inserts the text into an in-memory form and reads it back. For your own text, type or paste it, choose a window, then select an empty field. The companion opens without model credentials or background capture.

On macOS, launching without arguments prints usage and exits. Choose the menu-bar watcher with `--shell --live CONFIG` or the Finder demo with `--finder`. On Linux and Windows, launching without arguments opens the companion.

| Goal | Command after `cargo run --locked -p carry-desktop --` |
| --- | --- |
| Draft from an instruction | `--ai` |
| Insert text in an existing, dedicated Agent Browser session | `--browser work` |
| Draft for that session | `--browser work --ai` |
| Watch the sample workflow on macOS | `--shell --live crates/desktop/live/purchase.json` |

See [what runs locally, platform requirements and the review flow](crates/desktop/docs/companion/README.md) and [the macOS workflow setup](crates/desktop/docs/live-loop.md). The Rune companion builds for macOS, Linux and Windows. Individual apps must expose readable, editable controls. Verify access on your platform before using real data.

## Shared model settings

For live model calls, copy [.env.example](.env.example) to the main checkout’s ignored `.env`. Linked Git worktrees use that same file. To override the connection in your shell, export `OPENAI_API_KEY` and, for a custom endpoint, `OPENAI_BASE_URL` together. Carry never mixes a key from one source with an endpoint from another.

| Variable | Purpose / default |
| --- | --- |
| `OPENAI_API_KEY` | Required for live model calls. No default. |
| `OPENAI_BASE_URL` | Optional custom API endpoint. Defaults to the OpenAI API. |
| `CARRY_MODEL` | Model ID. Defaults to `gpt-6-luna`. The shell value takes precedence. |

Offline workflows do not read credentials or call a model. See [observation decision replay](crates/observation/docs/decision-step.md) for the opt-in workflow command.

## Try Carry on macOS

`--numbers` and `--both` run without an OpenAI key. The standalone Finder demo uses the [shared model settings](#shared-model-settings).

Use a dedicated Mac desktop session for interactive tests. Grant Accessibility to the app launching Carry. The [agent evaluation](crates/agent/README.md) runs without focusing apps or sending input.

### Numbers

```sh
cargo run --locked -p carry-desktop -- --numbers
```

1. Allow Automation access to Numbers if macOS asks. Carry creates an unsaved document using the Blank template. Leave the sample at its default zoom (125% on the test Mac).
2. Select **C6** (“New vendor”). Carry reads the four completed examples and the selected request from the sample table. Carry compares the Category cells locally. The two matching examples agree on **D6 → Vendor review**.
3. Press **Tab** while the suggestion is visible. Carry rechecks the document, sheet, selection, sample values and blank destination, then fills D6. A checkmark means it read the value back from Numbers. Close the sample without saving when finished.

An unknown category, conflicting results or an unsupported queue produces no offer. This sample adapter supports only Vendor review. The adapter only targets the generated sample. The panel position assumes the default table layout. Carry embeds Agent Desktop for window bounds and uses in-process AppleScript for Numbers cells.

### Finder

```sh
cargo run --locked -p carry-desktop -- --finder
```

Select `P-104.txt` in the newly opened Intake folder in Finder list view. **Tab** moves the sample to Vendor review after Carry rechecks its selection and contents. Carry uses the embedded Agent Desktop adapter to confirm Finder selected the destination file, then reads it back. The temporary folders remain available for inspection.

### Numbers and Finder together

```sh
cargo run --locked -p carry-desktop -- --both
```

Carry opens a temporary Intake folder holding `P-104.txt` in Finder, then the Numbers sample. Select **C6** as in the Numbers demo. Carry shows **Vendor review** as grey ghost text in D6, with the [cursor and Tab marker](crates/desktop/docs/marker.md) at its end. The Finder move comes from choosing `--both`, rides along with the same Tab and shows in the receipt. Questions print to the terminal.

Carry finds D6 through Accessibility. It takes the column from the “Queue” header cell and the row from the “P-104” cell. If either is unavailable, it falls back to an estimate from the default layout at 125% zoom and says so in the terminal. Before recording, run `cargo run --locked -p carry-desktop -- --probe-d6`. It opens the sample, prints D6’s rectangle and how it was found, and shows the ghost and marker for ten seconds without a model call. On **Tab**, Carry first rechecks the Numbers selection and the file’s contents and location. If either changed, it does nothing. Otherwise it fills D6, reads it back, then moves the file and verifies its identity and contents on disk in Vendor review. It checks D6 once more before claiming both changes succeeded. After Tab the marker shows ✓ when every change verified, or turns amber when one did not. The receipt in the terminal marks ✓ for each change a fresh read confirmed. It stops at the first change that fails, names it, and marks later changes as not attempted. Agent scenarios for this are in `crates/agent/tests/changes.rs`.

These demos run once. **Esc**, another key, a click or scrolling dismisses the suggestion. Carry also dismisses it when a focus check sees another app in front. A brief switch between checks can go unnoticed. It expires after 15 seconds. When run alone, Finder sends the sample observations to the model. A clarification shows in the terminal, then ends the run.

### Menu bar

```sh
cargo run --locked -p carry-desktop -- --shell crates/agent/tests/fixtures/numbers-orders.json crates/agent/tests/fixtures/textedit-reminder.json
```

Carry stays in the menu bar and offers each scenario whenever its app is frontmost and the change still applies. After Tab or Esc it keeps watching. Pause, Recent receipts and Permissions are in the menu. See [the menu-bar shell](crates/desktop/docs/shell.md).

## Preview an offer

```sh
cargo run --locked -p carry-desktop -- --preview crates/agent/tests/fixtures/invoice.json
cargo run --locked -p carry-desktop -- --preview crates/agent/tests/fixtures/invoice-partial.json
cargo run --locked -p carry-desktop -- --preview crates/agent/tests/fixtures/p104-two-changes.json
```

Pass a proposal or a scenario with an `expected` proposal. Use JSON objects with unique field names for actions, changes and targets. Cell and text targets each need at least one edit. Preview prints the action and each change to the terminal without calling a model, accessing other apps or applying changes. A single known cell value also appears as a ghost with the marker for six seconds, near the top of the screen. A question mark flags changes with guessed values.

A `Proposal` can be `wait`, `ask` (`question` and up to three `options`) or `offer` (a `Plan`). A plan names the `action` with its `branch` (`route`, `follow_up` or `remind`) and parameters, a `reason` quoting the observed text, `runs` (cited examples), an optional `alternative`, and an ordered list of `changes`. Each change has an `app`, a `summary` and a `target` of kind `cells`, `text` or `file`. Cells and text fields can include the prior value (`before`) and `guessed: true`. The desktop adds these changes to the live offer’s display plan. The invoice fixtures are Marble's two recorded runs with the reply text and the result added, plus a new case to decide. They have no native adapter yet.

## Suggest changes from demonstrations on macOS

```sh
cargo run --locked -p carry-desktop -- --suggest crates/agent/tests/fixtures/routine-preview.json
```

Pass a trusted [routine snapshot](#replay-a-typed-routine-offline). Carry matches demonstrations locally and rereads the file before it shows the ghost value and marker on the first change. The sample shows R2’s lane, guessed seat (`?`) and file destination, with the number of matching runs. Incomplete, unmatched, ambiguous or changed snapshots stay quiet. No model is called.

Keys work while the first change’s app is frontmost. Esc dismisses the marker and writes nothing. Tab rereads the file. If the snapshot changed or the reread fails, nothing is written. Otherwise the shared executor applies each change through its target kind's adapter: cells in Numbers, or text fields in any app found through Accessibility. Before anything is written, every adapter checks the app still holds each change's `before` value. Each change is then read back. The marker shows ✓ or turns amber, and the receipt in the terminal shows what verified. File moves have no generic adapter yet, so a file change fails its check and nothing is written. With Langfuse configured, the trace exports only target kinds, timings and the outcome.

## Replay a purchase trigger offline

[Try the Numbers → Finder replay](crates/observation/docs/purchase-trigger.md#offline-replay) to see Observation stay quiet until a matching file is selected. No app or model is needed.

## Replay a typed routine offline

```sh
cargo run --locked -p carry-agent --example replay_routine -- crates/agent/tests/fixtures/routine-preview.json
```

This example uses `routine.preview(Matcher::Identity)` locally. It prints a JSON preview for R2 with a cell edit, a guessed seat and a file move. It reads the file again before printing. Pass a second file to simulate a fresh snapshot. A changed session, history, focus, permission or value yields `{"kind":"wait"}`. No credentials, export or execution are involved.

The caller supplies complete, trusted observations and ordered slots. Pass raw bytes to `Routine::from_json` so conflicting duplicate fields are rejected. Only `facts` participate in matching. Keep sensitive content out of these facts and declare identifiers locally when using a model. A `current` rule copies evidence from this item's `values`, `fixed` permits demonstrated choices and `fallback` marks an allowed guess when the named value is explicitly empty. Each edit needs an exact `observed` match to `replace` (empty by default). Conflicting examples or one unsupported change suppress the whole preview.

Call `Preview::changes_at` with a fresh routine before display. Compare the app and each ordered target, including `before` and `guessed`. Summaries omit values, so show the full targets locally, including secondary effects. Snapshot equality alone cannot establish that the source is still live.

## Replay a decision

```sh
cargo run --locked -p carry-agent --example replay < crates/agent/tests/fixtures/purchase.json
```

The command reads one context and prints one JSON decision. Supply ordered demonstrations with their final results, recent observations oldest first, the selected request and supported destinations. The desktop UI can call `carry_agent::decide` directly and match the result.

- `Wait` keeps the UI quiet.
- `Ask` requests a clarification with up to three short answers. Record the question and its answer together in the next observation, then decide again.
- `Offer` identifies the selected request, its source queue and the destination, with a quote from the cited example. Hold the returned offer while visible. Drop it on dismissal or call `offer.accept(&mut desk)` on acceptance.

On a decision error, clear the visible offer and report the provider or parsing failure. Keep the offer in the desktop process until acceptance or dismissal. The native adapter implements `PurchaseDesk` to conditionally move the selected request and read it back by ID. Display success only for `Outcome::Verified`. An `Unverified` result means the adapter reported a move but Carry could not confirm it on a fresh read. Inspect the desk before retrying.

See [agent evaluation](crates/agent/README.md) for the eight-case replay suite, verification rules and optional Langfuse tracing.
