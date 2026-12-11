# Live event inspector

- Standalone developer tool: one Rust process uses `MacosCapture`, serves built React + Mantine assets and streams normalized `Observation` JSON over server-sent events. No desktop, agent, or model is involved.
- Build the frontend with a compatible Node.js version (22.12+ on the Node 22 line): `npm --prefix crates/observation/inspector ci && npm --prefix crates/observation/inspector run build`.
- Run `cargo run --locked -p carry-observation --bin observation-inspector` and open the printed `127.0.0.1` address. Capture starts on the first stream connection. Stop with Ctrl-C.
- Add `--port N` to change the default port (8787); `--assets DIRECTORY` serves a different built frontend. Add `--request-permission` to initiate the Accessibility prompt on first connection. After granting access, restart the inspector.
- The page supports iframes. If the iframe is sandboxed, it must allow scripts and preserve the inspector's origin.
- **Privacy:** Ordinary editable text can appear in the UI and copied JSON. Use fictional data. The server binds to loopback, checks Host, rejects cross-origin stream requests, and does not save observations. Do not expose it through a proxy or port forward.

## Stream behavior

- Rust reads capture independently of browser speed. A bounded broadcast queue reports gaps to lagging clients; new connections receive current capture status and future events, not history.
- The browser retains the latest 250 observations in delivery order. Pause freezes the visible snapshot while new events accumulate; Clear removes both without stopping capture. Filters and selection are browser-local.
- Disconnect preserves the buffer. Reconnect starts a new subscription and warns that events may be missing. A failed native helper leaves the UI available; restart the inspector to restart capture.

## Verify

- [Rust scenarios](../tests/inspector_scenarios.rs) exercise normalized fixtures at the SSE/HTTP boundary. [Browser scenarios](../inspector/tests/inspector.spec.ts) run the built UI against controlled SSE messages.
- Live check on macOS: open the inspector, switch between apps with fictional content, and look for `app_activated`. With Accessibility granted, focus a window and ordinary field; inspect their payloads. Pause, switch apps, resume, then confirm the newly captured events appear without changing the existing selection.
