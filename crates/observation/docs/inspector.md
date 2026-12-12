# Live event inspector

- Standalone developer tool: one Rust process uses `MacosCapture`, serves built React + Mantine assets and streams normalized `Observation` JSON over server-sent events. No desktop, agent, or model is involved.
- Build the frontend with a compatible Node.js version (22.12+ on the Node 22 line): `npm --prefix crates/observation/inspector ci && npm --prefix crates/observation/inspector run build`.
- Run `cargo run --locked -p carry-observation --bin observation-inspector` and open the printed `127.0.0.1` address. Capture starts on the first stream connection. Stop with Ctrl-C.
- Add `--port N` to change the default port (8787); `--assets DIRECTORY` serves a different built frontend. Add `--request-permission` to initiate the Accessibility prompt on first connection. After granting access, restart the inspector.
- Add `--purchase-selections` to opt into the Numbers → Finder diagnostic mode. One capture samples the named fictional demo windows and feeds the same observations to the trigger and inspector; the inspector does not run the proposed action. Omit the flag for the standard inspector.
- Add `--profiles PATH` to opt into purchase mode with a local [version 1 profile set](request-profiles.md) instead of the bundled one. Startup reads and validates the file before serving; invalid files stop startup with the path and reason. Native capture and matching share that startup snapshot. Restart after edits; no rebuild or hot reload.
- The page supports iframes. If the iframe is sandboxed, it must allow scripts and preserve the inspector's origin.
- **Privacy:** Ordinary editable text can appear in the UI and copied JSON. Use fictional data. The server binds to loopback, checks Host, rejects cross-origin stream requests, and does not save observations. Do not expose it through a proxy or port forward.

## Stream behavior

- Rust reads capture independently of browser speed. A bounded broadcast queue reports gaps to lagging clients; new connections receive current capture status and future events, not history.
- The browser retains the latest 250 observations in delivery order. Pause freezes the visible snapshot while new events accumulate; Clear removes both without stopping capture. Filters and selection are browser-local.
- In purchase mode the server attaches a match or changed hold reason to its observation before broadcasting. The Overview lists clickable evidence IDs; opening an event clears filters only if they hide it. Unbuffered evidence IDs remain readable. JSON and Copy still show only the original observation.
- Disconnect preserves the buffer. Reconnect starts a new subscription and warns that events may be missing. A failed native helper leaves the UI available; restart the inspector to restart capture.

## Verify a profile edit without rebuilding

1. From the repository root, build once: `cargo build --locked -p carry-observation --bin observation-inspector`. Build the frontend as above.
2. Copy [the bundled profile](../profiles/purchase.v1.json) to `profiles.json` in a scratch directory. Copy the fictional Numbers CSV to `Carry Renamed Requests.csv` and open that copy in Numbers. Keep the Finder folder name unchanged.
3. Run `target/debug/observation-inspector --profiles PATH`, pointing `PATH` at the copy. Open the printed URL and try the match below. The renamed Numbers window is not recognized, so there is no trigger.
4. Stop the inspector. In `numbers.window_titles`, replace the original titles with `Carry Renamed Requests` and `Carry Renamed Requests.csv`. Restart the same binary and repeat the match. The Numbers selection should now show `P-104` and the Finder trigger should link to that Numbers event.

## Verify

- [Rust scenarios](../tests/inspector_scenarios.rs) exercise normalized fixtures at the SSE/HTTP boundary. [Browser scenarios](../inspector/tests/inspector.spec.ts) run the built UI against controlled SSE messages.
- Live check on macOS: open the inspector, switch between apps with fictional content, and look for `app_activated`. With Accessibility granted, focus a window and ordinary field; inspect their payloads. Pause, switch apps, resume, then confirm the newly captured events appear without changing the existing selection.
- For purchase mode, open the fictional Numbers CSV and Finder folder from the [purchase setup](purchase-trigger.md#live-check) and use Finder List view. Run `cargo run --locked -p carry-observation --bin observation-inspector -- --purchase-selections` and open its printed URL.
- **Match:** leave `P-105.txt` selected in Finder. Select Numbers A2 (`P-104`), switch directly to Finder, wait a second, then select `P-104.txt`. Expect one trigger badge on the Finder selection; open its Numbers evidence ID to inspect the request.
- **Mismatch:** leave `P-104.txt` selected in Finder. Select a different Numbers cell, then A2 again. Switch directly to Finder, wait a second, then select `P-105.txt`. Expect an ID mismatch hold on that Finder selection and no new trigger.
