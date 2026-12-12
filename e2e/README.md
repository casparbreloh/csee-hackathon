# Live end-to-end checks

These scripts drive the real `carry-desktop` app with real mouse and key events, record the screen, and verify the result. They read Numbers and the filesystem directly, so the result does not depend on Carry's own report.

## Prerequisites

- macOS with Numbers (Creator Studio). The scripts address it as `application id "com.apple.Numbers"` because a Mac may have two Numbers apps.
- Your terminal app has **Accessibility** access to send clicks and keys and **Screen Recording** access for `screencapture`. Allow Automation access for Numbers, Finder and System Events when macOS asks.
- Numbers opens new documents at **125% zoom** in a default-size window. The C6 click uses a fixed offset (`+533,+470`) from the window origin.
- `OPENAI_API_KEY` in your shell or in the repo's `.env`. Shell values take precedence. The scripts never print the key.
- Xcode command line tools (`swiftc`) and the Rust toolchain.
- **Keep your hands off the mouse and keyboard during a run.** Each run closes all open Numbers documents without saving, and closes Finder windows whose names contain `Carry-`. Prefer a dedicated macOS VM or a separate desktop session.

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

## Add a scenario

1. Create `e2e/<name>.sh`, source `lib.sh`, and call `e2e_start "<name>-<mode>"`.
2. Clean up the state from earlier runs, for example with `numbers_close_all` and `finder_close_matching`. Then call `app_start <flags>`.
3. Use `wait_for '<log regex>' <seconds>` before each step. Act with `numbers_select`, `click`, and `press tab|esc`, and capture screenshots with `shot <name>`.
4. Record each result as `<command>; check "<name>" $? "<detail>"`. Add `|| finish` when later steps cannot run.
5. Read back outcomes with `numbers_cell`, `numbers_range`, and file tests. Do not rely only on Carry's log.
6. End with `app_finish` and `finish`. Use fictional data only.
