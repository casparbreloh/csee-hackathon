# Live end-to-end checks

These scripts drive the real `carry-desktop` app with real mouse and key events, record the screen, and verify the result. They read Numbers and the filesystem directly, so the result does not depend on Carry's own report.

For longer, manual operator sessions that go beyond current automation, see the [scenario library](scenarios/README.md).

## Activity autocomplete

The browser checks use temporary profiles and a local model fixture. Install the inspector's Playwright dependencies and Chromium, put `agent-browser` on PATH and point `AGENT_BROWSER_EXECUTABLE_PATH` at Chromium.

```sh
cargo build --locked -p carry-desktop
node --test e2e/activity-inline.mjs
python3 -B e2e/activity-inline.py
```

On a dedicated Mac, use the [activity commands](../README.md#activity-autocomplete) with fictional data. Dismiss once and verify the document stays unchanged. Type a fresh prefix, accept once and verify the saved text and final caret. Also switch documents before Tab, and check that neither document receives a stale edit. In Numbers, check each previewed cell and an adjacent untouched cell.

## Prerequisites

- macOS with Numbers (Creator Studio). The scripts address it as `application id "com.apple.Numbers"` because a Mac may have two Numbers apps.
- Your terminal app has **Accessibility** access to send clicks and keys and **Screen Recording** access for `screencapture`. Allow Automation access for Numbers, Finder and System Events when macOS asks.
- Numbers opens new documents at **125% zoom** in a default-size window. The C6 click uses a fixed offset (`+533,+470`) from the window origin.
- `OPENAI_API_KEY` in your shell or in the repo's `.env`. Shell values take precedence. The scripts never print the key.
- Xcode command line tools (`swiftc`) and the Rust toolchain.
- **Keep your hands off the mouse and keyboard during a run.** Each run closes all open Numbers documents without saving, and closes Finder windows whose names contain `Carry-`, `Intake` or `Vendor review`. Prefer a dedicated macOS VM or a separate desktop session.

On a VM, grant the permissions above once to the terminal app inside the guest. Then run the scripts from that terminal, not over SSH, which usually lacks these permissions.

### The shared `carry-play` VM

`carry-play` stays running **with the Carry share**, which [Run in background](../crates/desktop/docs/background.md) needs. Start or restart it only through `e2e/vm-start.sh` (or `vm_start` in [`vmlib.sh`](vmlib.sh)). It reuses a warm VM that already has the share. Otherwise it takes the lock, stops the VM and runs `tart run carry-play --no-graphics --dir=carry:$HOME/CarryWork`. Never start it with a bare `tart run`, which drops the share.

Every runner must hold the one lock in the **main checkout**, `<repo>/target/vm.lock` (an `mkdir` with an `owner` line), while it restarts the VM or drives the guest's GUI. `vmlib.sh` finds that path through `git rev-parse --git-common-dir`, so it is the same from every worktree. Set `E2E_VM_LOCK` or `CARRY_VM_LOCK` to override it.

## Run

### Computer use in the VM

`e2e/computer-use.sh form|send [y|n]|scans` builds a fictional workspace under `target/e2e/computer-use/<scenario>-<time>/Paperwork` and runs `carry-desktop --ask "do: …" <workspace>`. The job runs in `carry-play` under the shared lock. The script answers gate questions with the second argument, then applies with `--background-apply` when the result verified, and writes `ask.log`, `apply.log`, `result.json`, `progress.ndjson`, `readback.txt` and the guest's final screenshot as `screen.jpg`. Operator v2 shoots only the front window. A full-screen shot (1280 px wide) is cropped to drop the desktop widgets on the left.

- `form`: the fictional [`mailform.swift`](mailform.swift), bundled as `Requests Form.app`, shows `requests-form/R-301.json` with Supplier, Category and Owner fields and Save and Send buttons; the status line reads `Saved` or `Sent` after a press. The goal fills the fields from the note `R-301.rtf` (28 pt, because 12 pt text is unreadable in the 1280 px screenshot) and saves.
- `send`: the same goal, then Send. The gate asks `Send?` (the fictional app is not a mail app). `y` continues and sends; `n` stops, nothing more is performed and nothing is offered.
- `scans`: three fictional invoice PDFs from [`scan.swift`](scan.swift) in `Inbox`, renamed and moved to `Invoices`.

The harness requires `jq`. It checks each PDF against its original bytes, including the existing invoice. For Send, it checks the gate decision and reads the form back after approval or compares the whole workspace after refusal. Missing results and failed jobs exit nonzero. Run `bash e2e/computer-use-offline.sh` to test these checks with a fictional CLI and no VM.

Set `CARRY_OPERATOR_STEPS`, `CARRY_OPERATOR_SECONDS` and `CARRY_OPERATOR_SETTLE` on the host. They are forwarded to the guest along with the key, over ssh stdin.

```sh
e2e/p104.sh tab   # accept: D6 and Finder both change
e2e/p104.sh esc   # dismiss: nothing changes
```

Generic adapter scenarios run `carry-desktop --offer` on fixtures in `crates/desktop/tests/fixtures`:

```sh
e2e/file.sh tab|esc|stale take    # Finder: Take-23.wav, Imports → Voices
e2e/file.sh tab|esc|stale lease   # Finder: Lease 14 Elm St.pdf, Inbox/Contracts → Signed/2026
e2e/file.sh suggest take          # Finder: the take move offered by a routine through --suggest
e2e/stock.sh tab|esc|stale        # Numbers: three cells in SKU-0417 of "Stock count"
```

`file.sh` creates a fresh root under `$TMPDIR`, selects the file in Finder and passes the root as `CARRY_FILE_ROOT`. `stale` edits the file or cell after the offer appears and before Tab. The scenario then expects `Something changed. Nothing was done.` and no write.

| Variable | Default | Purpose |
| --- | --- | --- |
| `E2E_BIN` | `target/debug/carry-desktop`, built with `cargo build --locked -p carry-desktop` if missing | Binary to test. Rebuild yourself after changes. |
| `E2E_DISPLAY` | Display containing the Numbers window, otherwise 1 | `screencapture -D` index. Setting it also starts the recording before launch. |
| `E2E_RECORD_SECONDS` | `60` | Recording length cap |

Each run writes `target/e2e/<scenario>-<mode>-<timestamp>/` with `results.txt`, `carry.log`, `recording.mov`, and screenshots (`ghost`, `result`, `after`, `failure`, each with a `-window` crop). The script exits with a non-zero status if any check fails. Every wait has a time limit.

## Measure native Rust coverage

On a dedicated Mac or VM, install `cargo-llvm-cov` (the [CI workflow](../.github/workflows/ci.yml) pins the version) and `llvm-tools-preview`. From the repository root with the default Cargo target directory:

```sh
(
    set -e
    cargo llvm-cov --locked --workspace --lcov --output-path target/workspace.lcov
    export CARGO_TARGET_DIR="$PWD/target/llvm-cov-target"
    coverage_env=$(cargo llvm-cov show-env --sh)
    eval "$coverage_env"
    export E2E_BIN="$CARGO_TARGET_DIR/debug/carry-desktop"
    e2e/island.sh
    e2e/live-loop.sh
    cargo llvm-cov report --lcov --output-path target/workspace-and-live.lcov
)
```

Compare the `crates/desktop/src/macos/` records in the two reports. Both scenarios must pass and quit cleanly to contribute complete profiles. The combined report is local and covers Rust only; it is not the [Sonar CI artifact](../.github/sonar.md).

## What `p104` proves

`PASS`/`FAIL` lines are checks. `INFO` lines report latency and do not count as checks.

| Check | Proves |
| --- | --- |
| sheet created | Carry created the Numbers sample and printed `Select C6` within 30 s |
| file starts in Intake | `P-104.txt` exists in Intake and not in Vendor review |
| Numbers window found | System Events reports window bounds, which set the click target and display |
| click selected C6 | A real click selected C6, confirmed by Numbers. The script tries up to 3 clicks. |
| ghost offered | Carry decided to offer and drew the D6 ghost within 60 s |
| ghost changes nothing by itself | While the ghost is visible, D6 is still empty and the file has not moved |
| Tab applied both changes *(tab)* | Carry reported a Finder result within 30 s of Tab |
| Numbers is in front for the result *(tab)* | Numbers, not Finder, is frontmost when the result shows |
| result title *(tab)* | Carry printed `Both changes verified` |
| Carry reports Numbers/Finder verified *(tab)* | Carry's own read-back succeeded for each app |
| app exited cleanly | `carry-desktop` exited with status 0 within 10 s |
| rows 2-5 untouched | The four examples are unchanged |
| read back: D6 = Vendor review *(tab)* | Numbers itself shows the accepted value |
| read back: file moved, content intact *(tab)* | The file exists only in Vendor review and still contains its fictional content |
| read back: D6 still empty, file still in Intake *(esc)* | Dismissal changed nothing |
| Carry applied nothing *(esc)* | Carry printed no per-app result |

## What `shell` proves

`e2e/shell.sh` starts `carry-desktop --shell` once with a table scenario (`numbers-orders.json`) and a text scenario (`textedit-reminder.json`), then runs every step against that one process. It opens the menu with a real click on the status item and finds menu items through System Events.

| Step | Proves |
| --- | --- |
| status item | The item is in the menu bar and its description reads `Carry: watching` |
| table offer, then Tab | Ghost cells appear for a new Orders sheet. Tab writes O-311, and the read-back matches. The shell keeps running. |
| Recent | The menu lists `Verified in Numbers · just now`. Its submenu shows the receipt line `✓ Numbers · …`. The Cursor colour submenu is captured as a screenshot. |
| text offer, then Esc | Without a restart, a new TextEdit document gets ghost text. Esc leaves it empty. |
| Carry active off, trigger, on | While inactive, switching apps offers nothing. Turning it on brings the offer back, and Tab writes the reminder. |
| reset, then Esc | A fresh Orders sheet is offered again. Esc changes no rows. Only the two accepted offers wrote. |
| Pause for 1 hour | The menu reads `Paused · resumes in 60 min`. Resume shows the dismissed offer again, and Esc dismisses it. |
| Permissions | The window lists every permission with its state |
| Quit | **Quit Carry** exits with status 0 |

Screenshots are cropped to the status item, the menu, the Recent and Cursor colour submenus and the Permissions window (`*-crop.png`).

## Inspect a `live-loop` run

- Rebuild `carry-desktop` before running; the script reuses an existing binary.
- In the printed run directory, `carry.ndjson` is the attempt timeline, `inputs.ndjson` contains observations, Desk reads and decision checkpoints, and `run.json` records the binary hash, checkout revision and live configuration. The binary hash identifies the actual executable even when it came from another checkout.
- Inspect even a failed run: `jq -c 'select(.record == "input") | .input' inputs.ndjson` from its run directory. The background writer flushes records as they arrive. A failed or killed run can lack the final `complete` record; use it for diagnosis, not scoring.
- Inputs are captured automatically for this fictional scenario. A recorded decision is not a label. Use the [Agent evaluation fixtures](../crates/agent/README.md#compare-two-builds) to measure improvements.

## What `live-loop` proves

`e2e/live-loop.sh` starts `carry-desktop --shell --live crates/desktop/live/purchase.json` with live capture. It opens a fictional `Carry Observation Requests.csv` in Numbers (table renamed to `Purchase requests`) and a `Carry Observation Intake` folder with `P-104.txt` to `P-106.txt` under a fresh `CARRY_FILE_ROOT`. Selections are made with AppleScript. Nothing clicks the target cell, and the scenario never focuses an app on Carry's behalf. It needs the capture helper at the path baked into the binary.

| Step | Proves |
| --- | --- |
| prefix | Finder `P-106.txt`, then Numbers `P-104`: no trigger, no offer |
| Numbers → Finder, then Tab | Numbers `P-104`, then Finder `P-104.txt` triggers in Finder. No offer while Finder is in front (`Progress: Offer waits for Numbers`). When Numbers is in front again, the offer sets the queue and moves the file. Tab verifies both, and the read-back shows `Vendor review` and the file in `Vendor review`. The same item is not offered again. |
| Finder → Numbers, then Esc | Finder `P-105.txt`, then Numbers `P-105`: the queue offer appears in Numbers. Esc writes nothing. |
| Carry active off, on | While inactive, the same handoff for `P-106` gives no trigger and no offer. Turned on, it triggers and offers again, and Esc writes nothing. Only the accepted offer wrote. |
| Shared recording | With `jq` installed, check `carry.ndjson` for one ordered match → shown → Tab attempt with two verified read-backs, two Esc attempts with no effects, no gaps, and completion after Quit. Check the same run in `inputs.ndjson` for observations, Desk reads and the exact context and output for prepared offers. |

## What `learn` proves

- On a dedicated Mac or VM, `bash e2e/learn.sh fast` enters two same-row copy examples without the usual wait between rows. It checks that Carry captures both edits, offers the third row’s own value without writing, and verifies the write on Tab.

`e2e/learn.sh` starts `carry-desktop --shell --live crates/desktop/live/learn.json`. That runs the two purchase workflows and learning from repeated edits in one shell, with no workflow or template for any case below. Edits are typed with real key events (`input type`, `return`, `tab`, `key 8 cmd`). Numbers cells and Finder files are selected with AppleScript, and form fields with real clicks. A Numbers selection is read back and retried up to three times, because AppleScript sometimes doesn't apply it. The data is fictional: a new `Workshop` table, a `Returns` table, the fictional form app [`requests.swift`](requests.swift) (built into `target/e2e/Carry Requests.app`, bundle `com.example.carry-requests`) with three request windows, and `Scan-01.pdf` to `Scan-05.pdf` in `Inbox` under a fresh `CARRY_FILE_ROOT`.

| Step | Proves |
| --- | --- |
| Numbers | Status typed as `Triaged` on T-201, then T-202, each committed with Return. One example offers nothing. Return moves to T-203, and its Status is offered as a ghost. The user moves to the ghost's cell, and Tab writes it. The read-back shows T-203 `Triaged` and T-204 untouched. |
| Own write | Selecting an example row commits the cell Carry wrote. The log reports it as Carry's own write, not an example. No offer follows, and the history stays at 2. |
| Esc | Selecting T-205 offers it. Esc writes nothing. |
| Disagreement | `Refund` on X-11 and `Exchange` on X-12, then X-13: Carry stays quiet and writes nothing. |
| Form | Owner and Queue typed in R-501 and R-502. Clicking R-503's Owner offers both fields. One plain Tab fills both fields. System Events reads each value back. Leaving R-503 reports Carry's own field write as not an example, with no new offer. |
| Finder | Scan-01 and Scan-02 moved from Inbox to Filed with ⌘C and ⌥⌘V. Selecting Scan-03 offers the move. Tab moves it, and the read-back shows Scan-04 still in Inbox. Carry's own move is not an example, with no new offer. Only the three accepted offers wrote. |

## What `demo` proves

`e2e/demo.sh` runs the [demo kit](demo/README.md): 48 fictional purchase requests with one shared prefix and five branches, in Numbers and Finder. The harness types Category and Size with real key events, selects rows with AppleScript and types the request ID in Finder to select the file.

| Step | Proves |
| --- | --- |
| prefix | For each open request, Category and Size are typed into its row. No trigger and no offer follow. |
| branches A to E | After the row and then the file are selected, the offer in Numbers writes that branch's Queue, Owner and Folder and moves the file to its folder. It changes nothing by itself. Tab verifies both changes, and Numbers and the folder read them back. |
| Esc | P-248 (branch B) is offered, and Esc writes nothing |
| conflicts | Software + Large and New vendor + Large get no offer, and nothing is written. Carry doesn't ask in the island yet. |

## What `memory` proves

`e2e/memory.sh` starts the live shell with a learn-only config written into the run folder and a fresh `CARRY_MEMORY` there. (`lib.sh` gives every script its own memory file, so no run sees another's rules; set `E2E_MEMORY` to override.) The data is the fictional `Lantern requests` table, L-500 to L-507, and `L-601.txt` to `L-603.txt` in `Intake` under a fresh `CARRY_FILE_ROOT`. Speech goes through `CARRY_SPEECH_TRANSCRIPT`; typed requests use the island chat.

| Step | Proves |
| --- | --- |
| (a) correct | Two Queue cells typed as `Vendor review`. Return lands on the Renewal row L-504, and the learned routine suggests Vendor review. Holding Tab with "no, Purchasing" corrects it. Nothing is written or remembered before Tab. Tab verifies, the log shows `Memory: remembered Category Renewal → Queue Purchasing · Correct`, and the file holds the rule. The Renewal row L-502 is then offered Purchasing from memory. Tab writes it and counts one use. |
| (b) restart | Quit and start again with the same file: `Memory: 1 rules`, and the Renewal row L-505 is offered Purchasing. Tab writes it. |
| (c) remember | With a New vendor row selected, typed "remember: new vendors go to Vendor review" shows `Remember this rule` and the rule in the island. Nothing is stored before Tab. Tab stores it, the island says `✓ Carry remembers`, and no cell changes. The New vendor row L-507 is then offered Vendor review. Esc writes nothing. |
| (d) forget | "what do you remember?" lists both rules and `Forget all` in the island. The menu's **Carry remembers** submenu lists both with ✕. ✕ on the New vendor rule removes it from the file, and the New vendor row L-506 gets no offer. |
| (e) files | `L-601.txt` and `L-602.txt` selected in Finder, typed "move these to Vendor review": two file moves, the island answers `Move 2 files to Vendor review`, and nothing moves before Tab. Tab verifies both. The read-back finds both in Vendor review with their content, and the unselected `L-603.txt` still in Intake. |

Screenshots: `island-remember.png`, `island-remembered.png`, `island-remembers.png`, `menu-remembers.png`, `island-files-answer.png`, `files-before.png`, `files-after.png` and `files-vendor-review.png`, each cropped to the island, the menu or the Finder window.

## What `suggest` proves

`e2e/suggest.sh <kind>-<mode>` runs `carry-desktop --suggest` on a fictional routine for each of two kinds: `cells` is an Orders sheet in Numbers ([routine-numbers.json](../crates/agent/tests/fixtures/routine-numbers.json)), and `text` is an empty TextEdit document ([routine-textedit.json](../crates/agent/tests/fixtures/routine-textedit.json)). The routine is copied into the run folder so the scenario can change it.

| Mode | Proves |
| --- | --- |
| `cells-tab`, `text-tab` | The ghost and marker appear and change nothing by themselves. Tab writes the change, Carry reports it verified, and the read-back from Numbers or TextEdit matches |
| `cells-esc`, `text-esc` | Esc dismisses the marker. The app is unchanged and no step ran |
| `cells-stale`, `text-stale` | The routine file changes after the marker appears. Tab reports `Something changed. Nothing was done.` The app is unchanged and no step ran |
| `cells-edited` | O-311's Status changes in Numbers after the marker appears, while the routine stays the same. The adapter's precheck reports `ContextChanged`, and the user's value remains |

## Run INV-01 on a Mac or VM

```sh
e2e/invoice-exception.sh tab
e2e/invoice-exception.sh esc
e2e/invoice-exception.sh stale
e2e/invoice-exception.sh corrected
e2e/invoice-exception.sh corrected --auto-key
```

- Run from a terminal in a logged-in macOS desktop session, on your Mac or in a VM. **The script closes all open Numbers documents without saving.** Grant the terminal Accessibility and allow the Numbers, Finder and System Events automation prompts. Use an up-to-date `carry-desktop` build.
- Follow the terminal prompts to copy from local `.eml` files in Mail and paste into Numbers. The script drives the Finder handoff and checks the offer and the independent sheet/file state. In `tab` and `esc`, keep Numbers in front and press the indicated key. `stale` changes the quantity and sends Tab itself; `--auto-key` also sends the final key for `tab` and `esc`, not the earlier Mail/Numbers gestures.
- `corrected` accepts the first offer, then reveals a corrected slip. Follow the prompts to paste the quantity and receipt revision, then accept the second offer separately. The harness relaunches Carry with the correction routine but keeps the same workbook and files. Readback checks both handoffs and leaves `PO-042` untouched. `--auto-key` sends both Tab presses in this mode.
- No messages are sent, no screen is recorded, and no model key is needed. `target/e2e/INV-01-*/` contains results, the first `carry.log`, `correction.log` in corrected mode, and disposable fixtures. Existing Langfuse settings can export the interaction, but the script does not check hosted ingestion.
- See [INV-01](scenarios/invoice-exception.md) for the full journey. Clean-first receipts, wrong-paste provenance, automatic switching to the correction routine, and unattended input are not covered.

## What `talk` proves

`e2e/talk.sh grammar|model` starts the live shell and drives [Talk to Carry](../crates/desktop/docs/talk.md) with real key events: `input hold ropt|tab SECONDS`. Speech comes from `say -o` through `CARRY_SPEECH_FILE`. With `E2E_SPEECH=transcript`, a text file goes through `CARRY_SPEECH_TRANSCRIPT` and skips the recognizer. `model` sets `CARRY_TALK_MODEL=1`.

| Step | Proves |
| --- | --- |
| Do | Hold right ⌥ with P-107 to P-109's Queue cells selected and say "Set these to vendor review": three ghosts appear and nothing is written. Tab verifies all three, and the read-back shows `Vendor review`. |
| Esc | The same for two rows, then Esc writes nothing |
| Unclear | A sentence that isn't a request: no offer and nothing written |
| Correct | The Numbers → Finder workflow suggests `Vendor review` and a file move for P-106. Hold Tab and say "No, purchasing": both ghosts change to `Purchasing`. Tab verifies both, and the read-back shows the cell and the file in Purchasing. |

Screenshots: `do-listening`, `do-ghosts`, `correct-before`, `correct-listening`, `correct-after`. The log reports `talk · release → ghost` latency.

## Add a scenario

1. Create `e2e/<name>.sh`, source `lib.sh`, and call `e2e_start "<name>-<mode>"`.
2. Clean up the state from earlier runs, for example with `numbers_close_all` and `finder_close_matching`. Then call `app_start <flags>`.
3. Use `wait_for '<log regex>' <seconds>` before each step. Act with `numbers_select`, `click`, and `press tab|esc`, and capture screenshots with `shot <name>`.
4. Record each result as `<command>; check "<name>" $? "<detail>"`. Add `|| finish` when later steps cannot run.
5. Read back outcomes with `numbers_cell`, `numbers_range`, and file tests. Do not rely only on Carry's log.
6. End with `app_finish` and `finish`. Use fictional data only.

## What `island` proves

`e2e/island.sh` starts the live shell with `purchase.json` and drives the [Carry island](../crates/desktop/docs/island.md) with real key and mouse events. `input hold ropt 0.06` taps right ⌥. `input type` and `return` send the chat request. Speech goes through `CARRY_SPEECH_TRANSCRIPT`. The data is the fictional purchase table P-100 to P-110. Island screenshots are cropped to the island's logged frame.

| Step | Proves |
| --- | --- |
| placement | The idle notch shows only the watching dot and hangs from the top centre at menu-bar height (no notch in the VM) |
| (a) Carry active | Off: `Carry · paused`, and a Finder → Numbers handoff gives no trigger and no offer. A tap still opens the chat without taking the front app. On: the handoff offers again, on the marker only. Esc writes nothing. |
| (b) chat | P-104 to P-106's Queue selected, "set these to Vendor review": the island answers `Set 3 rows to Vendor review`, three ghosts appear, Numbers stays in front and nothing is written. Tab verifies all three, the island shows done and collapses, and the read-back matches. |
| (c) question | Supplier to Queue selected for two rows, "set these to Hold": the island asks `Which column gets Hold?`. Key 3 picks Queue and two Hold ghosts appear. Esc writes nothing. |
| (d) talk, unclear, Esc | Holding right ⌥ shows the waveform and offers two rows. An unclear chat shows the `not understood` miss. Esc in the chat sends nothing. Only the accepted chat wrote. |

## What `chat` proves

`e2e/chat.sh` starts the live shell with `purchase.json` and drives the [chat in the island](../crates/desktop/docs/island.md#conversation) with real key and mouse events. It clicks the island and its buttons at the frames the app logs (`Island frame:`, `Island button:`). Speech goes through `CARRY_SPEECH_TRANSCRIPT`; the data is the fictional purchase table.

| Step | Proves |
| --- | --- |
| (a) menu, reply | **Chat with Carry…** opens the chat. "can you hear me" gets a reply, the history is `you · reply`, focus is back in Numbers and nothing is written. |
| (b) click, help | A click on the island opens the chat. "help" adds a second reply, which collapses after a few seconds. |
| (c) request, history | "set these to Vendor review" on three rows: the answer and done become Carry turns, Tab verifies three cells, and the history keeps the last six turns. A click reopens the chat with them. Esc closes it. |
| (d) inline question | "set these to Hold" on two rows asks `Which column gets Hold?` in the chat. A click on choice 3 picks Queue and two Hold ghosts appear. Esc writes nothing. |
| (e) misses | "paint it blue" shows the `not understood` miss. Holding right ⌥ with an empty transcript shows the `silence` miss with a Microphone settings button. |
| (f) Clear | **Clear** empties the history. Only the accepted request wrote. |
