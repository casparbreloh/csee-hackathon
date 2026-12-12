# Event workflows

- The Observation engine reads versioned JSON and runs one workflow over one ordered observation stream. The [live source](live-source.md) runs several workflows over one capture or replay. The engine does not look at app names, read Accessibility, or perform actions. A workflow with an explicit `decide` gate may use an opt-in model provider.
- The [Mail → Numbers](../workflows/mail-numbers.json) and [Numbers → Finder](../workflows/numbers-finder.json) adapters still own profile extraction, permission and foreground checks, and Finder's new-selection baseline. They use the same engine as named-signal replay. Named-signal producers are responsible for supplying eligible signals; replay does not reapply native guards.

## Config v1

- Set `schema_version` to `1`, give the workflow a nonempty `workflow_id` and a positive `workflow_version`. The loader rejects unknown fields, unsupported operations, and invalid step order before consuming input.
- Optional `labels` supply a display `title`, `waiting` and `checking` labels keyed by signal, and `branches` keyed by branch name. These labels affect only the [Inspector timeline](inspector.md#watch-a-named-signal-workflow).
- Steps are `wait` (by signal name), `bind_item_id` (nonblank string), `expire` (positive `window_ms`), zero or more `wait` / `branch` or `wait` / [`decide`](decision-step.md) pairs, then `wait`, `match_item_id`, and `emit`. Wait names must be distinct.
- A branch compares the waited-for value with a typed `equals` literal. It follows `on_match` or `otherwise` (each `continue` or `hold`). A hold waits for new evidence at the same step; null always holds. An item ID mismatch also waits. A new bind signal replaces the binding, and a null or non-string bind clears it.
- Set `interleaved: true` for a workflow with no intermediate gates to keep up to 32 pending item IDs instead of one. A new bind replaces only the entry for that ID; overflow drops the oldest binding. Each ID keeps its own deadline, and a match consumes only that ID. A null or invalid bind still clears all pending evidence. See [interleaved Mail → Numbers](../workflows/mail-numbers-interleaved.json). The direct Mail and purchase adapter examples do not support this option; use `live_source` or named-signal replay.
- A match consumes the binding and emits the existing [candidate](purchase-trigger.md#in-process-candidate-handoff) with the original bind and match evidence IDs, config identity/version, and the original inclusive deadline. Branch inputs qualify the candidate but do not replace either evidence ID.

## Signal frames

- Supply one frame per observation, including events with no signals. `event` carries `schema_version`, `session_id`, `sequence`, `event_id`, and `observed_at_ms`. Sequences start at 1 per session.
- Frames use the same `NamedSignal` type as app profile extraction: `name`, `value` (string, signed 64-bit integer, boolean, or null), `source_app` (Observation `AppIdentity`), `observation_id`, and `observed_at_ms`. Signal names must be unique in the frame and provenance must match the enclosing event. Distinct names from the same observation can bind and branch in config order. The binding and final match must come from distinct observations.
- Session changes, unsupported event versions, gaps, and repeated or out-of-order events clear pending evidence. A forward jump can start a fresh binding; older frames and reused event IDs are not evaluated. Event-ID deduplication retains IDs only for the current session. Treat a replacement replay as a fresh engine.

## Replay offline

Build once from the repository root, then use the same executable for each workflow:

```sh
cargo build --locked --offline -p carry-observation --example purchase_trigger
replay=target/debug/examples/purchase_trigger
workflows=crates/observation/workflows
traces=crates/observation/tests/fixtures/workflows
"$replay" --signals --workflow "$workflows/mail-numbers.json" < "$traces/handoffs.ndjson"
"$replay" --signals --workflow "$workflows/numbers-finder.json" < "$traces/handoffs.ndjson"
"$replay" --signals --workflow "$workflows/staged-archive.json" < "$traces/staged-archive.ndjson"
```

- Each command emits one JSON candidate for `P-104`, with its own pair of original evidence IDs.
- The [third workflow](../workflows/staged-archive.json) binds a Reminders item, waits for its readiness flag, and matches an Archive item. Copy its JSON and change the branch's `equals` from `true` to `false`; pass the copy to the same executable with the same trace. It emits nothing.
- Without `--signals`, the purchase example reads raw Observation NDJSON and prints the original purchase decision JSON. It also accepts [inspector recordings](inspector.md#record-and-replay), restoring the cursor and pending Numbers evidence from the recording header. Use the [purchase replay guide](purchase-trigger.md#editable-workflow-replay) to verify native guards offline.
