# Live loop

`carry-desktop --shell` runs the live loop in one menu-bar shell: capture → workflow trigger → routine → offer → Tab. The [bundled config](../live/all.json) watches Numbers → Finder, Finder → Numbers, Mail → Numbers, and Inventory Recount together, enables repeated-edit learning, and serves the Inspector on loopback port `8787`. It does not open or stage workflow fixtures.

- Use `--shell --live <config.json>` to choose a different workflow list. For example, [purchase.json](../live/purchase.json) watches just the two Finder handoffs.
- If `CARRY_FILE_ROOT` is unset, each live launch creates and prints a fresh temporary folder for workflow files. Put fictional Finder inputs and destination folders there. Carry leaves it behind for inspection after exit. Set `CARRY_FILE_ROOT` to an existing directory to reuse files between runs.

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

### Inventory Recount

- The bundled config includes Inventory Recount. In a custom config set `"inventory_recount": true`, or use [inventory-recount.json](../live/inventory-recount.json) for the standalone [INV-02 session](../../../e2e/scenarios/inventory-recount.md). No model, examples, or routine template are needed.
- Agent stays quiet if the committed recount matches expected stock, the evidence is unreadable or has changed, or the review fields are already populated.
- The existing Numbers offer writes and verifies only Review and Discrepancy on the matched row. Desktop rechecks the selected row and committed values before Tab, and the adapter stays pinned to that Numbers document. Esc never writes.

### Live Trace Inspector

- [Build the Inspector UI](../../observation/docs/inspector.md), then open the URL Carry prints. `CARRY_TRACE_INSPECTOR_PORT` overrides the default port (use `0` for an available port) and enables the Inspector for an explicit live config. **Events** and **Carry Trace** share Carry’s existing capture. Events can include private app content; use fictional data and do not forward the port.
- `CARRY_TRACE_INSPECTOR_ASSETS` overrides the build checkout’s `crates/observation/inspector/dist`. Point it only at the built frontend directory, not a directory with recordings or other private files. Without built assets, the stream still works and `/` can return 404.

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

- **Facts stay local.** For a routine template, `observe` checks that every text fact in the trigger names the candidate's item, then keeps only ids for a local link. Category, history and destinations come from `Desk` reads (`table`, `fields`, `folder`), never from capture. The routine's facts are history columns.
- **Same target, no forced focus.** A candidate is offered only while its anchor app is frontmost and the anchor reads back the item, and only until the candidate's `expires_at_ms`. The match can finish in another app: a Numbers → Finder match is offered when Numbers is in front again. The menu shows `Offer waits for Numbers` meanwhile.
- **Prepared ahead.** When a trigger arrives while the anchor app is elsewhere, the first `due` still reads the history and builds the routine, and `decide` binds it, the model included. `settle` then keeps the prepared decision in the coordinator and shows nothing. Later `due` calls only check the front app, so waiting reads nothing. Once the anchor app is in front, the next `due` hands back the prepared decision, `decide` returns it at once, and `settle` does the mandatory fresh read before anything is shown. Each candidate gets one background attempt. A template with a `text` slot never reads ahead, because its fields need the app in front. A new item, a pause or the deadline drops the prepared decision. `prepared()` reports one.
- **Item switches.** A trigger for another item supersedes the pending one. `settle` drops a late decision for the old item. A duplicate for the same item and session keeps the active offer through Tab. Ending or dropping the offer releases that item for a later revision.
- **Once per revision.** The coordinator remembers an offer or a wait by item, session and row revision. Dismissing an offer and repeating the same handoff stays quiet.
- **Fresh reads.** The host's `sync` callback feeds queued triggers to the coordinator and returns the current time in milliseconds. `settle` calls it before and after the fresh read. A changed or unreadable snapshot supersedes the decision. A later trigger can retry the same revision.
- **Presentation.** Numbers uses the fresh snapshot from `settle` for placement. If a fallback survey fails or reveals a different document or grid, the shell drops the staged offer. After locating the target and before drawing, `present` checks the foreground app, drains triggers through `sync` and checks the generation and deadline. Only then does the coordinator remember the offer and link its evidence.
- **While visible.** The marker checks `Coordinator::retirement` on each tick and before consuming a key. Expiry or a superseding trigger closes the marker, leaves acceptance unscored and passes late Tab through to the app. The marker waits up to 15 seconds for a response.
- **Tab.** `accept` checks focus, generation and expiry before and after rereading the routine. A stale offer returns `Changed` and an unreadable target returns `Unread` before adapter construction. The executor checks again after preflight and through `Adapter::apply_if`. Adapters that reread state must invoke the guard after that read, immediately before each write. Wrappers must forward it. A switch stops remaining writes and preserves the receipt for changes already made. Native reads and writes are separate operations.
- **One model owner.** `decide` tries `Matcher::Identity` first. It calls the host's description matcher only when the template sets `model` and no exact match exists. A selected preview that no longer matches the fresh read is superseded and cannot trigger inference. The shell passes no model, so live runs make no model calls.
- **Telemetry.** The [shared Carry trace](../../trace/README.md) connects matches, decisions, presentation and executor results. Agent `Trace` exports kinds, counts and scores only. `Coordinator::evidence(trace_id)` returns the workflow, session, cursor and evidence ids, in process.

