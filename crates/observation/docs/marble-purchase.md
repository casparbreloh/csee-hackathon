# Replay a historical Marble purchase rollout

- Source: Marble's synthetic [P-104 sample](https://github.com/marble-company/make-it-hackathon/blob/9b7ddf17550e935319b2ebff24adb14b7159fd0a/data/purchase-routing/rollouts/P-104.json), pinned as a [local import fixture](../tests/fixtures/marble_purchase/P-104.json).
- The standalone Observation importer reads one local synthetic `purchase-routing` v1 rollout from stdin. It validates the whole input before writing anything to stdout; malformed input exits nonzero. No network or model calls.

From the repository root:

```sh
sample=crates/observation/tests/fixtures/marble_purchase/P-104.json
cargo run --locked --offline -p carry-observation --bin import-marble-purchase -- replay 1400 < "$sample" > replay.json
cargo run --locked --offline -p carry-observation --bin import-marble-purchase -- evaluation < "$sample" > evaluation.json
```

- Give replay consumers **only `replay.json`**. It contains Marble source metadata and the events through the inclusive cutoff, in original order with their original relative timestamps. At 1400 ms it contains the budget and vendor checks, but no routing or verification events.
- Keep `evaluation.json` and the raw rollout with the evaluator. The evaluation output contains only the expected receipt and operator feedback. The Marble output is not normalized Observation NDJSON and does not run a decision or action. For a runnable decision replay, use the [Carry purchase trigger fixture](purchase-trigger.md#offline-replay).
- [Offline integration scenarios](../tests/marble_purchase_scenarios.rs) check event fidelity, label and future-event isolation, and rejection of malformed input.
