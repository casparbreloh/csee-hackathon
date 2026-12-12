# Observation decision step

- Add a `decide` gate after an intermediate `wait` in a named-signal [event workflow](event-workflows.md). The [`ambiguous-archive` workflow](../workflows/ambiguous-archive.json) shows the format. Native capture adapters remain deterministic and do not accept decision gates.
- `decision` declares `branches`, `required_signals`, and `timeout_ms`. Both lists contain 1–8 distinct IDs; the timeout is 1–5000 ms. `paths` maps every branch to `continue` or `hold`. A decision can only continue to the remaining deterministic steps; it cannot emit a candidate, call tools, create offers, or act on the desktop.
- The step sees only the required signals in the matching `wait` frame, including the wait signal itself. Values are text, integers, or booleans. IDs are at most 128 bytes and text at most 1024 bytes. Several signal names may cite the same observation ID. Earlier and later frames are not sent.
- The provider returns `{"kind":"select","branch":"ready_for_archive","evidence_ids":["archive-demo:2"]}` or `{"kind":"abstain","evidence_ids":[]}`. Unknown branches or citations, invalid replies, missing evidence, failures, and timeout discard the pending binding. A later candidate still requires a deterministic item-ID match in a distinct observation.

## Replay offline

From the repository root:

```sh
workflow=crates/observation/workflows/ambiguous-archive.json
fixture=crates/observation/tests/fixtures/workflows/ambiguous-archive
cargo run --locked -p carry-observation --example purchase_trigger -- \
  --signals --workflow "$workflow" --decision-record "$fixture.record.json" \
  < "$fixture.ndjson"
```

- Expect one candidate for `P-104`. Remove `--decision-record` and its path: expect no output and no model call. Change the selected branch’s path to `hold`: expect no output.
- The record contains the exact bounded request and its response. Replay compares the request, revalidates the response, and never invokes a provider. Records can contain observed text; share only fictional fixtures.

## Opt in to OpenAI

- Replace `--decision-record <path>` with `--live-decisions`. The CLI constructs one provider at startup from Carry’s [shared model settings](../../../README.md#shared-model-settings); workflow files and individual workflow callers do not contain credentials. Only the bounded evidence in decision gates is sent to the provider. Use fictional data when trying it.
- Live mode requires one completed assistant answer in the OpenAI Responses format. Refusals, incomplete responses, and provider errors hold even if they contain valid-looking branch JSON.
- See [workflow scenarios](../tests/event_workflow_scenarios.rs) for recorded replay and an offline HTTP fake covering the adapter request.
