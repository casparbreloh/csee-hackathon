# Demonstrations

Demonstrations turn the user's own committed work into short **cases**: what they did to one item, in order, across apps, with one window-cropped keyframe per step. Computer use can then copy "how this user did it last time" instead of exploring. A case is input for the operator. It never grants authority to act.

There is no second recorder and no new store schema. The only inputs are [change capture](change-capture.md)'s `ChangeEvent`s and `Presence`s. The store is their replay NDJSON plus JPEG files. Cases are derived when the store is read.

## Case and step

```text
Case { id, item, session_id, started_at_ms, updated_at_ms, steps }
Step { at_ms, app: { bundle_id, name }, window, change: Edit, keyframe }
```

- `change` is change capture's typed `Edit`: `Cell`, `Field` or `FileMove`, with before and after. Adapters and the operator get the typed form.
- `Case::plan()` and `Step::line()` give the text form, one line per step:

```text
Numbers · Purchase requests · row P-103 · set Queue = "Purchasing"
Finder · move P-103.txt from Intake to Purchasing
TextEdit · P-103 note · text "Renewal for Cedar …"
```

- Free text is cut to about 20 characters at a word boundary. A labelled field reads `Label = "…"`. An emptied value reads `clear …`. The file root reads `the top folder`.
- `id` is `<first step ms>-<item>`.

## Grouping

Steps of one **item** form one case. The item is:

| Change | Item |
| --- | --- |
| Cell | The row key |
| File move | The file name without its extension |
| Field | The window title, without ` — Edited`, folders or the extension |

A step joins the most recently updated case whose item it **names** as a whole token within 30 minutes. For example, `P-103 note.txt` names `P-103`, but `P-1030` doesn't. A field whose window names no case, such as `Untitled`, joins the item the user was last on: their last presence (row, file or field) or step within 2 minutes. Otherwise the step starts a new case.

- **Order:** steps stay in commit order.
- **Repeats:** a repeated edit of the same target right after itself merges into one step, from the first before to the last after. A step that ends where it began drops out, and so does a case left empty.
- **Carry's own writes:** the desktop shell leaves out changes that Agent's coordinator identifies as Carry's own Tab writes (`Noticed::Own`).

## Keyframes

