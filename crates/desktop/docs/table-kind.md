# Table change kind

Carry fills cells in a table row in place. Before the user accepts, it shows a ghost over each cell. One change fills one row: one cell, several cells, or the whole row. An offer can suggest several rows. All data is fictional.

## Design

| Piece | Where | Platform |
| --- | --- | --- |
| `Cell`, `Target::Cells`, `Change`, `Adapter`, `execute` | the shared contract in [`plan.rs`](../../agent/src/plan.rs) and [`execute.rs`](../../agent/src/execute.rs) | any |
| `Table<S>`: row and column matching, `current`, `apply`, `holds` | [`crates/agent/src/table.rs`](../../agent/src/table.rs) | any |
| `Sheet` trait: `grid(table)` reads every cell as text with headers first; `write(table, edits)` rechecks and writes atomically | same file | any |
| `Numbers`: a `Sheet` over a document by ID, or the front document until the first read binds its ID, plus `cells_at` | [`src/macos/numbers.rs`](../src/macos/numbers.rs), [`numbers.applescript`](../src/macos/numbers.applescript) | macOS |
| Ghost cells with a `?` for guesses | [`src/macos/ui/ghost.rs`](../src/macos/ui/ghost.rs) | macOS |
| ⌘↵ → `Pick::All` | [`src/macos/ui/keys.rs`](../src/macos/ui/keys.rs) | macOS |

`Table<S>` holds the logic and is tested offline in [`crates/agent/tests/table.rs`](../../agent/tests/table.rs) through the shared executor.

- **Row.** The row whose first-column value equals `row` exactly, ignoring the header row. If no row or more than one row has that key, it is an adapter error.
- **Columns.** Header names in the first row are matched after trimming and ignoring case. A column that matches no header, matches two headers, or is listed twice is an error. The key column itself is never written.
- **`before`.** Each `Cell` states the value it expects to replace. `None` means empty. `current` compares the cells against it. `apply` reads again and returns `false` without writing if anything changed. It then sends the edits, each with row and column index, key, the value it just read and the new value. `Numbers` adds the table shape and the header of each written column from the grid it just read. Before it sets anything, the Numbers script checks that the table still has that shape and that the row key appears exactly once in the key column. It also checks each column header, each `before` value and that each target cell has no formula. So the check and the write are atomic in Numbers, for any table. An inserted column, a renamed header, an appended row with the same key or an edited cell all return `changed` and write nothing.
- **`holds`** reads the table again and compares every cell with its value.

## Numbers script

`numbers.applescript` takes `operation`, `bookID` (empty means the front document), `tableName` and `edits` (a list of `{row, column, key, before, value}`, 1-based). Rust quotes every string, so values may contain quotes, backslashes and newlines.

`write` also takes `shape` (`{rows, columns}` as last read). `create` takes `sheetName`, `sample` (rows of text, where an empty string leaves a cell blank), `widths` and `selectCell`.

- `grid` returns `grid:<document id>`, the column count and every cell's value as text, row-major. Fields are separated by U+001F, and a missing value is empty. The first read binds a `Numbers::front()` adapter to that document.
- `focus` returns `focus:<selection range>` with the same grid, but only while Numbers is frontmost and the table is on the active sheet of the bound document. Otherwise it returns an empty string.
- `write` returns `filled`, `changed` (refused before any write), or `error:<message>` (no such table, or more than one).
- `create` builds a table from rows that Rust passes in. The script holds no sample data.

## Previews and keys

`Numbers::cells_at` finds the row by the leftmost cell whose text is the key, and each column by its topmost cell whose text is the header. It returns one `Option<Area>` per cell. `--offer` shows a ghost for every placed cell in every suggested row. A guessed value is slate grey with an amber `?`. With more than one row, the chip reads `Tab first row · ⌘↵ all N rows · Esc dismiss`.

- **Tab** accepts the first row plus every change in another kind or app, such as a file move.
- **⌘↵** (Return or keypad Enter with ⌘) accepts every change.
- **Esc** dismisses. A click, another key or switching apps interrupts. Neither writes.

## Limits

- **No new rows.** A whole row is filled only if its key already exists. Appending a row is not built.
- Values are compared as text. Numbers may turn input such as `15 Dec` into a date or `1240` into a number, so the read-back can differ. The fixtures avoid such values.
- The P-104 demo's sample lives in [`fixtures/p104-sample.json`](../fixtures/p104-sample.json). The demo is triggered only while its trigger cell is selected and the whole table equals the sample. That is a trigger condition, not an adapter guard. Accepting the offer runs the same generic adapter as any other table.

## Live check

```sh
e2e/table.sh tab   # Tab fills O-311 only
e2e/table.sh all   # ⌘↵ fills O-311 and the whole O-312 row
e2e/table.sh esc   # nothing changes
e2e/stock.sh tab|esc   # a different table, row and columns, next to a second table with the same key
e2e/stock.sh stale     # Status is edited after the ghost appears: Tab writes nothing
e2e/p104.sh tab|esc  # the P-104 demo still works on the generic adapter
```
