# Live end-to-end checks

These scripts drive the real `carry-desktop` app with real mouse and key events, record the screen, and verify the result. They read Numbers and the filesystem directly, so the result does not depend on Carry's own report.

For longer, manual operator sessions that go beyond current automation, see the [scenario library](scenarios/README.md).

## Prerequisites

- macOS with Numbers (Creator Studio). The scripts address it as `application id "com.apple.Numbers"` because a Mac may have two Numbers apps.
- Your terminal app has **Accessibility** access to send clicks and keys and **Screen Recording** access for `screencapture`. Allow Automation access for Numbers, Finder and System Events when macOS asks.
- Numbers opens new documents at **125% zoom** in a default-size window. The C6 click uses a fixed offset (`+533,+470`) from the window origin.
- `OPENAI_API_KEY` in your shell or in the repo's `.env`. Shell values take precedence. The scripts never print the key.
- Xcode command line tools (`swiftc`) and the Rust toolchain.
- **Keep your hands off the mouse and keyboard during a run.** Each run closes all open Numbers documents without saving, and closes Finder windows whose names contain `Carry-`, `Intake` or `Vendor review`. Prefer a dedicated macOS VM or a separate desktop session.

On a VM, grant the permissions above once to the terminal app inside the guest. Then run the scripts from that terminal, not over SSH, which usually lacks these permissions.

## Run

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
| Pause, trigger, Resume | While paused, switching apps offers nothing. Resume brings the offer back, and Tab writes the reminder. |
| reset, then Esc | A fresh Orders sheet is offered again. Esc changes no rows. Only the two accepted offers wrote. |
| Pause for 1 hour | The menu reads `Paused · resumes in 60 min`. Resume shows the dismissed offer again, and Esc dismisses it. |
| Permissions | The window lists every permission with its state |
| Quit | **Quit Carry** exits with status 0 |

Screenshots are cropped to the status item, the menu, the Recent and Cursor colour submenus and the Permissions window (`*-crop.png`).

## What `live-loop` proves

`e2e/live-loop.sh` starts `carry-desktop --shell --live crates/desktop/live/purchase.json` with live capture. It opens a fictional `Carry Observation Requests.csv` in Numbers (table renamed to `Purchase requests`) and a `Carry Observation Intake` folder with `P-104.txt` to `P-106.txt` under a fresh `CARRY_FILE_ROOT`. Selections are made with AppleScript. Nothing clicks the target cell, and the scenario never focuses an app on Carry's behalf. It needs the capture helper at the path baked into the binary.

| Step | Proves |
| --- | --- |
| prefix | Finder `P-106.txt`, then Numbers `P-104`: no trigger, no offer |
| Numbers → Finder, then Tab | Numbers `P-104`, then Finder `P-104.txt` triggers in Finder. No offer while Finder is in front (`Progress: Offer waits for Numbers`). When Numbers is in front again, the offer sets the queue and moves the file. Tab verifies both, and the read-back shows `Vendor review` and the file in `Vendor review`. The same item is not offered again. |
| Finder → Numbers, then Esc | Finder `P-105.txt`, then Numbers `P-105`: the queue offer appears in Numbers. Esc writes nothing. |
| Pause, Resume | While paused, the same handoff for `P-106` gives no trigger and no offer. After Resume it triggers and offers again, and Esc writes nothing. Only the accepted offer wrote. |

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

## Add a scenario

1. Create `e2e/<name>.sh`, source `lib.sh`, and call `e2e_start "<name>-<mode>"`.
2. Clean up the state from earlier runs, for example with `numbers_close_all` and `finder_close_matching`. Then call `app_start <flags>`.
3. Use `wait_for '<log regex>' <seconds>` before each step. Act with `numbers_select`, `click`, and `press tab|esc`, and capture screenshots with `shot <name>`.
4. Record each result as `<command>; check "<name>" $? "<detail>"`. Add `|| finish` when later steps cannot run.
5. Read back outcomes with `numbers_cell`, `numbers_range`, and file tests. Do not rely only on Carry's log.
6. End with `app_finish` and `finish`. Use fictional data only.
