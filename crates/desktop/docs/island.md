# Carry island

The island is Carry's one pop-up. It is a dark capsule under the notch that answers explicit requests, asks clarification questions and hosts the chat field. Offers still appear as the [ghost and marker](marker.md) in the app, and only Tab applies them.

## Activation

| Control | Effect |
| --- | --- |
| **Carry active** (menu, check mark) | On: Carry watches workflows and learned routines and offers at the right moment. Off: nothing is captured, polled or offered. It replaces Pause/Resume. **Pause for 1 hour** stays and also turns it off until the hour ends. |
| **Tap right ⌥** (shorter than `HOLD_MS`, 250 ms) | Opens the island with the chat field, or closes it. This works while Carry is inactive, so you can still ask explicitly. |
| **Hold right ⌥** | Talk, as in [Talk to Carry](talk.md). The island shows the waveform and the transcript. |
| **Carry remembers** (menu) | Lists every rule in [memory](../../agent/README.md#memory) in plain words. ✕ forgets one, **Forget all** forgets every rule. |

Draw mode is hidden for now. It comes back with `defaults write carry-desktop CarryDraw -bool true`, which adds **Draw mode** to the menu and `✎ Draw` to the chat (see [Draw](#draw)).

The key is the `TalkKey` setting. `carry_desktop::talk::Press` decides tap or hold; `Island::press` maps it.

## Placement

`carry_desktop::island::place` is pure geometry, covered by [`tests/island.rs`](../tests/island.rs). With a notch (`NSScreen.safeAreaInsets.top > 0` and both `auxiliaryTopLeftArea` and `auxiliaryTopRightArea`), the island centres on the gap between the two areas, at least as wide as the notch, 6 pt under the inset. Without a notch it centres on the main screen, 6 pt under the menu bar. It never leaves the screen.

## Look

Near-black `#111317`, radius 14, a 0.5 pt white hairline at 14%, white text and a muted `#9AA0B2` second line. The [cursor colour](marker.md) is the only accent: the waveform, the status dot, the `⇥ tab to apply` hint, question numbers and the ✓. Ink falls back to the muted grey, which stays visible on black. Size changes animate with the window frame, and not at all under Reduce Motion. The panel is non-activating, so the front app keeps focus. Only the chat field takes key focus, and focus returns to the app when the chat sends or closes.

## States

`carry_desktop::island::Island` is the state machine.

| State | Shows | Leaves |
| --- | --- | --- |
| compact | `Carry · watching` or `Carry · paused` | tap, talk, a request |
| chat | Text field and `↵ send · esc close` | Enter sends; Esc or a tap closes |
| listening | Waveform and the live or partial transcript | release |
| thinking | `Thinking…` and the request | answer, question or unclear |
| answer | One or two lines, e.g. `Set 3 rows to Vendor review` · `Queue · Numbers`, and `⇥ tab to apply` | Tab → done; Esc → compact |
| question | The question and up to nine numbered choices | a click or 1–9 continues; Esc cancels |
| unclear | `Didn't catch that` | collapses after 1.8 s |
| done | ✓ and the receipt title | collapses after 2.4 s |

`island::answer` writes the answer lines from the offered changes. Workflow, learned and remembered offers keep to the marker; the island answers explicit requests only.

## Remember and forget

- **Remember.** "remember: new vendors go to Vendor review", typed or spoken with a row selected, shows `Remember New vendor → Vendor review` and `Category → Queue · <table> · Numbers` in the answer state, with a bare marker. Tab stores the rule and shows `✓ Carry remembers`. Esc stores nothing. `island::remembered` writes the lines.
- **List.** "what do you remember?" (also `carry remembers`, `show memory`, `forget …`) shows the question state: `Carry remembers · pick one to forget`, each rule as `✕ <rule>`, and `Forget all` last. A click or 1–9 forgets. `island::recalls`, `island::remembers` and `island::forgotten` hold the wording and the choice.

## Chat and questions

Enter sends the text as a `Request` through `carry_desktop::island::ask`, with the same focus as speech. The rest of the path is shared: the grammar runs first, the model only with `CARRY_TALK_MODEL=1`, and Langfuse gets no text.

Before the request, `island::clarify` checks a table focus that names no column, for example several columns selected or whole rows drawn. A column named in the request wins. Otherwise, if the value already appears in exactly one column, that column is used. If not, the island asks `Which column gets <value>?` with the candidate columns. `Asked::choose` continues the same request. Clarification questions from the demo paths (`Decision::Ask`, `--preview`) go to the island as well. They don't print as numbered lists anymore.

## Draw

Draw mode is off unless the `CarryDraw` default is set. `carry_desktop::draw::enabled` reads it. The overlay and its element reads stay in the code so the mode can return without a rewrite.

Draw mode puts a transparent panel over the main screen. It catches the mouse and draws strokes in the cursor colour. Marked elements get a light tint. On entering draw mode, Carry reads the front app once:

| App | Elements | Source |
| --- | --- | --- |
| Numbers | Cells, as row key · column | The front table's survey and `locate::layout`, the same geometry as ghost placement |
| Finder | Rows, as file names | Accessibility rows and their name text |
| Other apps | Fields, as labels | Accessibility text fields, as for forms |

`carry_desktop::draw` maps each finished stroke to elements, covered by [`tests/draw.rs`](../tests/draw.rs). A closed stroke (the ends within 30 pt or 35% of its size) marks every element whose centre lies inside it. An open stroke marks what it crosses, and a dot marks what is under it. Strokes add up without duplicates.

The next request, spoken or typed, uses the marks as its `Focus` and leaves draw mode. With files, select them in Finder instead: the Finder selection is a `Focus::Files` (see [Talk to Carry](talk.md#intent-and-the-coordinator)). Marked cells become `Focus::Table` with their row keys, and with the column when every mark shares one. A marked field becomes `Focus::Form` with that field. "Set these to Vendor review" with three Queue cells circled is the same request as three cells selected ([`tests/ask.rs`](../tests/ask.rs)). Marked files have no request focus. Strokes and names stay in the process. The log prints element names and geometry only while drawing.

## Code

- [`src/island.rs`](../src/island.rs): placement, states, answer lines, clarification, the remember and forget wording, and the request builder.
- [`src/draw.rs`](../src/draw.rs): strokes, hit-testing, and marks → `Focus`.
- [`src/macos/island/`](../src/macos/island/mod.rs): the panel (it can become key only while the chat is open), the shared `Front`, and a key tap that exists only during a question or draw mode and takes 1–9 and Esc.
- [`src/macos/draw/`](../src/macos/draw/mod.rs): the overlay and the per-app element read.
- [`src/macos/shell/live.rs`](../src/macos/shell/live.rs): `submit` (focus → clarify → `Coordinator::request`), and the answer and done updates.

The live checks are [`e2e/island.sh`](../../../e2e/island.sh) and, for remember and forget, [`e2e/memory.sh`](../../../e2e/memory.sh).
