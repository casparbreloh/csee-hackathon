# Live source

`live_source` is the one library path from capture to workflow candidates. It takes any [request profile set](request-profiles.md) and one or more [workflow files](event-workflows.md#config-v1), and yields a `Trigger` for each completed workflow along with each workflow's progress. The [Inspector](inspector.md) replay and the desktop app use the same code.

## API

| Item | Use |
| --- | --- |
| `WatchConfig::new(profiles).with_workflow(workflow)` | Add workflows; `with_decisions(workflow, mode)` adds one with a decision mode. Workflows run independently over the same frames. |
| `WatchConfig::with_changes(changes)` | Optional [change capture](change-capture.md): committed field, Numbers cell and file-move changes as `ChangeEvent`s. Capture accepts it with no workflow. |
| `WatchConfig::on_trigger(wake)` | Optional. The worker calls `wake` right after it queues each trigger or change. Callers that own an event loop use it to wake up and `try_recv` at once instead of polling. `wake` runs on the worker thread; keep it short. |
| `LiveSource::capture(config, request_permission)` | Starts opt-in scoped capture on a worker thread. Mail sampling is on only if a workflow waits for `mail.request_id`. |
| `LiveSource::replay_observations(config, reader, interval)` | Replays Observation NDJSON or an [Inspector recording](inspector.md#record-and-replay) from its capture context. |
| `LiveSource::replay_signals(config, reader, interval)` | Replays `SignalFrame` NDJSON, for example signals from [app profiles](app-profiles.md). |
| `LiveSource::replay_changes(config, reader, interval)` | Replays `ChangeEvent` NDJSON through the change receiver. |
| `recv_change_timeout(duration)`, `try_recv_change()` | Next `ChangeEvent`, from a second receiver. Changes don't expire. |
| `try_recv_captured_change()`, `try_recv_captured_presence()` | A derived edit or presence with the ID of the observation that produced it. `replay_changes` has no observation IDs. |
| `recv_timeout(duration)`, `try_recv()` | Next fresh `Trigger`. A candidate past its `expires_at_ms` is dropped on receipt (wall clock live, replay cursor in replay). |
| `pause()`, `resume()`, `stop()`, `status()`, `wait(timeout)` | Pause stops the native helper and clears pending runs; resume starts a new capture session. Drop also stops. `wait` blocks until a replay finishes, stops or fails; then `try_recv` judges staleness at the final cursor. |
| `progress()` | One `WorkflowProgress` per workflow: `state` (`watching`, `pending`, `held`, `candidate`) and the latest steps with labels, signal names and evidence IDs. |
| `Watch` | The synchronous core behind the source, for callers that own the event loop (the Inspector). |

`try_recv` never blocks, so a main-thread loop such as the menu-bar shell's `Watch::due` can call it whenever `on_trigger` wakes it. `LiveSource` is `Send`; own it on the thread that polls it.

A `Trigger` contains:

- `candidate`: the [`TriggerCandidate`](purchase-trigger.md#in-process-candidate-handoff);
- `session_id` and `cursor`: the sequence of the matching event;
- `facts`: the `NamedSignal`s the workflow consumed in this run, from bind through any gates to the match.

Facts are limited to the workflow's wait signals. They include no Accessibility snapshot and nothing about other items. They stay in-process: keep raw event IDs and signal values out of prompts and Langfuse. Facts are evidence, not proof that the targets are still current. Desktop reads the apps again before it offers and again on Tab.

## Guarantees

- **Generic signals:** live observations become named signals: `mail.request_id`, `numbers.request_id` and `finder.request_id`. Profiles decide which apps, windows and ID formats count. A signal is extracted only with Accessibility granted and only from the foreground app. A Finder file produces a signal only when it is a new selection, not the first readable baseline after activation. Capture also supports the two bundled recount signals below. Replay other signals with `replay_signals`.
- **Focus:** switching to an app that does not produce the signal a workflow waits for next clears that workflow's binding. A permission change, unavailable Accessibility data, a pause, a session change or a sequence gap clears every binding. A workflow can opt into `resume_on_app_switch` to keep its original deadline across app activations; it still needs a fresh matching event and never survives a hard reset. `PurchaseTrigger` and `MailNumbersCorrelator` keep their stricter app-pair rules and their hold reasons.
- **Interleaved handoffs:** an opt-in workflow can collect multiple item IDs in the source app and match them one by one in the next app. The focus rule still applies; this does not restore evidence after switching away. Each trigger carries only its own item's facts; workflow progress shows the latest update, not every pending item.
- **Delivery:** each `(workflow_id, workflow_version, evidence_event_ids)` is delivered once per source, even if the same events are replayed in a later session.
- **Trace:** `WatchConfig::with_trace` reports each bound workflow’s accepted inputs and next required signal. Match, reset and capture shutdown clear that watch. Only a delivered match allocates an attempt; the trace includes input names and observation IDs, not values.
- **Privacy:** capture rejects `DecisionMode::Live`, so live screen data is never sent to a model. `Recorded` and `Disabled` are allowed.

## Inventory Recount (INV-02)

- The [bundled workflow](../workflows/inventory-recount.json) binds a committed Count 1 edit to a document ID and bin-qualified row, not a SKU selection. It expires after two minutes without extending the deadline on return.
- The selection-driven Numbers change capture must observe both a fresh Recount edit and a subsequent Reason edit for the same row. An app switch between edits is fine if a fresh read confirms the committed recount on return. It includes expected stock and both commit event IDs for Agent, which owns the discrepancy and offer decision.
- When recount is enabled alone, native change capture reads only the `Stock count` table in Numbers Creator Studio; it does not subscribe to Mail contents, form edits or Finder changes. Use live capture or normalized observation replay, not bare signal replay, to carry the commit facts.
- The shared trace links the initial count, recount and reason observations without including their values in trace facts. A capture reset also invalidates a queued or visible recount offer.

## Try it

From the repository root, build once and replay:

```sh
cargo build --locked -p carry-observation --example live_source
live=target/debug/examples/live_source
workflows=crates/observation/workflows
fixtures=crates/observation/tests/fixtures
"$live" --workflow "$workflows/mail-numbers.json" --workflow "$workflows/numbers-finder.json" --signals "$fixtures/workflows/handoffs.ndjson"
"$live" --workflow "$workflows/numbers-finder.json" --observations "$fixtures/purchase/match.ndjson"
```

- The first command prints one trigger per workflow.
- The second prints one `numbers-to-finder` trigger with `purchase-match:3` and `purchase-match:6`.
- Progress changes go to stderr. Triggers print the candidate, cursor, fact names and observation IDs, not fact values.

For a live run, omit `--signals` and `--observations`. Add `--request-permission` the first time and `--seconds N` to stop. Then do the [Numbers → Finder](purchase-trigger.md#live-check) and [Mail → Numbers](mail-numbers.md#live-check) checks with both workflows loaded. Expect one trigger per workflow and none before the matching selection.

## Verify

[Live source scenarios](../tests/live_source_scenarios.rs) cover:

- two workflows triggered from one capture, and a third that stays quiet;
- the "before the match" prefix;
- an expired pair;
- a repeated pair;
- a stream gap and focus loss;
- a preselected file;
- an item switch mid-run, plus interleaved Mail requests matched independently without borrowing facts;
- a candidate that expires before it is received;
- Inspector recordings;
- signal replay, including the ambiguous workflow;
- capture's refusals.