## Learned routines

The coordinator can also offer routines learned from repeated edits, with no workflow or template. See [learn from repetition](../../agent/README.md#learn-from-repetition).

```text
notice(change) … arrive(presence, desk) → due(desk, now) → decide → settle → present → accept | end
```

With learning on, the shell turns on change capture (`WatchConfig::with_changes`, rooted at `CARRY_FILE_ROOT`). On each wake it drains triggers, then changes into `notice`, then presences into `arrive`. During layout, key handling and final reads, `sync` checks new presences for a switch immediately. It defers learning and form reads until the next drain so these checks do not block on Accessibility or learn from a write before its receipt is available. The first clock reading on Tab starts the 60-second window for matching Carry’s own writes. See [from live capture](../../agent/README.md#from-live-capture) for the mapping, landing per kind and the own-write rule.

With learning on, the shell also opens [memory](../../agent/README.md#memory) from `CARRY_MEMORY`, default `~/Library/Application Support/Carry/memory.json`, and logs `Memory: N rules`. A rule that a Tab adds is logged as `Memory: remembered <rule> · <source>`. Memory needs change capture for presences, so it applies to configs with `"learn": true`. Pause forgets the learned history, not the memory.

The log names the kind and app only: `Learn: recorded cells edit in Numbers · 2 in history`, `Learn: Carry's own cells write in Numbers is not an example`, `Learn: skipped a text edit in …` and `Learn: landed on a new item in Numbers`. **Pause** also forgets the learned history. **Resume** discards changes and presences queued before it.

## Shell

The shell checks `due` only when something wakes it:

- `LiveSource` queues a trigger, through `WatchConfig::on_trigger`;
- `NSWorkspace` reports that an app was activated;
- an offer ends;
- the 3 s safety tick fires, for deadlines and missed events.

Both wakes post an application-defined `NSEvent`, so the main pump returns at once. `Wakes` in `carry_desktop::shell` holds the wake reason until the shell may offer again, so a pause or an offer on screen blocks it. A switch during a blocking read or layout supersedes the earlier candidate.

The log has a `Timing <ms since start> ms · <step>` line for each step: `trigger queued`, `app activated`, `shell woke`, `observe`, `due`, every desk read with its stage (`due`, `fresh`, `tab`) and duration, `decide`, `settle`, `prepared`, `locate` and `offer drawn`. The lines carry no values and no ids. **Pause** calls `LiveSource::pause` and drops the pending candidate. **Resume** starts a new capture session and discards triggers from before the pause. The state line shows `Offer waits for <app>` or the most recent workflow step.

For a native read, Numbers tables come from the front document (`grid`), text fields from Accessibility, and folders inside the session’s file root without following symlinks. The [Finder adapter](../src/macos/finder.rs) binds file moves under this root before execution.

### Numbers placement

[`Locator`](../src/locate.rs) saves the table position and window bounds from the background survey, keyed by document and table. The fresh snapshot reads the grid, column widths and row heights without changing the selection. Placement consumes the snapshot once. If the saved bounds match the fresh window and a local bounds check, it needs no further Apple Event. Missing or changed bounds or a missing position require a new survey. The survey must match the fresh document and grid before drawing.

Tab still reads the grid independently. Read scripts are cached. Write and create scripts compile for each call. The frontmost app check uses its name and bundle ID.

Moving the table inside an unchanged window can still misplace a marker. The geometry assumes 125% zoom and no scrolling.

## Verify

- [Agent scenarios](../../agent/tests/live_loop.rs) replay signal streams through `LiveSource` into fictional desks. They cover the two workflows, quiet prefixes and duplicates, app and item switches, expiry, pause, verified Tab, Esc without writes, stale or unreadable snapshots, local evidence links and privacy. Preparation reads once while away and once on return. A form waits for focus. A prepared answer needs no second model call, and a superseded exact match never triggers inference.
- [Placement scenarios](../tests/locate.rs) check reuse of the fresh grid, one bounds check, fallback after a window move, and cancellation on a changed document, fact or target.
- [Shell scenarios](../tests/shell.rs) check immediate wakes, the safety tick and deferred wakes during a pause or offer. [Live source scenarios](../../observation/tests/live_source_scenarios.rs) check that `on_trigger` fires once per delivered trigger after it can be received.
- [Learned scenarios](../../agent/tests/learned_loop.rs) replay edits and presences for tables, forms and files. They cover verified Tab, silence, session changes, filtering Carry’s own writes and switching items even during the last read. The [recorded handoff](../../../e2e/numbers-finder-live-loop.md) exercises the purchase workflows.
- [Learning on a VM](../../../e2e/learn.sh) uses real keystrokes to [check learning](../../../e2e/README.md#what-learn-proves).
- [Live VM checks](../../../e2e/live-loop.sh) cover Numbers → Finder with the cross-app return, Tab and readback, Finder → Numbers with Esc, a quiet prefix, and pause and resume.
