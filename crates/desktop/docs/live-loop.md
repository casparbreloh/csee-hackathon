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

Add `"learn": true` to also learn from repeated edits, next to the workflows. With learning on, `workflows` may be empty. [`learn.json`](../live/learn.json) runs the two purchase workflows and learning together:

```sh
CARRY_FILE_ROOT=~/Documents/carry-learn cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/learn.json
```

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
observe(trigger) → due(desk, now) → decide(ready, model).await → settle(decided, desk, now) → accept(offered, desk, now, adapters) | end(exit)
```

- **Facts stay local.** `observe` checks that every text fact in the trigger names the candidate's item, then keeps only ids for a local link. Category, history and destinations come from `Desk` reads (`table`, `fields`, `folder`), never from capture. The routine's facts are history columns.
- **Same target, no forced focus.** A candidate is offered only while its anchor app is frontmost and the anchor reads back the item, and only until the candidate's `expires_at_ms`. The match can finish in another app: a Numbers → Finder match is offered when Numbers is in front again. The menu shows `Offer waits for Numbers` meanwhile.
- **Prepared ahead.** When a trigger arrives while the anchor app is elsewhere, the first `due` still reads the history and builds the routine, and `decide` binds it, the model included. `settle` then keeps the prepared decision in the coordinator and shows nothing. Later `due` calls only check the front app, so waiting reads nothing. Once the anchor app is in front, the next `due` hands back the prepared decision, `decide` returns it at once, and `settle` does the mandatory fresh read before anything is shown. Each candidate gets one background attempt. A template with a `text` slot never reads ahead, because its fields need the app in front. A new item, a pause or the deadline drops the prepared decision. `prepared()` reports one.
- **Shown item.** While an offer shows, a trigger for the same item and session is kept, like one for the decision in flight, so Tab still works. The live shell ends every offer through `Coordinator::end` or `accept`, which forgets the shown item. A later trigger for it is then decided again, and once per evidence still holds.
- **Item switches.** A trigger for another item supersedes the pending one. A decision that was already running for the old item ends `context_changed` in `settle`, and an offer already showing declines Tab. No adapter is built and nothing is written. A second workflow that completes for the same item keeps the first candidate.
- **Once per evidence.** Each (item, session, revision of the item's row) is decided once, offer or wait. Dismissing an offer and repeating the same handoff stays quiet.
- **Fresh reads.** `fresh` rereads before presentation and `accept` rereads on Tab, both through `changes_at`. A changed read declines with `Changed`, a failed read with `Unread`.
- **One model owner.** `decide` tries `Matcher::Identity` first. It calls the host's description matcher only when the template sets `model` and no exact match exists. The shell passes none, so live runs make no model calls.
- **Telemetry.** The `Trace` exports kinds, counts and scores only. `Coordinator::evidence(trace_id)` returns the workflow, session, cursor and evidence ids, in process.

## Learned routines

The coordinator can also offer routines learned from repeated edits, with no workflow or template. See [learn from repetition](../../agent/README.md#learn-from-repetition).

```text
notice(change) … arrive(presence, desk) → due(desk, now) → decide → settle → accept(offered, desk, now, adapters) | end
```

With learning on, the shell turns on change capture (`WatchConfig::with_changes`, rooted at `CARRY_FILE_ROOT`). On each wake it drains triggers, then changes into `notice`, then presences into `arrive`. From there the lifecycle above applies unchanged. See [from live capture](../../agent/README.md#from-live-capture) for the mapping, landing per kind and the own-write rule.

The log names the kind and app only: `Learn: recorded cells edit in Numbers · 2 in history`, `Learn: Carry's own cells write in Numbers is not an example`, `Learn: skipped a text edit in …` and `Learn: landed on a new item in Numbers`. **Pause** also forgets the learned history. **Resume** discards changes and presences queued before it.

## Shell

The shell checks `due` only when something wakes it:

- `LiveSource` queues a trigger, through `WatchConfig::on_trigger`;
- `NSWorkspace` reports that an app was activated;
- an offer ends;
- the 3 s safety tick fires, for deadlines and missed events.

Both wakes post an application-defined `NSEvent`, so the main pump returns at once. `Wakes` in `carry_desktop::shell` holds the wake reason until the shell may offer again, so a pause or an offer on screen blocks it. Before `settle` and before Tab the shell drains new triggers, so a switch during a decision wins.

