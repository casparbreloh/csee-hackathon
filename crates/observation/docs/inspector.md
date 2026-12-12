# Live event inspector

- Standalone developer tool: one Rust process uses `MacosCapture`, serves built React + Mantine assets and streams normalized `Observation` JSON over server-sent events. No desktop, agent, or model is involved.
- Build the frontend with a compatible Node.js version (22.12+ on the Node 22 line): `npm --prefix crates/observation/inspector ci && npm --prefix crates/observation/inspector run build`.
- Run `cargo run --locked -p carry-observation --bin observation-inspector` and open the printed `127.0.0.1` address. Capture starts on the first stream connection. Stop with Ctrl-C.
- Add `--port N` to change the default port (8787); `--assets DIRECTORY` serves a different built frontend. Add `--request-permission` to initiate the Accessibility prompt on first connection. After granting access, restart the inspector.
- Add `--purchase-selections` to opt into the Numbers → Finder diagnostic mode. One capture samples the named fictional demo windows and feeds the same observations to the trigger and inspector; the inspector does not run the proposed action. Omit the flag for the standard inspector.
- The page supports iframes. If the iframe is sandboxed, it must allow scripts and preserve the inspector's origin.
- **Privacy:** Ordinary editable text can appear in the UI and copied JSON. Use fictional data. The server binds to loopback, checks Host, rejects cross-origin stream requests, and does not write observations to disk. Do not expose it through a proxy or port forward.

## Stream behavior

- Rust reads capture independently of browser speed. A bounded broadcast queue reports gaps to lagging clients; new connections receive current capture status and future events, not history.
- The browser retains the latest 250 observations in delivery order. Pause freezes the visible snapshot while new events accumulate; Clear removes both without stopping capture. Filters and selection are browser-local.
- In purchase mode the server attaches a match or changed hold reason to its observation before broadcasting. The Overview lists clickable evidence IDs; opening an event clears filters only if they hide it. Unbuffered evidence IDs remain readable. JSON and Copy still show only the original observation.
- Disconnect preserves the buffer. Reconnect starts a new subscription and warns that events may be missing. A failed native helper leaves the UI available; restart the inspector to restart capture.

## Record and replay

- In purchase mode, click **Record**, demonstrate the handoff, then click **Stop** and **Download**. Nothing is written or uploaded automatically. Reloading or starting another recording discards the in-memory take.
- Recording follows the same stream in delivery order, independent of filters, Pause, Clear and the 250-event timeline. Stop freezes the take. A gap, disconnect, capture failure or limit (4,096 observations or 4 MiB including context) invalidates an active take and disables Download.
- The NDJSON contains only observations received between Record and Stop, with their original IDs. Purchase recordings that start midstream include a versioned `purchase_replay_context` first line with the trigger's current permission, active app, pending request, Finder baseline and stream position. It does not include earlier timeline rows. Standard-mode downloads contain observations only.

From the repository root, replay a downloaded purchase recording without opening Numbers or Finder:

```sh
cargo run --quiet --locked --offline -p carry-observation --example purchase_trigger < ~/Downloads/carry-session.ndjson
```

With the default workflow, compare the emitted `evidence_event_ids` to the trigger in the inspector.

## Verify

- [Rust scenarios](../tests/inspector_scenarios.rs) exercise normalized fixtures at the SSE/HTTP boundary. [Browser scenarios](../inspector/tests/inspector.spec.ts) run the built UI against controlled SSE messages.
- Live check on macOS: open the inspector, switch between apps with fictional content, and look for `app_activated`. With Accessibility granted, focus a window and ordinary field; inspect their payloads. Pause, switch apps, resume, then confirm the newly captured events appear without changing the existing selection.
- For purchase mode, open the fictional Numbers CSV and Finder folder from the [purchase setup](purchase-trigger.md#live-check) and use Finder List view. Run `cargo run --locked -p carry-observation --bin observation-inspector -- --purchase-selections` and open its printed URL.
- **Match:** leave `P-105.txt` selected in Finder. Select Numbers A2 (`P-104`), switch directly to Finder, wait a second, then select `P-104.txt`. Expect one trigger badge on the Finder selection; open its Numbers evidence ID to inspect the request. Repeat with Record active, then Stop, Download and replay. Expect the same request, filename and both evidence IDs.
- **Mismatch:** leave `P-104.txt` selected in Finder. Select a different Numbers cell, then A2 again. Switch directly to Finder, wait a second, then select `P-105.txt`. Expect an ID mismatch hold on that Finder selection and no new trigger.
