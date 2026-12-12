# Carry island

The island is Carry's one pop-up. Carry lives inside the hardware notch: a pure black shape that grows out of it. Expanded, it is a small chat with Carry: it answers explicit requests, asks clarification questions inline and hosts the chat field. Offers still appear as the [ghost and marker](marker.md) in the app, and only Tab applies them.

## Activation

| Control | Effect |
| --- | --- |
| **Carry active** (menu, check mark) | On: Carry watches workflows and learned routines and offers at the right moment. Off: nothing is captured, polled or offered. It replaces Pause/Resume. **Pause for 1 hour** stays and also turns it off until the hour ends. |
| **Chat with Carry…** (menu) or a **click on the notch** | Opens the chat. Neither closes it; Esc does. A click does nothing while Carry listens or thinks. |
| **Tap right ⌥** (shorter than `HOLD_MS`, 250 ms) | Opens the chat, or closes it. After a reply, miss or done it opens the chat to answer. This works while Carry is inactive, so you can still ask explicitly. |
| **Hold right ⌥** | Talk, as in [Talk to Carry](talk.md). The island shows the waveform and the transcript. |
| **Carry remembers** (menu) | Lists every rule in [memory](../../agent/README.md#memory) in plain words. ✕ forgets one, **Forget all** forgets every rule. |

Draw mode is hidden for now. It comes back with `defaults write carry-desktop CarryDraw -bool true`, which adds **Draw mode** to the menu and `✎ draw` to the chat (see [Draw](#draw)).

The key is the `TalkKey` setting. `carry_desktop::talk::Press` decides tap or hold; `Island::enter(Entry::Tap | Menu | Click)` maps the ways in.

If the key watcher can't hear the key (no Input Monitoring), live mode keeps running. The chat hint and the menu then read `Allow Input Monitoring to use right ⌥`, and both open `Privacy_ListenEvent`. Carry retries the watcher every 2 s and switches the hint back once it hears the key. The Permissions window lists **Input Monitoring · talk key** and the **Talk key** itself.

## Placement

`carry_desktop::notch` is the pure shape and layout, covered by [`tests/notch.rs`](../tests/notch.rs). `Cutout::of` reads the camera from `NSScreen.safeAreaInsets.top` and the gap between `auxiliaryTopLeftArea` and `auxiliaryTopRightArea`.

- The shape is flush with the top edge and centred on the notch, with square top corners and rounded bottom corners. It is always at least as wide as the notch.
- Short content sits in the **ears** left and right of the camera, at menu-bar height. Both ears are as wide as the wider one, so the shape stays centred. Longer content drops **below** the notch. Nothing is drawn over the camera.
- Without a notch (an external display or an older Mac), the same shape hangs from the top centre at menu-bar height, and the two ears join into one row.
- It never leaves the screen.

The window sits above the menu bar (`NSStatusWindowLevel`), borderless and non-activating, on every Space. Only its painted shape takes clicks. Hover is polled from the pointer position, so the front app keeps focus.

## Look

Pure black `#000`, text `#F2F2F4`, secondary `#9A9CA4` and `#B9BBC2`, inner pills `#1C1D21`, your chat bubbles `#1F2026`. The [cursor colour](marker.md) (the `CursorColour` default, Slate `#8A90A6` unless changed) is the only accent: the dot, the cursor glyph, the waveform, the `⇥ tab` pill, choice numbers, progress and the ✓. Ink falls back to the secondary grey, which stays visible on black. Size changes animate over 0.32 s with ease-out, and not at all under Reduce Motion. Only the chat field takes key focus, and focus returns to the app when the chat sends or closes.

## States

`carry_desktop::island::Island` is the state machine; `notch::face` turns it into what each ear and the area below show.

| State | Left ear | Right ear | Below | Leaves |
| --- | --- | --- | --- | --- |
| watching | — | accent dot (about 30 pt wider than the notch) | — | tap, click, menu, talk, a request |
| paused (Carry active off) | — | hollow grey ring | — | the same |
| hover (pointer over the notch) | cursor glyph | `⌥ talk · tap to chat` (`tap to chat` without Input Monitoring) | — | a click opens the chat |
| listening | 5-bar waveform | timer `0:03` | the live transcript, one line | release |
| thinking | cursor glyph | three quiet dots | — | answer, question, reply or miss |
| answer | cursor glyph | — | bold line, secondary line (`column · app`), `⇥ tab` pill | Tab → done; Esc → watching |
| question | cursor glyph | — | the question, pills `1 …` to `N …` and `esc · skip`; long choices (such as remembered rules) take a row each and truncate | a click on a pill or 1–9 continues; Esc cancels |
| reply, miss | cursor glyph | — | the answer layout without the pill; a miss splits its line at ` — ` into bold and secondary and adds `Open Settings →` when a pane helps | collapse after 4 s |
| done | short count (`3 changes`, from the first number in the receipt) | ✓ (× if unverified) | — | back to watching after `DONE_MS` (1 s) |
| background job | `VM` | progress ring and `4/12` | — | the job finishes |
| operator running | `Step 4` or `VM` at startup | progress ring and count, or `…` without a total | `Press Save` with a **Stop** pill | Clicking Stop stops the job. A verified result opens an answer for approval. |
| operator waiting | cursor glyph | — | `Waiting for you: Send?` with **Approve** and **Stop** pills | Only a click on Approve continues and a click on Stop stops. While a job works or waits Carry listens to no global key, so Tab, Shift+Tab, a held Tab and Esc typed in another app reach that app and never answer the gate ([scenarios](../tests/job_keys.rs)). A Stop in the same batch takes priority. |
| chat | cursor glyph | — | 460 × 300: the last turns (your bubbles right, Carry left), `clear`, `✎ draw` with `CarryDraw`, and `Ask Carry…  hold ⌥ to talk` | Enter sends and returns focus to the app; Esc or a tap closes |

There is no `Carry · watching` label anymore. The log still names every state (`Island: watching`, `Island: hover`, `Island: answer · …`), and clickable parts log `Island button: <what> x y w h` for the live checks.

`island::working_line` and `island::waiting_line` write the operator's progress and gate lines. An operator result reuses the answer state with `N changes ready · ⇥ tab` and the goal.
`island::answer` writes the answer lines from the offered changes. Workflow, learned and remembered offers keep to the marker; the island answers explicit requests only.

## Remember and forget

- **Remember.** "remember: new vendors go to Vendor review", typed or spoken with a row selected, shows `Remember this rule` and `Category New vendor → Queue Vendor review` in the answer state, with a bare marker. Tab stores the rule and shows `✓ Carry remembers`. Esc stores nothing. `island::remembered` writes the lines.
- **List.** "what do you remember?" (also `carry remembers`, `show memory`, `forget …`) shows the question state: `Carry remembers · pick one to forget`, each rule as `✕ <rule>`, and `Forget all` last. A click or 1–9 forgets. `island::recalls`, `island::remembers` and `island::forgotten` hold the wording and the choice.

### Preview

`carry-desktop --notch-preview <dir>` paints every state offscreen into PNGs, once on a simulated 14-inch notch (1512 × 982, inset 38, camera 662–850) and once on a display without a notch. A dashed red outline marks the camera. It opens no window.

## Conversation

`island::History` keeps the last `TURNS` (6) turns, oldest first. The chat shows the newest at the bottom, above the input row, and cuts older turns that no longer fit at the top. Typed and spoken requests become **You** turns (`Turn::You`, right-aligned bubbles). Carry's turns are `Answer`, `Question` (an open question shows its choices as pills below the notch), `Reply`, `Missed` and `Done` (✓ or × and the receipt title). A partial transcript is not a turn. **Clear** empties the history and keeps the chat open. Collapsing the island keeps it.

The history lives in process memory only. It is never written to disk, logged or sent to Langfuse. The log prints turn kinds (`Chat turns: you · answer · done`), never their text.

### Replies

`Intent::Reply { text }` comes from the same `request::hear` call site as Do and Correct, and never produces changes. The grammar has canned replies: "hello", "can you hear me" or "are you there" → `Yes, I hear you.`; "help" or "what can you do" → a usage line. With `CARRY_TALK_MODEL=1` the model may answer greetings, help and capability questions with one short sentence (at most 240 characters), still from names only. `Coordinator::reply()` hands it to the island once. A greeting needs no selection.

### Misses

`island::Miss` says what went wrong instead of one `Didn't catch that`:

| Miss | Line | Button |
| --- | --- | --- |
| `Silence` | I didn't hear anything — check Microphone, Speech Recognition and Dictation language | Microphone settings |
| `Failed` | The recognizer's error, e.g. `Speech took too long` | — |
| `Unknown` | I heard "…" but don't know what to do — try "set Queue to Vendor review" | — |
| `Unselected` | Select rows first | — |
| `Offline` | Download English (US) under Keyboard → Dictation | Keyboard settings; said once per run, later as `Failed` |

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

- [`src/island.rs`](../src/island.rs): states, the history, misses and hints, answer lines, clarification, the remember and forget wording, and the request builder.
- [`src/notch.rs`](../src/notch.rs): the cutout, faces (what each ear and the area below show) and the layout.
- [`src/draw.rs`](../src/draw.rs): strokes, hit-testing, and marks → `Focus`.
- [`src/macos/island/`](../src/macos/island/mod.rs): the panel (it can become key only while the chat is open), the painted notch view, the offscreen preview, the shared `Front`, and a key tap for questions, drawing and active operator jobs. It takes Esc, 1–9 for choices and Tab at the operator gate.
- [`src/macos/draw/`](../src/macos/draw/mod.rs): the overlay and the per-app element read.
- [`src/macos/shell/live.rs`](../src/macos/shell/live.rs): `submit` (focus → clarify → `Coordinator::request`), and the answer and done updates.

The live checks are [`e2e/island.sh`](../../../e2e/island.sh), [`e2e/chat.sh`](../../../e2e/chat.sh) and, for remember and forget, [`e2e/memory.sh`](../../../e2e/memory.sh). The scenarios are in [`tests/island.rs`](../tests/island.rs), [`tests/notch.rs`](../tests/notch.rs), [`tests/chat.rs`](../tests/chat.rs) and [`tests/memory.rs`](../tests/memory.rs).
