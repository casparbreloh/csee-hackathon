# Carry trace

- The macOS live host owns one [collector](src/lib.rs). Producers append typed facts to its bounded ring without waiting for readers, disk, or telemetry. Each subscriber has an independent cursor. A busy producer yields a collector gap; a slow subscriber gets a retention gap scoped to its own cursor. For a retention gap, the sequence is the last unavailable sequence, not a new event ID.
- [LiveSource](../observation/src/live_source/source.rs) reports pending workflow inputs, then assigns an attempt and records the match before queuing it. The [learner](../agent/src/live/learning_trace.rs) reports demonstration progress and starts an attempt when a new item fits a learned pattern. Watch updates and clears have no attempt ID. After a match, input roles and known observation IDs link to that attempt. Learned inputs without an observation ID do not get a substitute ID.
- The collector adds a run ID, sequence, monotonic elapsed time and emitter (`observation`, `agent`, `desktop` or `collector`). The emitter is independent of the proposal source and required in trace version 2; use `jq` to inspect older recordings.
- [Agent](../agent/src/live.rs) records preparation, holds, drops and readiness. [Desktop](../desktop/src/macos/shell/live.rs) records presentation after drawing and records the actual input or exit. The [executor](../agent/src/execute.rs) reports adapter results by effect index, including repeated read-backs. The final execution result is emitted only after the executor finishes its read-backs. Passed writes alone are not verified effects.
- Only IDs, configuration names and typed outcomes are in the default trace. The local Agent trace ID is the same ID the existing opt-in, redacted [Langfuse exporter](../agent/src/langfuse.rs) uses when it exports a trace. A local ID does not imply export. The exporter still owns scores and timings. No new trace payload is sent to Langfuse.

## Inspect or record

Enable the loopback Inspector stream and/or a local recording on the configured live shell:

```sh
CARRY_TRACE_INSPECTOR_PORT=8787 CARRY_TRACE_RECORDING=carry.ndjson \
  cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/purchase.json
curl -N http://127.0.0.1:8787/api/carry-trace
```

- Open `http://127.0.0.1:8787/` for the [Carry Trace view](../observation/docs/inspector.md#inspect-a-carry-run), or use the SSE endpoint above without browser assets. The live Inspector uses the host collector for **Carry Trace** and Carry’s normalized capture for **Events**. Open a trace evidence ID to inspect the corresponding buffered observation. No second capture starts. After Carry quits, open the recording in the browser or start `cargo run --locked -p carry-observation --bin observation-inspector -- --carry-trace carry.ndjson`.
- The recording path must be new. A single background writer appends a versioned header, ordered events and a completion marker on normal Quit. An interrupted or failed capture may leave a readable prefix. Use only a complete, gap-free trace as evidence for a clean run; completeness does not make it replayable.
- For Propel, run `cargo run --locked -p carry-trace --bin carry-trace-ocel -- carry.ndjson > carry.ocel.json` and import the JSON. Events link to run, attempt and observation objects. The run carries completion and loss flags; incomplete files are for inspection, not scoring.
- Use `CARRY_REPLAY_INPUTS=inputs.ndjson` with recording to save observations, Agent’s ordered Desk reads, and each completed decision call’s input context, matcher and output in a separate file with the same run ID. Decision checkpoints carry the attempt and Agent trace IDs. [Live E2E](../../e2e/README.md#inspect-a-live-loop-run) enables this automatically. **Inputs can contain private app content**, including cell values and filenames. The Inspector can open the file locally to look up observations by ID; it does not serve or upload it. Inputs are not exported to Propel or Langfuse. Secure Desk field values are omitted. Missing completion or a nonzero loss count makes the input sidecar unsuitable for clean replay.
- Keep expected outcomes in independently authored fixtures, never in the captured inputs. The input sidecar is diagnostic material; there is no generic native replay runner for it. The [fictional offline scenarios](../agent/tests/live_loop.rs) replay signal prefixes against a deterministic Desk and assert Tab, Esc, stale Tab, and match-before-presentation separately.