`Keyframes::capture(app, window)` runs once per new or updated step, right after the change is committed. The desktop's `WindowShots` uses ScreenCaptureKit with a desktop-independent window filter. It captures only the change's window (or the app's front window, for Finder), with no cursor, at up to 1280 px wide as a JPEG at quality 0.6. Other windows, the desktop and its widgets are never in frame.

## Storage and privacy

- **Opt-in.** Nothing is recorded unless the host builds a `Recorder`. In the desktop that means `--record-demonstrations <seconds>` or `CARRY_DEMONSTRATIONS=1` with `--shell --live`.
- **Local.** The default folder is `~/Library/Application Support/Carry/demonstrations`, or `CARRY_DEMONSTRATIONS_DIR`. It holds `changes.ndjson` (the same `ChangeEvent`/`Presence` lines that `LiveSource::replay_changes` reads) and `keyframes/<session>-<sequence>.jpg`. Folders are `0700` and files `0600`. Nothing is sent to Langfuse or a model. A case leaves the process only as optional operator input when the user runs computer use.
- **Never recorded:** changes in denylisted apps (the same `ChangeConfig` list as change capture, plus `deny`), `AXSecureTextField` fields, and presences in denied apps. They are dropped before anything is written or captured, so they also never get a keyframe.

| Limit (`Limits`) | Default |
| --- | --- |
| Cases in the store (oldest by last update are deleted, with their keyframes) | 50 |
| Steps per case (later new steps are skipped) | 24 |
| Keyframe bytes per case (later steps keep no keyframe) | 4 MiB |
| Bytes per keyframe | 600 KiB |
| Characters per before or after value | 400 |

Presences older than the oldest kept case are pruned. So are change lines that no longer belong to a step.

## Retrieval

`recall(cases, &Query { item, place, done })` returns the best past cases, newest first, or `None`.

1. **Candidates:** every case except the current `item`'s.
2. **Place.** It uses the same shapes as [learning](../../agent/README.md#learn-from-repetition):
   - `Table { app, table, columns }`: the case edited that table, and only listed columns.
   - `Form { app, labels }`: the case wrote labelled fields of that app, all of them present.
   - `Folder { folder }`: the case moved a file out of it.
3. **Steps done.** The case must begin with the same shapes: table and column, field label (or role), or from and to folders. Among the fits, only cases that also agree with the most done values remain. Because of this, `Queue = "Purchasing"` picks the Purchasing case.
4. **Consistency.** The remaining cases are grouped by the shapes of their remaining steps. The largest group wins only with a strict majority. A tie or an unknown shape returns `None`, and so does a query with no place and no steps done.

`Store::demonstration(case)` gives `Demonstration { case_id, item, steps, keyframes: [Keyframe { step, jpeg }] }`. `operator_input()` turns it into operator v2's `(steps, keyframes)`. A step with a frame ends in ` [keyframe N]`, where N is a 1-based index into `keyframes`.

## Event log

`log::write(cases, out)` writes NDJSON with one event per step. The field names follow the demo kit's `events.ndjson` (`case, seq, at, activity, app, attributes`), plus `item`, `at_ms` and `objects`. `log::read` parses it back.

```json
{"case":"1765000008000-P-101","item":"P-101","seq":1,"at":"2025-12-06T05:46:48.000Z","at_ms":1765000008000,"activity":"Queue set","app":"Numbers","objects":[{"type":"item","id":"P-101"},{"type":"row","id":"P-101"},{"type":"table","id":"Purchase requests"}],"attributes":{"Queue":"Vendor review"}}
```

Activities are `<Column> set` (or `cleared`), `File moved` and `<Label> written` (or `Text written`). Objects are the item, plus the row and table, the file and both folders, or the document. Field text stays out of the log: only `label` and `chars` are kept.

## Try it

```sh
CARRY_FILE_ROOT=~/CarryWork carry-desktop --record-demonstrations 120   # do the work, then wait
carry-desktop --demonstrations          # cases, plans and keyframe paths
carry-desktop --demonstrations --log    # the event log
```

## Live check

`e2e/demonstrations.sh` runs in a macOS VM with fictional data and real key events. It creates `~/Documents/carry-demonstrations` with four requests, starts `carry-desktop --record-demonstrations 45` with a store inside the run folder, and then does three steps by hand:

1. types `Vendor review` into P-103's Queue cell in Numbers, then Return;
2. moves `P-103.txt` from `Intake` to `Vendor review` in Finder with ⌘C and ⌥⌘V;
3. clicks into `P-103 note.txt` in TextEdit, types a note and switches to Finder.

It checks one case with three steps in order, each with a keyframe, an event log of three events without the note text, the changes read back from Numbers and the disk, and the store's permissions.

**Result** (`carry-play-2`, macOS 26): 12 of 12 checks passed. The case was `P-103 · 3 steps`:

```text
1. Numbers · Purchase requests · row P-103 · set Queue = "Vendor review"
2. Finder · move P-103.txt from Intake to Vendor review
3. TextEdit · P-103 note · text "Please send the W-9 …"
```

The keyframes were [Numbers](demonstrations/step-1-numbers.jpg) (1280×1219, 83 KB), [Finder](demonstrations/step-2-finder.jpg) (1280×607, 48 KB) and [TextEdit](demonstrations/step-3-textedit.jpg) (1280×835, 31 KB). Each shows only its own window. The desktop and its widgets are out of frame.

**Limits:**
- The Finder frame is taken as soon as the move is reported. Finder may still be drawing the destination list, so the moved file isn't visible in it yet.
- Capture blocks the thread that drains changes for one ScreenCaptureKit screenshot per step. Its latency wasn't measured.
- Retrieval isn't wired to the operator yet. Operator v2 takes `operator_input()` once both land.

## Verify

[Demonstration scenarios](../tests/demonstration_scenarios.rs) replay [`requests.ndjson`](../tests/fixtures/demonstrations/requests.ndjson) through `LiveSource::replay_changes` with a fake camera. They cover grouping (including an untitled note and interleaved items), order, one keyframe per step from the step's own window, denied and secure fields leaving no trace on disk, the case, step and keyframe caps, merges and reverts, the plan text, the operator input, retrieval by shape, the tie and the unknown shape, and the log round trip.
