# Live event inspector

- Launch Carry with no arguments to use **Events** and **Carry Trace** live in one Inspector. For an explicit live config, enable it with `CARRY_TRACE_INSPECTOR_PORT`. Switch tabs to see the same capture from two perspectives. Build comparisons belong to the evaluator.

- Standalone developer tool: one Rust process uses `MacosCapture`, serves built React + Mantine assets and streams normalized `Observation` JSON over server-sent events. Capture does not invoke Desktop, Agent, or a model.
- Build the frontend with a compatible Node.js version (22.12+ on the Node 22 line): `npm --prefix crates/observation/inspector ci && npm --prefix crates/observation/inspector run build`.
- Run `cargo run --locked -p carry-observation --bin observation-inspector` and open the printed `127.0.0.1` address. Capture starts on the first stream connection. Stop with Ctrl-C.
- Add `--port N` to change the default port (8787); `--assets DIRECTORY` serves a different built frontend. Add `--request-permission` to initiate the Accessibility prompt on first connection. After granting access, restart the inspector.
- Add `--purchase-selections` to opt into the Numbers → Finder diagnostic mode. One capture samples the named fictional demo windows and feeds the same observations to the trigger and Inspector. The workflow sidebar starts watching automatically. A bound Numbers selection starts a run; a new matching Finder selection yields a candidate. The Inspector does not run the proposed action. Omit the flag for the standard inspector.
- Add `--profiles PATH` to opt into purchase mode with a local [version 1 profile set](request-profiles.md) instead of the bundled one. Startup reads and validates the file before serving; invalid files stop startup with the path and reason. Native capture and matching share that startup snapshot. Restart after edits; no rebuild or hot reload.
- The page supports iframes. If the iframe is sandboxed, it must allow scripts and preserve the inspector's origin.
- **Privacy:** Ordinary editable text can appear in the UI and copied JSON. Use fictional data. The server binds to loopback, checks Host, rejects cross-origin stream requests, and does not write observations to disk. Do not expose it through a proxy or port forward.

## Inspect a Carry run

- **Live:** Build the Inspector frontend as above, then [launch Carry](../../desktop/docs/live-loop.md). Open the loopback URL printed by Carry. **Events** reads the normalized observations from Carry’s capture; **Carry Trace** reads the host collector. Both stay subscribed when you switch tabs. Evidence IDs are clickable while their observations are in the Events buffer.
- **Saved:** In Carry Trace, choose **Open recording** and select `carry.ndjson`. Or start `observation-inspector --carry-trace PATH` and open its loopback URL after Carry has quit. The same timeline is used in both modes. A header-only recording says **No attempts recorded**; missing completion and trace gaps get separate warnings.
- **Watching** lists concurrent workflow bindings and learned patterns with their next required input. It is not a list of attempts. Open a row for its detector inputs; open an attempt for its recorded path from match through suggestion, response and verification. Newest attempts appear first; events within each attempt remain chronological. Scroll inside the timeline to review earlier attempts. Rows show the emitter and time elapsed since the run began. Dashed graph stages are not recorded, not necessarily failed; **Verified** requires a recorded execution result after the final read-backs succeed for every promised effect. Recordings without that result still show the individual read-backs.
- **Open inputs** accepts a local `inputs.ndjson` from the same run. Click a resolved evidence ID or use **Browse inputs** to inspect captured observations even when no attempt started. Desk reads and model decision checkpoints are not displayed. Files are read in the browser, are not uploaded, and are limited to 32 MiB each. Use fictional data; input recordings may include private app content.
- The served stream keeps the latest 8,192 events in the browser and warns when history is lost. After trace disconnection, the received timeline remains available but does not update. Reload the page to reconnect. Standalone Events can still be run separately without Carry; its observations are not evidence for the live Carry run.

## Stream behavior

- Rust reads capture independently of browser speed. A bounded broadcast queue reports gaps to lagging clients; new connections receive current capture status and future events, not history.
- The browser retains the latest 250 observations in delivery order. Pause freezes the visible snapshot while new events accumulate; Clear removes both without stopping capture. Filters and selection are browser-local.
- In purchase mode the server attaches a match or changed hold reason to its observation before broadcasting. The Overview lists clickable evidence IDs; opening an event clears filters only if they hide it. Unbuffered evidence IDs remain readable. JSON and Copy still show only the original observation.
- Disconnect preserves the buffer. Reconnect starts a new subscription and warns that events may be missing. The server restores the latest purchase workflow state, but does not restore unbuffered observations. A failed native helper leaves the UI available; restart the inspector to restart capture.

## Watch a named-signal workflow

