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
observe(trigger) → due(desk, now) → decide(ready, model).await → settle(decided, desk, sync)
    → locate → present(staged, desk, sync) → accept(offered, desk, sync, adapters) | end(exit)
```

- **Facts stay local.** `observe` checks that every text fact in the trigger names the candidate's item, then keeps only ids for a local link. Category, history and destinations come from `Desk` reads (`table`, `fields`, `folder`), never from capture. The routine's facts are history columns.
- **Same target, no forced focus.** A candidate is offered only while its anchor app is frontmost and the anchor reads back the item, and only until the candidate's `expires_at_ms`. The match can finish in another app: a Numbers → Finder match is offered when Numbers is in front again. The menu shows `Offer waits for Numbers` meanwhile.
- **Prepared ahead.** When a trigger arrives while the anchor app is elsewhere, the first `due` still reads the history and builds the routine, and `decide` binds it, the model included. `settle` then keeps the prepared decision in the coordinator and shows nothing. Later `due` calls only check the front app, so waiting reads nothing. Once the anchor app is in front, the next `due` hands back the prepared decision, `decide` returns it at once, and `settle` does the mandatory fresh read before anything is shown. Each candidate gets one background attempt. A template with a `text` slot never reads ahead, because its fields need the app in front. A new item, a pause or the deadline drops the prepared decision. `prepared()` reports one.
- **Item switches.** A trigger for another item supersedes the pending one. `settle` drops a late decision for the old item. A duplicate for the same item and session keeps the active offer through Tab. Ending or dropping the offer releases that item for a later revision.
- **Once per revision.** The coordinator remembers an offer or a wait by item, session and row revision. Dismissing an offer and repeating the same handoff stays quiet.
- **Fresh reads.** The host's `sync` callback feeds queued triggers to the coordinator and returns the current time in milliseconds. `settle` calls it before and after the fresh read. A changed or unreadable snapshot supersedes the decision. A later trigger can retry the same revision.
- **Presentation.** Numbers uses the fresh snapshot from `settle` for placement. If a fallback survey fails or reveals a different document or grid, the shell drops the staged offer. After locating the target and before drawing, `present` checks the foreground app, drains triggers through `sync` and checks the generation and deadline. Only then does the coordinator remember the offer and link its evidence.
- **While visible.** The marker checks `Coordinator::retirement` on each tick and before consuming a key. Expiry or a superseding trigger closes the marker, leaves acceptance unscored and passes late Tab through to the app. Each marker stop also has a 15-second limit.
- **Tab.** `accept` checks focus, generation and expiry before and after rereading the routine. A stale offer returns `Changed` and an unreadable target returns `Unread` before adapter construction. The executor checks again after preflight and through `Adapter::apply_if`. Adapters that reread state must invoke the guard after that read, immediately before each write. Wrappers must forward it. A switch stops remaining writes and preserves the receipt for changes already made. Native reads and writes are separate operations.
- **One model owner.** `decide` tries `Matcher::Identity` first. It calls the host's description matcher only when the template sets `model` and no exact match exists. A selected preview that no longer matches the fresh read is superseded and cannot trigger inference. The shell passes no model, so live runs make no model calls.
- **Telemetry.** The `Trace` exports kinds, counts and scores only. `Coordinator::evidence(trace_id)` returns the workflow, session, cursor and evidence ids, in process.

## Learned routines

The coordinator can also offer routines learned from repeated edits, with no workflow or template. See [learn from repetition](../../agent/README.md#learn-from-repetition).

```text
record(observed_edit) … land(landing) → due(desk, now) → decide → settle → present → accept | end
```

The host maps each captured change to an `ObservedEdit` and calls `record`. When the user lands on a new item of a learned shape, the host calls `land` with the app, the place (table, form labels or folder), the item key, the session and a deadline. From there the lifecycle above applies unchanged.

## Shell

The shell checks `due` only when something wakes it:

- `LiveSource` queues a trigger, through `WatchConfig::on_trigger`;
- `NSWorkspace` reports that an app was activated;
- an offer ends;
- the 3 s safety tick fires, for deadlines and missed events.

Both wakes post an application-defined `NSEvent`, so the main pump returns at once. `Wakes` in `carry_desktop::shell` holds the wake reason until the shell may offer again, so a pause or an offer on screen blocks it. A switch during a blocking read or layout supersedes the earlier candidate.

The log has a `Timing <ms since start> ms · <step>` line for each step: `trigger queued`, `app activated`, `shell woke`, `observe`, `due`, every desk read with its stage (`due`, `fresh`, `tab`) and duration, `decide`, `settle`, `prepared`, `locate` and `offer drawn`. The lines carry no values and no ids. **Pause** calls `LiveSource::pause` and drops the pending candidate. **Resume** starts a new capture session and discards triggers from before the pause. The state line shows `Offer waits for <app>` or the most recent workflow step.

For a native read, Numbers tables come from the front document (`grid`), text fields from Accessibility, and folders from `CARRY_FILE_ROOT` (default `$HOME`) without following symlinks. The [Finder adapter](../src/macos/finder.rs) binds file moves under this root before execution.

### Numbers placement

[`Locator`](../src/locate.rs) saves the table position and window bounds from the background survey, keyed by document and table. The fresh snapshot reads the grid, column widths and row heights without changing the selection. Placement consumes the snapshot once. If the saved bounds match the fresh window and a local bounds check, it needs no further Apple Event. Missing or changed bounds or a missing position require a new survey. The survey must match the fresh document and grid before drawing.

Tab still reads the grid independently. Read scripts are cached. Write and create scripts compile for each call. The frontmost app check uses its name and bundle ID.

Moving the table inside an unchanged window can still misplace a marker. The geometry assumes 125% zoom and no scrolling.

## Verify

- [Agent scenarios](../../agent/tests/live_loop.rs) replay signal streams through `LiveSource` into fictional desks. They cover the two workflows, quiet prefixes and duplicates, app and item switches, expiry, pause, verified Tab, Esc without writes, stale or unreadable snapshots, local evidence links and privacy. Preparation reads once while away and once on return. A form waits for focus. A prepared answer needs no second model call, and a superseded exact match never triggers inference.
- [Placement scenarios](../tests/locate.rs) check reuse of the fresh grid, one bounds check, fallback after a window move, and cancellation on a changed document, fact or target.
- [Shell scenarios](../tests/shell.rs) check immediate wakes, the safety tick and deferred wakes during a pause or offer. [Live source scenarios](../../observation/tests/live_source_scenarios.rs) check that `on_trigger` fires once per delivered trigger after it can be received.
- [Live VM checks](../../../e2e/live-loop.sh) cover Numbers → Finder with the cross-app return, Tab and readback, Finder → Numbers with Esc, a quiet prefix, and pause and resume.