The log has a `Timing <ms since start> ms · <step>` line for each step: `trigger queued`, `app activated`, `shell woke`, `observe`, `due`, every desk read with its stage (`due`, `fresh`, `tab`) and duration, `decide`, `settle`, `prepared`, `locate` and `offer drawn`. The lines carry no values and no ids. **Pause** calls `LiveSource::pause` and drops the pending candidate. **Resume** starts a new capture session and discards triggers from before the pause. The state line shows `Offer waits for <app>` or the most recent workflow step.

For a native read, Numbers tables come from the front document (`grid`), text fields from Accessibility, and folders from `CARRY_FILE_ROOT` (default `$HOME`) without following symlinks.

**Placing the ghost.** `carry_desktop::locate::Locator` places table cells without rereading on return:
- The background `due` read is a `survey`. It returns the grid, the table's position in the sheet, column widths and row heights, and the front window's bounds come with it. The Locator remembers the position per document and table, together with those bounds.
- The `fresh` read is a `snapshot`: the same data without the position. Reading the position selects the whole table in Numbers. That made the old locate slow, and it must not happen while the user looks. So the fresh read never touches the selection, and it stays a real read of the current values.
- `locate` uses the kept snapshot once, with its fresh grid and sizes and the remembered position. Before that it rereads only the window bounds, from `CGWindowListCopyWindowInfo` in process, with no Apple Event. If they differ from the bounds stored with the position, or cannot be read, or the read was for another table or document, it falls back to a full `survey`, which matches the old locate.
- `tab` reads stay grid only.
- **Limit:** a table dragged to a new place in the sheet between the background read and the return is not detected, because only the bounds are rechecked. Scrolling and zoom are not read; the geometry assumes 125% and no scroll, as before.

The front-app check compares the frontmost app's name and bundle id directly, without listing running apps. Each Numbers read script is compiled once and kept. `write` and `create` are compiled per call.

## Verify

- Offline: [`crates/agent/tests/live_loop.rs`](../../agent/tests/live_loop.rs) replays signal streams through `LiveSource` into the coordinator with fictional desks. It covers two workflows that each offer once, a decision prepared away from the anchor app (one fresh read on return, no reads while waiting, the model asked once), a row changed while prepared, a new item or a pause dropping the prepared decision, a form routine that waits for its app before it reads, Tab verified, Esc with no writes, the prefix, an expired pair and a duplicate pair, a switch during a delayed decision and while an offer shows, the cross-app deadline, a stale or unreadable Tab, a text routine, the local trace link, and trigger facts kept out of the model and Langfuse.
- Offline: [`crates/desktop/tests/locate.rs`](../tests/locate.rs) shows that a locate after a fresh read reuses its grid and sizes and the prepared position, with one bounds read and no other read. A window moved before or after the fresh read, a window that cannot be read, a missing position, another table or document, and a second use all survey again.
- Offline: [`crates/desktop/tests/shell.rs`](../tests/shell.rs) shows that `Wakes` acts on a trigger or an activation at once, checks otherwise only on the safety tick, and holds wakes while paused or offering. [`live_source_scenarios.rs`](../../observation/tests/live_source_scenarios.rs) shows that `on_trigger` fires once per delivered trigger, after it can be received.
- Offline: [`crates/agent/tests/learned_loop.rs`](../../agent/tests/learned_loop.rs) replays `ChangeEvent` and `Presence` NDJSON through `LiveSource::replay_changes` into the coordinator with a fake desk. It covers a table, a form and a file, each offered once on the third item with Tab verified, then the quiet cases: disagreeing examples, one example, an item already filled, Carry's own write not counting, a new session, a form window switch before and after the offer, Esc, unmappable edits and workflows sharing the coordinator. `live_loop.rs` also replays the recorded [L6 handoff](../../../e2e/numbers-finder-live-loop.md).
- Live: [`e2e/learn.sh`](../../../e2e/learn.sh) runs the learned path in a VM with real keystrokes. See [what `learn` proves](../../../e2e/README.md#what-learn-proves).
- Live: [`e2e/live-loop.sh`](../../../e2e/live-loop.sh) runs in a VM: Finder → Numbers with Tab and read-back, Numbers → Finder with the cross-app return and Esc, a quiet prefix, and pause and resume.
