# Change capture

Change capture records the user's **committed changes** as typed `ChangeEvent`s, so Agent can learn from repeated edits without a hand-written workflow. It reuses the [capture helper](capture.md) and the [live source](live-source.md). It has no separate capture path.

## Contract

```text
ChangeEvent { session_id, sequence, at_ms, app: { bundle_id, name }, window, change }
change = Cell     { document, table, row_key, column, before, after }
       | Field    { label, role, before, after }
       | FileMove { name, from_folder, to_folder }
```

- `sequence` counts change events within a capture session, starting at 1. `at_ms` is the observed time of the event that committed the change.
- In JSON, `change.kind` is `cell`, `field` or `file_move`, the same NDJSON the [replay](#replay) reads.
- `window` is the window title where the change was made. File moves have none.
- `FileMove` folders are relative to the file root and joined with `/`. The root itself is `""`. This is the shape that Desktop's `filing::Root::bind` accepts as `Target::File { name, from, to }`.

Next to the changes, capture reports where the user **is**, so a host can tell when they land on a new item:

```text
Presence { session_id, at_ms, app: { bundle_id, name }, window, at }
at = Row   { document, table, row_key }
   | Field { label }
   | File  { folder, name }
```

| Spot | Reported when | From |
| --- | --- | --- |
| **Row** | A Numbers selection inside one body row. `row_key` uses the same key-column rule as `Cell`. A header or a selection across rows is nowhere. | The existing `table_read` |
| **Field** | A labelled, non-secure text field gets focus, outside Numbers. | The existing `field_focused` |
| **File** | One regular file is selected in Finder, under the file root, with the same path rules as file moves. | `file_selected`: the helper asks Finder for its selection once when Finder is activated, on Finder's AX selection notifications and on focus changes. There's no timer. |

The same spot twice in a row is one presence until the app, permission or session changes. Presences use the same denylist, permission and pause rules as changes. `Presences::new(config).observe(&observation)` is the synchronous core.

## What counts as a change

| Kind | Captured when | Before / after |
| --- | --- | --- |
| **Field** | A text field, text area or combo box in any allowed app loses focus: focus moves to another element, window or app. Keystrokes alone emit nothing. | `before` is the value when focus entered. `after` is the value read as focus leaves, or the last value seen if the element is gone. Unchanged values emit nothing. |
| **Cell** | In Numbers, the selection moves to another cell or Numbers loses focus. The cells selected in the previous snapshot are compared with a fresh read of the same table. | The snapshot's cell text and the fresh read's cell text, using the same cell-text rule as Desktop's trusted read. |
| **FileMove** | A regular file is renamed into another folder under the file root, with the same name. | From folder and to folder. |

**Numbers:**
- Accessibility focus and selection notifications prompt a fresh read without waiting for the 300 ms polling fallback. Capture still needs a snapshot of the edited selection before Numbers moves on. If the app does not deliver a notification in time, a fast edit can still be missed.
- `row_key` is the row's value in the table's key column: the first column whose body values (below the header rows) are all non-empty and unique.
- `column` is the header text in row 1, or the column letter if there is no header row.
- A table with no key column, or one whose shape, header count, document or table changed between the two reads, emits nothing.
- Leaving Numbers drops the snapshot after its final diff, so values written while Numbers is in the background are never reported as the user's edits.
- Numbers' in-cell text editor is not reported as a field.

**Files:**
- The default root is `$HOME`. Desktop passes `CARRY_FILE_ROOT`.
- Paths outside the root, with `..`, with any hidden component (including `.Trash`), under the root's top-level `Library`, or with a temporary or partial name (`.tmp`, `.part`, `.crdownload`, `.download`, `.swp`, `~`, `~$…`) are ignored.
- A rename inside one folder is not a move.
- A move is attributed to the foreground app.

## Privacy

- **Opt-in.** Change capture runs only when a caller sets `WatchConfig::with_changes`. The helper flag is `--changes`.
- **Secure fields.** The helper never requests `AXValue` from an `AXSecureTextField`. Rust drops any secure field it is given, so replayed or hand-written events can't leak one either.
- **Denylist.** No fields, cells or moves are captured while these apps are in front: password managers (1Password, Bitwarden, LastPass, Dashlane, KeePassXC, Passwords, Keychain Access), terminals (Terminal, iTerm2, Warp, Ghostty, kitty, Alacritty, WezTerm), System Settings, SecurityAgent and loginwindow. Apps without a bundle ID are denied too. The helper doesn't read values in these apps, and Rust checks again. `ChangeConfig::deny` adds more.
- **In-process.** Values travel over the helper's pipe into the `LiveSource` channel. Nothing is written to disk unless an existing recording mode is explicitly on. Keep values out of prompts and Langfuse, as with trigger facts.
- **Pause.** Pause stops the helper and discards the open field and table snapshot. A permission loss, Accessibility becoming unavailable, a sequence gap or a new session does the same.

## API

| Item | Use |
| --- | --- |
| `WatchConfig::with_changes(ChangeConfig::new())` | Turns change capture on. `LiveSource::capture` accepts it without any workflow. |
| `ChangeConfig::new().with_file_root(path)`, `without_file_root()`, `deny(bundle_id)` | File root (default `$HOME`) and extra denied apps. |
| `LiveSource::try_recv_change()`, `recv_change_timeout(d)` | The next `ChangeEvent`, from a second receiver next to triggers. |
| `LiveSource::try_recv_presence()` | The next `Presence`, from a third receiver. |
| `WatchConfig::on_trigger(wake)` | Also called right after each queued change or presence, so a host can drain every receiver when it wakes. |
| `LiveSource::replay_changes(config, reader, interval)` | Replays `ChangeEvent` and `Presence` NDJSON, one per line, through the same receivers and wake. |
| `LiveSource::replay_observations(config, …)` | With changes enabled, emits changes from recorded capture too. |
| `Changes::new(config).observe(&observation)` | The synchronous core, for callers that own their event loop. `interrupt()` discards open state. |

## Replay

[`tests/fixtures/changes`](../tests/fixtures/changes) holds fictional capture streams (`*.observations.ndjson`) and the change events they produce (`*.changes.ndjson`):

| Fixture | Contents |
| --- | --- |
| `fields` | Owner set to the same value on two requests, then a third request opened. |
| `cells` | Queue set to `Vendor review` on two rows, then the third row selected. |
| `files` | Two files moved from `Intake` to `Vendor review`. |
| `disagreeing` | Two repetitions that disagree, for each kind. |
| `unchanged` | A field retyped to its value, a cell left as it was, and a same-folder event. These emit nothing. |
| `secure` | A password field and a Terminal field. These emit nothing. |

```sh
cargo build --locked -p carry-observation --example change_capture
fixtures=crates/observation/tests/fixtures/changes
target/debug/examples/change_capture --root /Users/fictional --observations "$fixtures/cells.observations.ndjson"
target/debug/examples/change_capture --changes "$fixtures/files.changes.ndjson"
```

The example prints one `ChangeEvent` per line, **values included**, so run it only with fictional data. For a live run, omit the replay flags. Add `--request-permission` the first time and `--seconds N` to stop.

## Verify

[Presence scenarios](../tests/presence_scenarios.rs) cover rows by key column, headers and multi-row selections, repeats, labelled versus secure, unlabelled, denied and Numbers fields, files inside and outside the root, permission, the recorded `cells` capture landing on its third row, and mixed replay with one wake each.

[Change scenarios](../tests/change_scenarios.rs) cover:

- a field commit versus keystrokes, and leaving the app or window;
- unchanged values;
- secure fields and denied apps;
- a Numbers diff's row key, column and values, limited to the selected cells, with no key column or a changed shape staying quiet;
- leaving Numbers;
- file moves inside and outside the root;
- pause, permission loss and a session change;
- each fixture's replay, the NDJSON round trip and the wake.

**Live check:** in a VM with fictional data, run the example and do each of these once:
- type into a TextEdit document, then switch apps;
- type into another app's text field, then Tab;
- type into a password field;
- enter a value in a Numbers cell and press Return;
- move a file between two folders under the root in Finder.

Expect exactly one event each for TextEdit, the other app's field, Numbers and Finder, and none for the password.

**Limits:**
- Accessibility support varies by app. Fields that don't expose `AXValue` emit nothing.
- Numbers tables over 20,000 cells are not read.
- Numbers reads use Apple Events, so the host needs Automation access to Numbers.
- Echoes of Carry's own accepted writes are captured like any change. Agent's coordinator drops the one that matches a write it just made; see [from live capture](../../agent/README.md#from-live-capture).
- The learned path finds rows by the table's first column. A table whose key column is not the first one is captured, but stays quiet.
