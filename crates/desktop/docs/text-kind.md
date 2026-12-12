# Text change kind

Carry fills one or more labelled text fields in place. Before the user accepts, it shows ghost text over each field. A text change replaces each field's whole value. All data is fictional.

## Design

| Piece | Where | Platform |
| --- | --- | --- |
| `Field`, `Target::Text`, `Change`, `Adapter`, `execute` | the shared contract in [`plan.rs`](../../agent/src/plan.rs) and [`execute.rs`](../../agent/src/execute.rs) | any |
| `Text<F>`: label matching, `current`, `apply`, `holds` | [`crates/agent/src/text.rs`](../../agent/src/text.rs) | any |
| `Form` trait: `slots()` reads `{label, value, secure}`, `write(label, value)` sets one field | same file | any |
| `Accessibility` implements `Form` over an app or a selected window | [`src/native.rs`](../src/native.rs) | macOS, Linux, Windows |
| Ghost placement in a native app | [`src/macos/text.rs`](../src/macos/text.rs) | macOS |
| Ghost text panels | [`src/macos/ui/text.rs`](../src/macos/ui/text.rs) | macOS |
| `--offer <scenario.json>`: model-free harness for any kind | [`src/macos/offer.rs`](../src/macos/offer.rs) | macOS |

`Text<F>` holds all of the logic, so it is tested offline against an in-memory form in [`crates/agent/tests/text.rs`](../../agent/tests/text.rs), through the shared executor. The macOS form only reads and writes.

- **Matching.** Labels are compared after trimming, dropping a trailing `:` and ignoring case, so `Subject` matches `Subject:`. A label that matches no field (`Unmatched`), more than one field or a label listed twice (`Ambiguous`), or a secure field (`Secure`) is an adapter error, reported as `Failed`, and nothing is written. A change of another kind is `NotText`.
- **`before`.** Each `Field` states the value it expects to replace. `None` means the field must be empty. No state is kept between the offer and Tab, so a plan replays as plain data.
- **`current`** checks that every field still holds its `before` value.
- **`apply`** reads again and returns `false` without writing if any field changed since `current`. Otherwise it writes the fields in the order the change lists them.
- **`holds`** takes a fresh read and checks that every field equals its value. `\r\n` and `\r` count as `\n`, in `before` too. Nothing else is normalized.
- **`locate`** returns one `Option<Area>` per field, in field order, so one field that cannot be placed does not hide the others. A label that matches two fields is not placed.

## Accessibility API used for set-value

This uses agent-desktop at the rev pinned in `crates/desktop/Cargo.toml`, through the same command pipeline its CLI uses. Carry does not call `AXUIElementSetAttributeValue` itself.

1. `snapshot::run_with_context` reads the window of the change's `app` (or the focused window for `--text-probe`) with bounds, under a **1.5 s deadline**. It saves refs in a dedicated `carry-text` session so the user's own agent-desktop refs are left alone. Text fields are nodes whose role is `textfield`, which covers `AXTextField`, `AXTextArea`, `AXSearchField` and `AXSecureTextField`. A field's label is the first non-blank of its name, description or placeholder. A field with none of these is called `Body`.
2. `commands::get::execute` with `GetProperty::Value` takes a live `AXValue` read for each non-secure field, under a **0.8 s deadline**.
3. `commands::set_value::execute` performs `Action::SetValue`, which writes `kAXValueAttribute` when it is settable. The interaction policy is headless: no focus change, no synthetic typing.

**Slow or non-text windows are skipped, not fatal.** A large non-text front window (a terminal, a browser) used to fail the probe with agent-desktop's `locator_deadline_exhausted`. Reads are now bounded, and the probe and `--offer` treat a failed read as "not placeable yet": they print `Skipping …` once and keep polling until their 30 s limit. Inside the executor a failed read is still an adapter error, so Tab never writes on a guess.

## `--offer <scenario.json>`

Loads `expected` from a scenario file (the same format as `crates/agent/tests/fixtures/*.json`). It must be a `Proposal::Offer` with typed `changes`.

1. Picks an adapter for each change by target kind and `app`. Text changes get `Text<Accessibility>` scoped to that app; cells in `Numbers` get the Numbers table adapter on the front document. A change with no adapter fails before anything is shown.
2. Waits up to 30 s for the app of the first in-place change to be frontmost and placeable, then shows ghost text over each placed field and a chip: `Tab accept · Esc dismiss`, one `+ also: …` line per other change, and the run count.
3. Tab runs `Approval::accept_changes` from `Trace::scenario` (recheck all, apply and read back in order, then reread every earlier change that was written, also after a later failure) and shows the receipt from `carry_agent::receipt()`. It prints `<app>: <summary> · <Applied>` per change and the receipt title.
4. Esc dismisses: it prints `Dismissed`, records the dismissal and writes nothing. Expiry prints `Timed out`. A click, another key or switching apps prints `Interrupted` and leaves acceptance unscored. None of them write.

Fixture: [`textedit-reminder.json`](../../agent/tests/fixtures/textedit-reminder.json), an INV-2041 reminder into an empty TextEdit document.

## Ghost text

`ui::ghost_text(&[(Area, &Field)], mtm)` opens one click-through, non-activating panel per field. Each panel uses the ghost-cell style (`#EEF0FF` tint at 0.94 alpha, `#4F46E5` border) with indigo text, or slate grey for a `guessed` field. A wrapping label handles multi-line text. Font size is `0.55 × height`, clamped to 11–16 pt, for fields shorter than 36 pt, and 13 pt for text areas. The chip sits below the field, or above it when it would leave the screen.

## Known limits

- **No `AXValue`.** Fields that do not expose a settable `AXValue` cannot be filled, and the write fails. These include web-based compose bodies (Mail's message body is an `AXWebArea`), some Electron apps and custom text views.
- **Labels.** A label comes only from the node's own name, description or placeholder. Two unlabelled areas are both called `Body`, so the change is refused as ambiguous.
- **Rich text.** Writing `AXValue` replaces the whole field with plain text and drops formatting.
- **Edits during the offer** make `current` fail, so the executor stops before writing. Reshaping ghost text as the user types is not built.

## Live check

```sh
e2e/text.sh tab   # Tab fills the TextEdit document and reads it back
e2e/text.sh esc   # Esc leaves it empty
```

By hand: open an empty TextEdit document, run `carry-desktop --offer crates/agent/tests/fixtures/textedit-reminder.json`, focus TextEdit, then press Tab or Esc. `--text-probe` still shows fictional ghost text over up to three empty fields of the focused window for 10 s and never writes.
