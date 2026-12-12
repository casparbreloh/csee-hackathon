# File change kind

Carry moves one file from one folder to another for any `Target::File { name, from, to }`. All data in the scenarios is fictional.

## Design

| Piece | Where | Platform |
| --- | --- | --- |
| `Root`, `Move`: binding, `current`, `apply`, `holds` | [`src/filing.rs`](../src/filing.rs) | macOS and Linux |
| `Finder`: a `Move` plus selection, placement and reveal | [`src/macos/finder.rs`](../src/macos/finder.rs) | macOS |
| `offer::adapter` returns `Finder` for every `Target::File` in Finder, for `--offer`, `--suggest` and the menu-bar shell | [`src/macos/offer.rs`](../src/macos/offer.rs) | macOS |

`Move` is tested offline in [`tests/file_moves.rs`](../tests/file_moves.rs) through the shared executor, with two scenarios: [`finder-take.json`](../tests/fixtures/finder-take.json) moves `Take-23.wav` from `Imports` to `Voices`, and [`finder-lease.json`](../tests/fixtures/finder-lease.json) moves `Lease 14 Elm St.pdf` from `Inbox/Contracts` to `Signed/2026`. [`tests/routine_files.rs`](../tests/routine_files.rs) runs the routine in [`routine-finder.json`](../tests/fixtures/routine-finder.json) through `preview::accept` with the same adapter.

- **Root.** `from` and `to` are folders relative to a configured root. `--offer` uses `CARRY_FILE_ROOT`, or the home folder if it is unset. `""` names the root itself.
- **Binding.** `Root::bind(change)` resolves both folders from the held root descriptor, one component at a time and without following symlinks. It opens the file the same way, requires a regular file and records its identity and a content fingerprint. An absolute path, `.`, `..`, an empty component, a `/` in the name, a symlink anywhere on the way, a missing file or folder, or the same folder on both sides is an error. A bound `Move` refuses every other change.
- **`current`.** Both held folders are still at their paths, the destination name is free, the file's content still matches the fingerprint and the source entry is still the held file. The entry check comes last.
- **`apply`** checks again and renames with `NOREPLACE`. An occupied destination or a missing source returns `false` and moves nothing.
- **`holds`** runs the same check in reverse: the held file under the destination name, the source name free and the content unchanged.

`Finder` adds two things on macOS.

- **Placement.** The offer is shown while the front Finder selection is exactly the bound file, checked by identity, not by name. Faint `→ destination` text follows the file name on its row, with the [marker](marker.md) at its end.
- **Reveal.** After a successful move, Finder shows the file in its new folder, but only if the file was selected in the frontmost Finder window at Tab. A move that goes with a change in another app leaves that app in front.

## Limits

- The fingerprint reads the whole file at binding and at every check. Very large files are slow.
- Edits that happen after the final check can still travel with the rename. The read-back then reports the move as unverified.
- Only regular files move. Folders, packages and aliases are refused.
- `--offer` binds the file when the offer is staged, so an edit before Tab stops the move. `--suggest` builds adapters only at Tab, after it rereads the routine snapshot, so the fingerprint covers only the time from Tab to the rename.
- The P-104 demo creates `Intake` and `Vendor review` under a fresh `Carry-…` temporary root, so the folder names equal the route that `Offer::bind` checks.

## Live check

```sh
e2e/file.sh tab|esc|stale take   # Take-23.wav: Imports → Voices
e2e/file.sh tab|esc|stale lease  # Lease 14 Elm St.pdf: Inbox/Contracts → Signed/2026
e2e/file.sh suggest take         # the same move offered by a routine through --suggest
```

`stale` appends to the file after the offer appears. Tab must then report `Something changed. Nothing was done.` and leave the file where it was.