- From the repository root, after building the frontend:

  ```sh
  fixture=crates/observation/tests/fixtures/workflows/ambiguous-archive
  cargo run --locked -p carry-observation --bin observation-inspector -- \
    --signals "$fixture.ndjson" \
    --workflow crates/observation/workflows/ambiguous-archive.json \
    --decision-record "$fixture.record.json" --replay-interval-ms 2000
  ```

- Replay runs through the [live source](live-source.md) `Watch`, so the sidebar shows the same progress a desktop consumer receives.
- Open the printed address to watch the replay or inspect its latest timeline. Replay starts once per process, independently of browser connections. The interval paces frames, not model calls. Restart to replay again; reload does not rerun it.
- Reconnect receives the current snapshot and subsequent updates. The sidebar retains up to 24 transitions from the current run. Pause freezes the browser view; it does not pause replay.
- Named signals are not native capture events, so the event table stays empty. Chevrons show the rule, step, branch and evidence IDs, not named-signal values, raw model replies or prompts. In purchase capture, evidence links open available event rows.
- Recorded decisions are offline. Replace `--decision-record PATH` with `--live-decisions` only to make an explicit model run using the [shared model settings](../../../README.md#shared-model-settings). Use fictional data. The sidebar stops at a candidate or hold; there is no Agent or Desktop execution.

## Record and replay

- In purchase mode, click **Record**, demonstrate the handoff, then click **Stop** and **Download**. Nothing is written or uploaded automatically. Reloading or starting another recording discards the in-memory take.
- Recording follows the same stream in delivery order, independent of filters, Pause, Clear and the 250-event timeline. Stop freezes the take. A gap, disconnect, capture failure or limit (4,096 observations or 4 MiB including context) invalidates an active take and disables Download.
- The NDJSON contains only observations received between Record and Stop, with their original IDs. Purchase recordings begin with a versioned `purchase_replay_context` line containing the startup profiles and the trigger state at Record (permission, active app, pending request, Finder baseline, and stream position). Replay uses the embedded profile even if the original profile file was edited or removed. The download does not include earlier timeline rows. Standard-mode downloads contain observations only.

From the repository root, replay a downloaded purchase recording without opening Numbers or Finder:

```sh
cargo run --quiet --locked --offline -p carry-observation --example purchase_trigger < ~/Downloads/carry-session.ndjson
```

With the default workflow, compare the emitted `evidence_event_ids` to the trigger in the inspector.

## Verify a profile edit without rebuilding

1. From the repository root, build once: `cargo build --locked -p carry-observation --bin observation-inspector`. Build the frontend as above.
2. Copy [the bundled profile](../profiles/purchase.v1.json) to `profiles.json` in a scratch directory. Copy the fictional Numbers CSV to `Carry Renamed Requests.csv` and open that copy in Numbers. Keep the Finder folder name unchanged.
3. Run `target/debug/observation-inspector --profiles PATH`, pointing `PATH` at the copy. Open the printed URL and try the match below. The renamed Numbers window is not recognized, so there is no trigger.
4. Stop the inspector. In `numbers.window_titles`, replace the original titles with `Carry Renamed Requests` and `Carry Renamed Requests.csv`. Restart the same binary and repeat the match. The Numbers selection should now show `P-104` and the Finder trigger should link to that Numbers event.

## Verify

- [Rust scenarios](../tests/inspector_scenarios.rs) exercise normalized fixtures at the SSE/HTTP boundary. [Browser scenarios](../inspector/tests/inspector.spec.ts) run the built UI against controlled SSE messages.
- Live check on macOS: open the inspector, switch between apps with fictional content, and look for `app_activated`. With Accessibility granted, focus a window and ordinary field; inspect their payloads. Pause, switch apps, resume, then confirm the newly captured events appear without changing the existing selection.
- For purchase mode, open the fictional Numbers CSV and Finder folder from the [purchase setup](purchase-trigger.md#live-check) and use Finder List view. Run `cargo run --locked -p carry-observation --bin observation-inspector -- --purchase-selections` and open its printed URL.
- **Match:** leave `P-105.txt` selected in Finder. Select Numbers A2 (`P-104`), switch directly to Finder, wait a second, then select `P-104.txt`. Expect one trigger badge on the Finder selection; open its Numbers evidence ID to inspect the request. Repeat with Record active, then Stop, Download and replay. Expect the same request, filename and both evidence IDs.
- **Mismatch:** leave `P-104.txt` selected in Finder. Select a different Numbers cell, then A2 again. Switch directly to Finder, wait a second, then select `P-105.txt`. Expect an ID mismatch hold on that Finder selection and no new trigger.
