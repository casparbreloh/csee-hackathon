# Export a fictional replay to OCEL

- This offline example converts normalized Observation NDJSON to [OCEL 2.0 JSON](https://www.ocel-standard.org/specification/formats/json/), without dependencies beyond Python 3.9+. It does not change capture, replay, or routing. Use fictional data only; the export still contains request, event and session IDs.
- It preserves event IDs, observed times and original `sequence` values. Every event links to its capture session. A recognized Numbers or Finder selection also links to the request ID extracted using the bundled purchase profile's app, window and ID rules. Other events, including unknown or empty selections, stay session-only. The export does not carry raw selection text, window titles, or editable field values.
- A Finder basename is evidence for a request reference, not a durable file identity. The export creates no file objects, object-to-object provenance, inferred workflow states, or offer decisions. Keep the NDJSON as the replay source.

## Run from the repository root

```sh
mkdir -p target/ocel
python3 crates/observation/examples/export_ocel.py \
  < crates/observation/tests/fixtures/purchase/live-loop-handoff.ndjson \
  > target/ocel/live-loop-handoff.json
python3 crates/observation/tests/ocel_export_scenarios.py
```

- In [Propel](https://propel.aarkue.eu), choose **Import → Object-centric event log (OCEL)**. Open `target/ocel/live-loop-handoff.json`, then open **Object Lifelines** or **OC-DFG** under **Explore**. In the graph, deselect `session` to isolate request-level sequences.
- Verified in Propel 0.5.3: the file imports as 12 events, two request objects, and one session. The request-only graph shows both directions between Finder and Numbers: P-105's file was observed in Finder before its Numbers row was selected. That reverse edge describes an observed sequence, not a successful workflow. The tiny fixture verifies interoperability, not intent detection or a mining advantage over grouping the same events by request.
