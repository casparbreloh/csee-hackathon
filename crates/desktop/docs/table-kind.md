# Table change kind

Carry fills cells in a table row in place. Before the user accepts, it shows a ghost over each cell. One change fills one row: one cell, several cells, or the whole row. An offer can suggest several rows. All data is fictional.

## Design

| Piece | Where | Platform |
| --- | --- | --- |
| `Cell`, `Target::Cells`, `Change`, `Adapter`, `execute` | the shared contract in [`plan.rs`](../../agent/src/plan.rs) and [`execute.rs`](../../agent/src/execute.rs) | any |
| `Table<S>`: row and column matching, `current`, `apply`, `holds` | [`crates/agent/src/table.rs`](../../agent/src/table.rs) | any |
| `Sheet` trait: `grid(table)` reads every cell as text with headers first; `write(table, edits)` rechecks and writes atomically | same file | any |
| `Numbers`: a `Sheet` over the front document, or the demo document by ID, plus `cells_at` | [`src/macos/numbers.rs`](../src/macos/numbers.rs), [`numbers.applescript`](../src/macos/numbers.applescript) | macOS |
| Ghost cells with a `?` for guesses | [`src/macos/ui/ghost.rs`](../src/macos/ui/ghost.rs) | macOS |
| ⌘↵ → `Pick::All` | [`src/macos/ui/keys.rs`](../src/macos/ui/keys.rs) | macOS |

`Table<S>` holds the logic and is tested offline in [`crates/agent/tests/table.rs`](../../agent/tests/table.rs) through the shared executor.

- **Row.** The row whose first-column value equals `row` exactly, ignoring the header row. If no row or more than one row has that key, it is an adapter error.
- **Columns.** Header names in the first row are matched after trimming and ignoring case. A column that matches no header, matches two headers, or is listed twice is an error. The key column itself is never written.
- **`before`.** Each `Cell` states the value it expects to replace. `None` means empty. `current` compares the cells against it. `apply` reads again and returns `false` without writing if anything changed. It then sends the edits, each with row and column index, key, the value it just read and the new value. The Numbers script checks every key and value again, and that each target cell has no formula, before it sets anything. So the check and the write are atomic in Numbers.
- **`holds`** reads the table again and compares every cell with its value.

## Numbers script

`numbers.applescript` takes `operation`, `bookID` (empty means the front document), `tableName` and `edits` (a list of `{row, column, key, before, value}`, 1-based). Rust quotes every string, so values may contain quotes, backslashes and newlines.

- `grid` returns `grid:<column count>` followed by every cell's value as text, row-major. Fields are separated by U+001F, and a missing value is empty.
- `write` returns `filled`, `changed` (refused before any write), or `error:<message>` (no such table, or more than one).
- `create` and `check` are unchanged and only serve the P-104 demo's sample and context.

## Previews and keys

`Numbers::cells_at` finds the row by the leftmost cell whose text is the key, and each column by its topmost cell whose text is the header. It returns one `Option<Area>` per cell. `--offer` shows a ghost for every placed cell in every suggested row. A guessed value is slate grey with an amber `?`. With more than one row, the chip reads `Tab first row · ⌘↵ all N rows · Esc dismiss`.

- **Tab** accepts the first row plus every change in another kind or app, such as a file move.
- **⌘↵** (Return or keypad Enter with ⌘) accepts every change.
- **Esc** dismisses. A click, another key or switching apps interrupts. Neither writes.

## Limits

- **No new rows.** A whole row is filled only if its key already exists. Appending a row is not built.
- Values are compared as text. Numbers may turn input such as `15 Dec` into a date or `1240` into a number, so the read-back can differ. The fixtures avoid such values.
- The P-104 demo still places D6 with its own layout estimate as a fallback (`Numbers::d6`).
- In the P-104 demo document, the same adapter also requires the complete sample: C6 selected, a 6 × 4 table and every other cell unchanged before writing, and the full sample with Vendor review in D6 when reading back.

## Live check

```sh
e2e/table.sh tab   # Tab fills O-311 only
e2e/table.sh all   # ⌘↵ fills O-311 and the whole O-312 row
e2e/table.sh esc   # nothing changes
e2e/p104.sh tab|esc  # the P-104 demo still works on the generic adapter
```
