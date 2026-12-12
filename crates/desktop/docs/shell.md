# Menu-bar shell

`carry-desktop --shell <scenario.json | folder>...` runs Carry as a long-running menu-bar app. It watches for offers, shows each one with the same ghost, keys and shared executor as `--offer`, and then goes back to watching. It doesn't exit after Tab, Esc or expiry.

```sh
cargo run --locked -p carry-desktop -- --shell \
    crates/agent/tests/fixtures/numbers-orders.json \
    crates/agent/tests/fixtures/textedit-reminder.json
```

## Status item

A template SF Symbol shows the state at a glance. Its accessibility description reads `Carry: <state>`.

| State | Symbol | Meaning |
| --- | --- | --- |
| watching | `sparkle` | Polling the watch source |
| offer showing | `arrow.right.to.line` | A ghost is up, waiting for Tab or Esc |
| paused | `pause.circle` | Nothing is polled or offered |
| needs permission | `lock.trianglebadge.exclamationmark` | Accessibility is missing, so nothing is offered |
| error | `exclamationmark.triangle` | The last poll or offer failed. The next healthy poll clears it. |

The menu shows the state line, **Carry active** (a check mark when on; off pauses everything), **Pause for 1 hour** (only while active), **Draw mode** (see [the island](island.md)), **Recent** (the last 5 receipts, newest first, each with the receipt title, the app's change summary and a relative time; its submenu lists every receipt line, or the title when there are none), **Cursor colour** (six presets with a colour dot and a check mark on the active one; see [the marker](marker.md)), **Run in background…** (see [Run in background](background.md)), **Permissions…** and **Quit Carry** (⌘Q). While a background job runs, the menu shows `Background · step 4/12`. When it is ready, the menu shows **N changes ready · ⇥ tab** and **Discard background result**.

**Turning Carry active on looks again.** Turning it on, by hand or when the hour runs out, re-arms the watch source, so an offer that is still due shows again, even one dismissed before the pause. While paused, the source isn't polled at all.

## Island

The shell also runs the [Carry island](island.md) under the notch: tap right ⌥ to open the chat, hold it to talk. While Carry is inactive, explicit requests still go through; workflows and learned routines don't.

## Permissions

The window checks each permission without prompting: `AXIsProcessTrusted`, `CGPreflightScreenCaptureAccess`, and `AEDeterminePermissionToAutomateTarget` with askUserIfNeeded = false for System Events, Numbers, Finder and TextEdit. An Automation check reports **Not asked yet** (-1744) or **Open the app to check** (-600, the app isn't running) instead of guessing. **Open Settings** opens the matching `x-apple.systempreferences:` privacy pane. While the window is open, it re-checks every 2 s.

## Watch source seam

Everything that decides that an offer is due sits behind `shell::Watch` in [`src/macos/shell/mod.rs`](../src/macos/shell/mod.rs):

```text
due()   -> Option<Due>      polled about every 0.8 s while watching
rearm()                     after Resume, so a still-due offer fires again
pause()                     on Pause and Pause for 1 hour (default: nothing)
note() -> Option<String>    progress for the state line (default: none)
offer(Due) -> Option<Settled>   present it; Some(receipt) after Tab
```

The current source, [`src/macos/shell/source.rs`](../src/macos/shell/source.rs), watches the scenarios given on the command line. A scenario is due when its app is frontmost, its first in-place change is still current (the adapter's `current` read matches the `before` values) and the change can be placed on screen. Each appearance fires once: `carry_desktop::shell::Trigger` waits for the scenario to stop being due before it fires again.

`--shell --live <config.json>` uses the [live loop](live-loop.md) source in [`src/macos/shell/live.rs`](../src/macos/shell/live.rs) instead: observation's `LiveSource` plus Agent's coordinator. Pause stops capture there, and the state line shows workflow progress. The shell, menu and state are the same for both sources.

## State

`carry_desktop::shell` holds the platform-independent state: the status, an indefinite or timed pause on an injected clock, Recent capped at 5, relative times and the edge trigger. The scenarios are in [`tests/shell.rs`](../tests/shell.rs). The live check is [`e2e/shell.sh`](../../../e2e/shell.sh).
