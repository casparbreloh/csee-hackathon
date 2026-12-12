# Carry trace

- The macOS live host owns one [collector](src/lib.rs). Producers append typed facts to its bounded ring without waiting for readers, disk, or telemetry. Each subscriber has an independent cursor. A busy producer yields a collector gap; a slow subscriber gets a retention gap scoped to its own cursor. For a retention gap, the sequence is the last unavailable sequence, not a new event ID.
- [LiveSource](../observation/src/live_source/source.rs) assigns an attempt and records the match before queuing it. All facts for that attempt retain the session, triggering observation and evidence IDs. The collector adds a run ID, sequence and monotonic elapsed time. Each event also names its emitter (`observation`, `agent`, `desktop` or `collector`), independently of the proposal source. This field is required in trace version 2; use `jq` to inspect older recordings. The configured workflow path is wired; live learned candidates are not wired.
- [Agent](../agent/src/live.rs) records preparation, holds, drops and readiness. [Desktop](../desktop/src/macos/shell/live.rs) records presentation after drawing and records the actual input or exit. The [executor](../agent/src/execute.rs) reports adapter results by effect index, including repeated read-backs. Passed writes alone are not verified effects.
- Only IDs, configuration names and typed outcomes are in the default trace. The local Agent trace ID is the same ID the existing opt-in, redacted [Langfuse exporter](../agent/src/langfuse.rs) uses when it exports a trace. A local ID does not imply export. The exporter still owns scores and timings. No new trace payload is sent to Langfuse.

## Inspect or record

Enable the loopback Inspector stream and/or a local recording on the configured live shell:

```sh
CARRY_TRACE_INSPECTOR_PORT=8787 CARRY_TRACE_RECORDING=carry.ndjson \
  cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/purchase.json
curl -N http://127.0.0.1:8787/api/carry-trace
```

- The Inspector API subscribes to the host collector, not a second capture. The existing browser timeline is unchanged. For a saved recording, run `cargo run --locked -p carry-observation --bin observation-inspector -- --carry-trace carry.ndjson` and use the same endpoint.
- The recording path must be new. A single background writer appends a versioned header, ordered events and a completion marker on normal Quit. An interrupted or failed capture may leave a readable prefix. Use only a complete, gap-free trace as evidence for a clean run; completeness does not make it replayable.
- For Propel, run `cargo run --locked -p carry-trace --bin carry-trace-ocel -- carry.ndjson > carry.ocel.json` and import the JSON. Events link to run, attempt and observation objects. The run carries completion and loss flags; incomplete files are for inspection, not scoring.
- Use `CARRY_REPLAY_INPUTS=inputs.ndjson` with recording to save observations, Agent’s ordered Desk reads, and each completed decision call’s input context, matcher and output in a separate file with the same run ID. Decision checkpoints carry the attempt and Agent trace IDs. [Live E2E](../../e2e/README.md#inspect-a-live-loop-run) enables this automatically. **Inputs can contain private app content**, including cell values and filenames. This file is not served by the Inspector or exported to Propel or Langfuse. Secure Desk field values are omitted. Missing completion or a nonzero loss count makes the input sidecar unsuitable for clean replay.
- Keep expected outcomes in independently authored fixtures, never in the captured inputs. The input sidecar is diagnostic material; there is no generic native replay runner for it. The [fictional offline scenarios](../agent/tests/live_loop.rs) replay signal prefixes against a deterministic Desk and assert Tab, Esc, stale Tab, and match-before-presentation separately.
