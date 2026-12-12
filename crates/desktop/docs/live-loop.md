# Live loop

`carry-desktop --shell --live <config.json>` runs the general loop in the menu-bar shell: capture → workflow trigger → routine → offer → Tab. Nothing in it is specific to one workflow, item or app pair.

```sh
cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/purchase.json
```

| Layer | Owner | Code |
| --- | --- | --- |
| Capture, signals, workflow matches, scoped facts | Observation | [`live_source`](../../observation/docs/live-source.md) |
| Trigger → routine → decision → offer lifecycle | Agent | `carry_agent::live` ([`src/live.rs`](../../agent/src/live.rs)) |
| Native reads, presentation, Tab and Esc, adapters | Desktop | [`src/macos/shell/live.rs`](../src/macos/shell/live.rs) |

## Config

The live config names the [request profiles](../../observation/docs/request-profiles.md) and pairs each workflow with the routine it starts. Paths are relative to the config file. `profiles` is optional.

```json
{
  "profiles": "../../observation/profiles/purchase.v1.json",
  "workflows": [
    { "workflow": "../../observation/workflows/numbers-finder.json",
      "routine": "../../observation/workflows/numbers-finder.routine.json" }
  ]
}
```

`LiveConfig::load` rejects a routine template whose `workflow_id` differs from its workflow's, and a workflow listed twice.

## Routine templates

A template sits next to its workflow as `<workflow>.routine.json`. It says how to build a `Routine` from trusted app reads:

| Field | Meaning |
| --- | --- |
| `workflow_id` | The workflow whose trigger starts this routine |
| `history` | `app`, `table`, `facts` (columns compared across runs) and optional `values` (columns that `current` rules copy). The first column is the item key. |
| `slots` | One per change, in order. Slot 0 is the anchor: its app must be frontmost for the offer. |
| `model` | Optional, default `false`. Lets the host's description matcher decide when no exact match exists. |

| Slot `kind` | Fields | Current snapshot | Past runs |
| --- | --- | --- | --- |
| `cells` | `app`, `columns: [{column, rule}]` | The item's row in the history table | Each completed row's cells |
| `text` | `app`, `fields: [{label, column, rule}]` | The app's labelled fields, read natively | The history column |
| `file` | `app`, `from`, `extension`, `to`, `destinations` | `<item>.<extension>` must be in `from`; destinations that exist | `to` names the column holding each run's folder |

Rules are the [routine rules](../../agent/README.md#replay-typed-routines): `{"fixed": [...]}`, `{"current": "<value column>"}` or `{"fallback": {"fact", "allowed"}}`. A history row counts as a past run only when its key, facts and every slot column are filled. The current item is the trigger's `request_id`; its row must appear exactly once.

The repository ships templates for [Numbers → Finder](../../observation/workflows/numbers-finder.routine.json) (set the queue and move the file), [Finder → Numbers](../../observation/workflows/finder-numbers.routine.json) and [Mail → Numbers](../../observation/workflows/mail-numbers.routine.json) (set the queue).

## Lifecycle

```text
observe(trigger) → due(desk, now) → decide(ready, desk, model).await → settle(decided, desk, now) → accept(offered, desk, adapters) | end(exit)
```

- **Facts stay local.** `observe` checks that every text fact in the trigger names the candidate's item, then keeps only ids for a local link. Category, history and destinations come from `Desk` reads (`table`, `fields`, `folder`), never from capture. The routine's facts are history columns.
- **Same target, no forced focus.** A candidate waits until its anchor app is frontmost and the anchor reads back the item, and only until the candidate's `expires_at_ms`. The match can finish in another app: a Numbers → Finder match is offered when Numbers is in front again. The menu shows `Offer waits for Numbers` meanwhile.
- **Item switches.** A trigger for another item supersedes the pending one. A decision that was already running for the old item ends `context_changed` in `settle`, and an offer already showing declines Tab. No adapter is built and nothing is written. A second workflow that completes for the same item keeps the first candidate.
- **Once per evidence.** Each (item, session, revision of the item's row) is decided once, offer or wait. Dismissing an offer and repeating the same handoff stays quiet.
- **Fresh reads.** `fresh` rereads before presentation and `accept` rereads on Tab, both through `changes_at`. A changed read declines with `Changed`, a failed read with `Unread`.
- **One model owner.** `decide` tries `Matcher::Identity` first. It calls the host's description matcher only when the template sets `model` and no exact match exists. A selected preview that no longer matches the fresh read is superseded and cannot trigger inference. The shell passes no model, so live runs make no model calls.
- **Telemetry.** The `Trace` exports kinds, counts and scores only. `Coordinator::evidence(trace_id)` returns the workflow, session, cursor and evidence ids, in process.

## Shell

The shell polls `due` every 0.8 s while watching. Before `settle` and before Tab it drains new triggers, so a switch during a decision wins. **Pause** calls `LiveSource::pause` and drops the pending candidate. **Resume** starts a new capture session and discards triggers from before the pause. The state line shows `Offer waits for <app>` or the most recent workflow step.

For a native read, Numbers tables come from the front document (`grid`), text fields from Accessibility, and folders from `CARRY_FILE_ROOT` (default `$HOME`) without following symlinks. The [Finder adapter](../src/macos/finder.rs) binds file moves under this root before execution.

## Verify

- Offline: [`crates/agent/tests/live_loop.rs`](../../agent/tests/live_loop.rs) replays signal streams through `LiveSource` into the coordinator with fictional desks. It covers two workflows that each offer once, Tab verified, Esc with no writes, the prefix, an expired pair and a duplicate pair, a switch during a delayed decision and while an offer shows, the cross-app deadline, a stale or unreadable Tab, a text routine, the local trace link, and trigger facts kept out of the model and Langfuse.
- Live: [`e2e/live-loop.sh`](../../../e2e/live-loop.sh) runs in a VM: Numbers → Finder with the cross-app return, Tab and readback, Finder → Numbers with Esc, a quiet prefix, and pause and resume.
