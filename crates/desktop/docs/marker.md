# Cursor and Tab marker

Carry draws a suggestion as two things. Nothing else appears on screen: no chips, cards or receipt cards.

1. **Ghost value.** Grey text (`#9AA0B2`) sits where the value would go: in a cell, a text field or a text box. For a file it appears as faint `→ destination` text after the file name on its selected row. A cell that already holds a value gets a white backing so the old text doesn't show through. A single-line field gets an inset white capsule, which hides its placeholder but also its caret. A guessed cell value is followed by a small amber `?`.
2. **One marker.** A rounded kite cursor (path `M5 4.4 L18.6 10.2 L12.2 12.3 L9.6 18.6 Z` in a 24 pt box, round join, white outline, soft shadow, 18 pt on screen) has a white pill to its right, centred on it. The pill is white at 92% with a 0.5 pt hairline and holds a `⇥` icon and the word `tab` in the system font at 10.5 pt, weight medium.

The cursor fill, the `⇥` icon and the `tab` text all use the **cursor colour**. Users pick one of six presets under **Cursor colour** in the menu-bar shell: Slate `#8A90A6` (the default), Coral `#FF6B5E`, Iris `#8B7CF6`, Tangerine `#FF9F1C`, Sky `#38BDF8` and Ink `#2B2D33`. The list lives only in `carry_desktop::marker::Colour`. The choice is stored under the `CursorColour` key in the user defaults of `carry-desktop`, and every new marker reads it. An unknown or missing value falls back to Slate.

## Placement

Placement is pure geometry in [`src/marker.rs`](../src/marker.rs), covered by [`tests/marker.rs`](../tests/marker.rs).

| Spot | Marker |
| --- | --- |
| Cell | Just after the ghost value, centred vertically in the cell. In a short row the marker shrinks so it never covers a neighbouring row. A row of several cells gets one marker, at the last cell. |
| Text box (36 pt or taller) | At the bottom of the box, under the caret, which sits where the ghost text starts |
| Form field (shorter than 36 pt) | After the field's ghost value, with the tip at 70% of the field's height, so the pill hangs below the field |
| File | After the `→ destination` text on the file's row |

If nothing can be located, a bare marker appears near the top centre of the screen, so Tab is never captured without a visible sign.

## Keys

- **Tab** accepts. With several form fields, Tab accepts the current field, turns its ghost dark and moves the marker to the next field (`Marker at stop 2 of 2` in the log). The last Tab writes every field through the shared executor at once, with the usual precheck and read-back. Esc part-way through writes nothing.
- **Esc** dismisses. Typing, clicking or switching apps ignores the suggestion.
- **⌘↵** accepts every row of a multi-row table offer. It has no hint on screen.

## Talk

While a talk key is held, the pill shows `● listening` in the cursor colour. The transcript then appears briefly as grey text in the pill. See [Talk to Carry](talk.md).

## After Tab

- **Verified:** the `⇥ tab` in the pill becomes `✓` in the cursor colour. The ghost fades at once, because the real value is now in place, and the marker fades 0.6 s later.
- **Not verified or stale:** the cursor and the pill's `×` turn amber (`#E08A00`). Ghost and marker stay for 1.2 s, then fade. Nothing is written when the context changed.

The full receipt (`carry_agent::receipt()`) goes only to the terminal and to **Recent** in the menu-bar shell. Each Recent entry has a submenu with the receipt lines, or the receipt title when there are none.

## Code

- [`src/macos/ui/marker.rs`](../src/macos/ui/marker.rs) draws the marker and runs an `Offer`: hold keys, step through the stops, settle.
- [`src/macos/ui/ghost.rs`](../src/macos/ui/ghost.rs) draws the ghost values.
- `offer::shown` in [`src/macos/offer.rs`](../src/macos/offer.rs) turns a located change into ghosts and marker stops. `--offer`, `--suggest`, `--both`, the menu-bar shell and the live loop all use it.
