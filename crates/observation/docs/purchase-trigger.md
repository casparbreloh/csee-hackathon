# Numbers → Finder purchase trigger

- Observation emits one decision when a Numbers request is followed directly by a new matching Finder selection within 30 seconds. The first readable selection in Finder establishes the baseline without triggering. The decision gives both observation IDs; it does not call the agent, edit the sheet or move the file.
- Finder selections are `empty` (Accessibility confirms zero selected rows), `selected` (one identified file), or `unknown` (unavailable, ambiguous, or unsupported). Unknown clears the baseline; the next readable selection only establishes a new one.
- The opt-in capture mode samples only the named demo windows every 250 ms, without tracking global keys or ordinary editable field values. It reads a single text selection from the English Numbers selection summary and a single selected row's filename from Finder List view. Unknown layouts yield no selection. Pause briefly after selecting so the sampler can observe it.
- Replay fixtures are trimmed and de-identified versions of the live sequences. Run `cargo test --locked -p carry-observation --test purchase_trigger_scenarios`.

## Offline replay

From the repository root, replay the same fictional purchase before and after the matching Finder selection:

```sh
fixture=crates/observation/tests/fixtures/purchase/match.ndjson
printf 'Before the match (through 1400 ms):\n'
head -n 5 "$fixture" | cargo run --quiet --locked --offline -p carry-observation --example purchase_trigger
printf 'After the match (through 1500 ms):\n'
cargo run --quiet --locked --offline -p carry-observation --example purchase_trigger < "$fixture"
```

- Before the match: no decision is printed. Numbers shows `P-104`, but Finder has only selected `P-105.txt`.
- After the match: exactly one decision names `P-104`, `P-104.txt`, and the two selection events (`purchase-match:3` and `purchase-match:6`). Nothing is edited or moved.
- This command reads normalized Observation NDJSON or a [purchase recording from the inspector](inspector.md#record-and-replay), not the standalone Marble import output. No apps, permissions, model calls, or network access are needed with cached build dependencies.

## Editable workflow replay

- Pass `--workflow <path.json>` to load a workflow at startup, before reading stdin. Without the flag, the built-in 30-second rule is unchanged.
- The [sample workflow](../workflows/numbers-finder.json) uses the [versioned step format](event-workflows.md#config-v1), binding `numbers.request_id` and matching `finder.request_id`. Set the positive `window_ms` on its `expire` step; the deadline is inclusive. The raw-observation adapter requires those two signals in that order. Invalid files fail with the path and an error before replay.
- [Request profiles](request-profiles.md) still extract the IDs. The workflow file does not change window selectors, the Finder baseline check, or how evidence IDs are reported.

From the repository root, build once and prepare a copy of the replay fixture with the last selection delayed, leaving its evidence IDs intact:

```sh
cargo build --locked --offline -p carry-observation --example purchase_trigger
replay=target/debug/examples/purchase_trigger
scratch=$(mktemp -d)
cp crates/observation/workflows/numbers-finder.json "$scratch/workflow.json"
awk '{ sub(/"observed_at_ms":1500,/, "\"observed_at_ms\":2500,"); sub(/"captured_at_ms":1501,/, "\"captured_at_ms\":2501,"); print }' \
  crates/observation/tests/fixtures/purchase/match.ndjson > "$scratch/trace.ndjson"
"$replay" --workflow "$scratch/workflow.json" < "$scratch/trace.ndjson"
```

The 1.3-second handoff emits one decision with `purchase-match:3` and `purchase-match:6`. Edit only `window_ms` in `$scratch/workflow.json` from `30000` to `1000`, then repeat the last command with the same executable and trace: nothing is printed.

## Opt-in diagnostics

- Call `PurchaseTrigger::ingest_with_diagnostics` once per observation instead of `ingest`. It returns `Triggered(PurchaseDecision)`, `Held(PurchaseHold)`, or `Ignored`. A hold never emits a decision. `ingest` and the replay CLI still emit decisions only.
- A hold carries a typed `reason`, an `observation_event_id` for the event that caused it, and `evidence_event_ids` for earlier events (empty if none apply). The consumer owns display and repeat suppression.

| Serialized reason | When reported | Earlier evidence |
| --- | --- | --- |
| `unknown_selection` | Unknown in the Numbers request window or in Finder intake during a pending handoff | Pending Numbers request for Finder only |
| `already_selected_matching_file` | The matching file is the first readable baseline or is already selected | Numbers request and prior Finder baseline, if any |
| `id_mismatch` | A new Finder file doesn't match the pending request | Numbers request and prior Finder baseline |
| `expired_request` | A Finder intake selection arrives outside the handoff window | Numbers request |
| `stream_gap` | A supported event has a missing, repeated, or out-of-order sequence | Last accepted event in the session, if distinct |

## In-process candidate handoff

- Call `PurchaseTrigger::ingest_for_handoff` once per observation **instead of** the decision or diagnostics method. A new match calls the supplied consumer once; holds and ignored observations do not call it. The CLI still prints only `PurchaseDecision` as before.
- `TriggerCandidate` has `schema_version: 1`, `workflow_id: "numbers-to-finder"`, `workflow_version: 1`, the `request_id`, and `evidence_event_ids` in Numbers-then-Finder order. The schema version describes the candidate fields; the workflow version describes the matching rule.
- `expires_at_ms` is the original Numbers selection time plus the handoff window. Repeated selections do not renew it. Supply `now_ms` from the same clock as `Observation::observed_at_ms`: Unix milliseconds for live capture, the replay cursor for replay. Never compare trace-relative timestamps with Unix time. `is_stale_at` returns true strictly after the deadline.
- Keep candidates within their originating observation session; discard them when the session ends. Within that session, consumers can deduplicate by workflow ID, workflow version, and ordered evidence IDs.
- A candidate identifies work and its evidence. It does not specify a route, authorize an offer or action, or replace fresh trusted reads. A later Agent consumer must confirm fresh matching context before inference and suppress stale results after inference. No Agent or Desktop consumer is wired in.

## Live check

1. Open [Carry Observation Requests.csv](../tests/fixtures/purchase/demo/Carry%20Observation%20Requests.csv) in Numbers and the [Carry Observation Intake](../tests/fixtures/purchase/demo/Carry%20Observation%20Intake) folder in Finder. Use List view (⌘2).
2. Run from the repository root:

   ```sh
   cargo run --locked -p carry-observation --example capture -- --purchase-selections --duration-seconds 90 \
     | cargo run --locked -p carry-observation --example purchase_trigger
   ```

3. Select `P-105.txt` in Finder. Select Numbers cell A2 (`P-104`), switch directly to Finder, wait a second, then select `P-104.txt`. Expect one JSON line in the terminal.
4. Repeat from Numbers A2 but select `P-105.txt` in Finder. Expect no new output. If nothing is printed for the match, run just the capture command (before `|`) and inspect `selection_changed` entries. To see the decision and hold evidence in one timeline instead, use the [inspector’s opt-in purchase mode](inspector.md#verify).
