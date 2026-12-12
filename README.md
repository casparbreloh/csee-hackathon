# Carry

Carry offers a sentence as you type, recognizes a familiar handoff between Numbers and Finder, and lets you ask for help from the Mac menu bar. **Tab** applies the visible suggestion. **Esc** dismisses it. If the context changes, Carry withdraws the offer.

## Run Carry on a Mac

Use a test session with fictional documents. Install [Rust with rustup](https://rustup.rs/), Xcode Command Line Tools, Python 3 and Apple Numbers. The first run downloads the pinned Rust toolchain and builds the app.

```sh
git clone https://github.com/casparbreloh/csee-hackathon.git
cd csee-hackathon
python3 -B e2e/demo/run.py
```

This starts the menu-bar app with local purchase and inventory workflows, typed commands and a new sample folder. No API key is needed for the purchase example. Keep the terminal open. **Ctrl+C** or **Quit Carry** stops the session. A new run creates a clean desk with separate memory and leaves the previous one intact.

**For autocomplete and AI chat**, export `OPENAI_API_KEY` in the same terminal before running the command. The launcher checks the exported variable. With a key, eligible foreground text and examples can go to the model. The launcher keeps screen sharing for chat off unless you set `CARRY_CHAT_SCREEN=1`. See [model settings](#shared-model-settings) and [what activity sends](#activity-autocomplete).

Open **Permissions…** in Carry’s menu. Grant Accessibility and Input Monitoring to the responsible app when requested, then restart Carry. Allow Automation for Numbers and Finder. Screen Recording lets Carry place cell previews using a local image of the window. Microphone and Speech Recognition are optional for voice.

### Try a handoff, then a case where Carry stays quiet

1. Press **⇧⌘G** in Finder and paste the printed **Desk** path. Open **Purchase requests.csv** in Numbers. Name the **table** `Purchase requests`. Leave the first nine rows visible. Open **Intake** in Finder in list view.
2. On row 9, type `New vendor` in **D9** and `Standard` in **E9**. Select **A9** (`P-241`) and pause two seconds. Within a minute select **P-241.txt** in Intake and return to Numbers.
3. Check that the preview names **all three cells and the file destination**. Tap **Tab** once. Check **F9:H9** for `Vendor review`, `Sam`, `Vendor review` and look for **P-241.txt** in the **Vendor review** folder. For a dismissal test use row 2 (`P-248`), `Renewal` and `Standard`, then **Esc**. The cells should stay blank and the file should stay in Intake.
4. Repeat on row 4 (`P-246`) with `Software` and `Large`. The history does not resolve the conflict, so there should be no routing offer. Run without a key to isolate the workflow from independent text predictions.

The [demo kit](e2e/demo/README.md) supplies the workflow and 40 completed requests. The current row and file selection trigger it. The history supplies the values. [Learning from your own edits](#learn-from-repeated-edits) is a separate mode.

### Try typing or asking

- **Activity** needs a key. Type `If you have any questions, please` in a new TextEdit document and pause. If a gray continuation appears, tap **Tab** once or keep typing to dismiss it.
- **Chat** opens from **Chat with Carry…** or a tap of right **⌥**. Try `what do you remember?` to check the shortcut. Hold right **⌥** to speak on a Mac with [on-device speech](crates/desktop/docs/talk.md) available.
- **No Mac required** for a setup check. Run `python3 -B e2e/demo/run.py --dry-run` to prepare the files and print the launch command. Use `cargo test --locked -p carry-agent --test demo_kit` for the offline workflow scenarios.

If no offer appears, check the permissions, table name, selected ID and filename, then retry with a fresh sample. Carry can stay silent when it cannot identify the target. For a model-free [replay](#replay-a-decision), include quiet cases alongside accepted changes, as in the [Marble challenge](https://github.com/marble-company/make-it-hackathon).

## Other entry points

| What to try | Entry point |
| --- | --- |
| [Activity autocomplete](#activity-autocomplete) in a focused field or Numbers selection | `cargo run --locked -p carry-desktop -- --activity` |
| [Inline suggestions](#inline-suggestions) in an existing browser session or desktop app | `cargo run --locked -p carry -- --help` |
| [macOS workflows, speech and the menu bar](#try-carry-on-macos) | `cargo run --locked -p carry-desktop -- --help` |
| [Operator mode](crates/desktop/docs/operator.md) with a model and screenshots | Explicit `carry-desktop --operator` session |
| [Decision and activity replays](#verify-inline-fields) | `cargo run --locked -p carry --no-default-features --bin eval -- evals/focus.jsonl` |

[Vision and architecture](VISION.md) · [Contributor guide](AGENTS.md) · [Live observation inspector](crates/observation/docs/inspector.md)

Each Rust package lives under [crates/](crates/) with its own source and integration tests. [Carry](crates/carry/) runs the portable inline app and its evaluator. The [desktop shell](crates/desktop/) combines [observation and workflow matching](crates/observation/), [agent decisions and execution](crates/agent/) and [model access](crates/model/). Both apps have their own approval loop.

## Activity autocomplete

Choose one command. Each enables [live model calls](#shared-model-settings) for the duration of the session.

```sh
cargo run --locked -p carry-desktop -- --activity com.apple.TextEdit
cargo run --locked -p carry-desktop -- --activity
cargo run --locked -p carry-desktop -- --activity --browser work
```

On macOS, grant Accessibility access and try typing `If you have any questions, please` in a new TextEdit document. Pause briefly. Carry waits 250 ms before asking for a short continuation and can stay silent. A gray preview and a colored Tab shortcut mark the offer. Tab applies it once. Escape, typing and changing focus dismiss it. Stop with Ctrl+C.

Omitting the bundle ID follows supported foreground apps. In Numbers, select blank cells in a column with a repeated pattern and distinct row identifiers. One Tab accepts the whole preview. Readback checks for each change can detect a partial write. Already written cells may remain if another write fails. The window image used for placement stays local. Excel is excluded from passive autocomplete. Some editors hide the insertion point or have their own competing predictions.

For web forms, open a trusted page over HTTPS or loopback in a named Agent Browser session first. Substitute its name for `work`. Carry pins the origin and binds offers to the original field. Run one watcher per target.

Use fictional data for trials. Eligible requests can include field labels, the current prefix, up to three recent matching entries, table examples and feedback counts. Sensitive-field detection is best effort. Do not use this mode with confidential content. The native adapter uses Agent Desktop for process and window identity and interaction leases, macOS Accessibility for text ranges, and Numbers scripting for spreadsheet reads and writes.

## Inline suggestions

In a dedicated Agent Browser session, open a trusted test form over HTTPS or localhost. Each record needs a stable identifier, context and labelled text fields. Use a named session. Carry attaches to that session and pins its first usable origin. You can also target a desktop app by name.

```sh
cargo run --locked -p carry -- --browser work --item Ticket --match Kind --trace
cargo run --locked -p carry -- --app 'Print Desk' --item Ticket --match Kind --trace
```

Choose one command and substitute your own session, app and labels. Run one watcher per app so two listeners cannot compete for Tab. For browser discovery, omit both labels if just one context value contains digits. Enter the same kind of change on two different records, then focus a matching empty field. The browser shows the proposed values together. One Tab applies all visible suggestions and reads each one back. Escape or typing cancels. A failed readback stops the remaining writes. Earlier writes may remain.

The [inline agent](crates/carry/src/agent/) learns settled [activity](crates/carry/src/agent/activity.rs) and binds each [review](crates/carry/src/agent/review.rs) to its original target. [Agent Browser](crates/carry/src/adapters/browser/) handles pages. [Agent Desktop](crates/carry/src/adapters/desktop.rs) reads native controls and [Rune](crates/carry/src/bin/carry/overlay.rs) draws one field hint at a time. On macOS grant Accessibility and keyboard access. Windows and Linux support clicking the marker where placement is available. Native runs have been verified on macOS only.

[Memory](crates/carry/src/memory.rs) lasts for the session. `--memory PATH` persists labels and values in local plaintext. Use a private directory. Stop the watcher and run `cargo run --locked -p carry -- --memory PATH --forget` to clear it.

For optional local inference add `--infer Issue` to an explicit `--item` command. Set `CARRY_MODEL_URL` to a loopback Responses API root such as `http://127.0.0.1:8080/v1`. Scope `CARRY_MODEL` to the inline command because the shell also reads that variable for its own provider. Only the named descriptions enter inference. They may contain sensitive text. The model selects a learned group or abstains. It can still interrupt on unfamiliar work. The workflow shell and operator use the connection settings below.

### Verify inline fields

```sh
lint/approval
cargo test --locked --workspace
cargo run --locked -p carry --no-default-features --bin eval -- evals/focus.jsonl
CARRY_FLOWS=evals/activity.jsonl cargo test --locked -p carry --no-default-features --test flows replay_activity -- --nocapture
cargo build --locked -p carry --bin carry --example browser-check
python3 -B e2e/browser.py
```

`lint/approval` checks the headless build and compiles examples of invalid approvals to confirm Rust rejects them. Browser checks use a temporary profile with fictional data, `agent-browser` on PATH and `AGENT_BROWSER_EXECUTABLE_PATH` pointing to Chromium.

[Focus cases](evals/focus.jsonl) evaluate one decision. [Activity flows](evals/activity.jsonl) replay settled observations in order, with fresh memory per line. The agent sees only the current event and prior examples. `--trace` emits counts, timings and outcomes without field contents. Decision timing excludes rendering. For opt-in Langfuse export pass `--langfuse` with `LANGFUSE_BASE_URL`, `LANGFUSE_SECRET_KEY` and either `LANGFUSE_PUBLIC_KEY` or `LANGFUSE_PROJECT_ID`. The inline watcher sends traces in order on a separate thread. It drops a new trace with a warning if 32 are already queued. Stopping the app can leave pending exports unsent. The evaluator waits for each response and fails on a rejected export.

## Shared model settings

For live model calls, copy [.env.example](.env.example) to the main checkout’s ignored `.env`. Linked Git worktrees use that same file. To override the connection in your shell, export `OPENAI_API_KEY` and, for a custom endpoint, `OPENAI_BASE_URL` together. Carry never mixes a key from one source with an endpoint from another.

| Variable | Purpose / default |
| --- | --- |
| `OPENAI_API_KEY` | Required for live model calls. No default. |
| `OPENAI_BASE_URL` | Optional custom API endpoint. Defaults to the OpenAI API. |
| `CARRY_MODEL` | Model ID. Defaults to `gpt-6-luna`. The shell value takes precedence. |

Offline workflows do not read credentials or call a model. See [observation decision replay](crates/observation/docs/decision-step.md) for the opt-in workflow command.

## Try Carry on macOS

Running `carry-desktop` without arguments or with `--help` prints usage and exits before opening apps or configuring a model. The sample commands `--numbers` and `--both` run locally. The live shell can use a model when enabled. The standalone `--finder` demo uses the [shared model settings](#shared-model-settings).

Use a dedicated Mac desktop session for interactive tests. Grant Accessibility to the app launching Carry. The [agent evaluation](crates/agent/README.md) runs without focusing apps or sending input.

### Learn from repeated edits

```sh
CARRY_FILE_ROOT=~/Documents/carry-learn cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/learn.json
```

With [learning enabled](crates/desktop/docs/live-loop.md#learned-routines), repeat the same edit on two different rows, forms or files. Move to a third matching item. Carry can show a [Tab marker](crates/desktop/docs/marker.md) without a written workflow. Press **Tab** once to recheck the item and apply the visible changes together. **Esc** dismisses the suggestion. Carry ignores matching echoes of its own writes for 60 seconds. Pausing clears the examples.

Carry also keeps a small [memory](crates/agent/README.md#memory) of rules in `~/Library/Application Support/Carry/memory.json` (set `CARRY_MEMORY` to move it). A correction you accept, "remember: new vendors go to Vendor review" typed in the [island](crates/desktop/docs/island.md) or said, and a learned offer you accept become rules that survive a restart. **Carry remembers** in the menu lists them, with ✕ to forget one.

The sample also watches the purchase workflows. Use `--shell --live crates/desktop/live/purchase.json` to watch just those workflows. See the [fictional learning scenarios](e2e/README.md#what-learn-proves) for setup.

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
