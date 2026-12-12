# Live end-to-end checks

These scripts drive the real `carry-desktop` app with real mouse and key events, record the screen, and verify the result. They read Numbers and the filesystem directly, so the result does not depend on Carry's own report.

## Prerequisites

- macOS with Numbers (Creator Studio). The scripts address it as `application id "com.apple.Numbers"` because a Mac may have two Numbers apps.
- Your terminal app has **Accessibility** access to send clicks and keys and **Screen Recording** access for `screencapture`. Allow Automation access for Numbers, Finder and System Events when macOS asks.
- Numbers opens new documents at **125% zoom** in a default-size window. The C6 click uses a fixed offset (`+533,+470`) from the window origin.
- `OPENAI_API_KEY` in your shell or in the repo's `.env`. Shell values take precedence. The scripts never print the key.
- Xcode command line tools (`swiftc`) and the Rust toolchain.
- macOS 15 or later for the recording. `input record` uses ScreenCaptureKit and finalizes the file when it gets SIGINT. `screencapture -v` can't be used because it only writes its file when its `-V` time runs out: SIGINT and SIGTERM kill it without a file.
- **Keep your hands off the mouse and keyboard during a run.** Each run closes all open Numbers documents without saving, and closes Finder windows whose names contain `Carry-`. Prefer a dedicated macOS VM or a separate desktop session.

On a VM, grant the permissions above once to the terminal app inside the guest. Then run the scripts from that terminal, not over SSH, which usually lacks these permissions.

## Run

```sh
e2e/p104.sh tab   # accept: D6 and Finder both change
e2e/p104.sh esc   # dismiss: nothing changes
```

| Variable | Default | Purpose |
| --- | --- | --- |
| `E2E_BIN` | `target/debug/carry-desktop`, built with `cargo build --locked -p carry-desktop` if missing | Binary to test. Rebuild yourself after changes. |
| `E2E_DISPLAY` | Display containing the Numbers window, otherwise 1 | Display index, in `CGGetActiveDisplayList` order, for screenshots and the recording. Setting it also starts the recording before launch, so sheet creation is recorded. |
| `E2E_RECORD_SECONDS` | `60` | Recording length cap |
| `E2E_INPUT` | `target/e2e/input`, compiled from `e2e/input.swift` when missing or older | Input and recording helper |
| `E2E_PREBUILT` | unset | Never compile or build. `E2E_BIN` and `E2E_INPUT` must already exist. `vm.sh` sets this in the guest. |

Each run writes `target/e2e/<scenario>-<mode>-<timestamp>/` with `results.txt`, `carry.log`, `recording.mov` (with `recording.log` for recorder errors), and screenshots (`ghost`, `result`, `after`, `failure`, each with a `-window` crop). The script exits with a non-zero status if any check fails. Every wait has a time limit.

## Run in a Tart VM

`e2e/vm.sh` runs any scenario inside a running Tart macOS VM from the host, so the host's mouse and keyboard stay free.

```sh
set -a; . .env; set +a
e2e/vm.sh p104 tab target/debug/carry-desktop
e2e/vm.sh p104 esc target/debug/carry-desktop
```

1. It compiles `e2e/input.swift` on the host for macOS 13 and later, because the guest may run an older macOS than the host.
2. It takes the VM lock `target/vm.lock`, waiting while another run holds it. A lock older than 30 minutes is stale and is taken over.
3. It pushes the binary, the input helper and `e2e/*.sh` to `~/carry/run-<run>/` in the guest. Nothing is compiled in the guest: `E2E_PREBUILT=1` stops `lib.sh` from calling `swiftc` or `cargo`.
4. It runs the scenario in the guest's logged-in GUI session (`launchctl asuser`) with `E2E_DISPLAY=1`. `OPENAI_API_KEY` and `CARRY_MODEL` reach the guest on stdin and live only in the process environment there.
5. It copies the artifacts to `target/e2e/vm/<run>/`, adds the guest output as `vm.log`, removes the guest folder and releases the lock. Its exit status is the scenario's, or 124 after `E2E_VM_TIMEOUT`.

The guest needs SSH as `admin` with passwordless `sudo`, and Accessibility, Screen Recording and Automation (Numbers, Finder, System Events) granted to `sshd-keygen-wrapper`, the process macOS charges for SSH sessions. A freshly cloned VM may ask for Automation once per app; until someone clicks Allow, the scenario's first `osascript` call blocks.

| Variable | Default | Purpose |
| --- | --- | --- |
| `E2E_VM` | `carry-play` | Tart VM name |
| `E2E_VM_LOCK` | `$CARGO_TARGET_DIR/vm.lock`, else `target/vm.lock` | Lock directory shared by everyone using the VM |
| `E2E_VM_OWNER` | `e2e/vm.sh` | Name written to the lock's `owner` file |
| `E2E_VM_LOCK_WAIT` | `3600` | Seconds to wait for the lock |
| `E2E_VM_TIMEOUT` | `600` | Seconds before the run is killed |
| `E2E_VM_KEEP` | unset | Keep the guest folder for debugging |
| `E2E_VM_TRACE` | unset | Run the scenario with `bash -x` |

### Soak

`e2e/soak.sh run <scenario> <runs-per-mode> <binary> [mode...]` alternates modes (default `tab esc`) through `vm.sh`. It holds the lock for at most 10 runs or 12 minutes per slot, then releases it for 90 seconds so other users get the VM. Passing runs keep only their logs and window crops. Failing runs keep everything. It writes `target/e2e/soak/<scenario>-<timestamp>/runs.tsv` and `SUMMARY.md` with the pass rate, click → ghost and Tab → result p50/p90, and failures grouped by first failing check. `e2e/soak.sh summary <dir>` rebuilds the summary. [SOAK.md](SOAK.md) has the latest results.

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
