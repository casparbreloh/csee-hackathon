# Carry island

The island is Carry's one pop-up. Carry lives inside the hardware notch: a pure black shape that grows out of it. Expanded, it is a small chat with Carry: it answers explicit requests, asks clarification questions inline and hosts the chat field. Offers still appear as the [ghost and marker](marker.md) in the app, and only Tab applies them.

## Activation

| Control | Effect |
| --- | --- |
| **Carry active** (menu, check mark) | On: Carry watches workflows and learned routines and offers at the right moment. Off: nothing is captured, polled or offered. It replaces Pause/Resume. **Pause for 1 hour** stays and also turns it off until the hour ends. |
| **Chat with Carry…** (menu) or a **click on the notch** | A click toggles: it opens the chat from the idle notch and closes every open state (chat, answer, reply, miss, question, done) back to watching. In the chat only the notch row toggles, so clicks in the field and the turns don't close it. A click does nothing while Carry listens or thinks. Esc closes the focused chat. |
| **Tap right ⌥** (shorter than `HOLD_MS`, 250 ms) | Opens the chat, or closes it. After a reply, miss or done it opens the chat to answer. This works while Carry is inactive, so you can still ask explicitly. |
| **Hold right ⌥** | Talk, as in [Talk to Carry](talk.md). The island shows the waveform and the transcript. |
| **Carry remembers** (menu) | Lists every rule in [memory](../../agent/README.md#memory) in plain words. ✕ forgets one, **Forget all** forgets every rule. |

The key is the `TalkKey` setting. `carry_desktop::talk::Press` decides tap or hold; `Island::enter(Entry::Tap | Menu | Click)` maps the ways in.

If the key watcher can't hear the key (no Input Monitoring), live mode keeps running. The chat hint and the menu then read `Allow Input Monitoring to use right ⌥`, and both open `Privacy_ListenEvent`. Carry retries the watcher every 2 s and switches the hint back once it hears the key. The Permissions window lists **Input Monitoring · talk key** and the **Talk key** itself.

## Placement

`carry_desktop::notch` is the pure shape and layout, covered by [`tests/notch.rs`](../tests/notch.rs). `Cutout::of` reads the camera from `NSScreen.safeAreaInsets.top` and the gap between `auxiliaryTopLeftArea` and `auxiliaryTopRightArea`.

- The shape is flush with the top edge and centred on the notch, with square top corners and rounded bottom corners. It is always at least as wide as the notch.
- Short content sits in the **ears** left and right of the camera, at menu-bar height. Both ears are as wide as the wider one, so the shape stays centred. Longer content drops **below** the notch. Nothing is drawn over the camera.
- Without a notch (an external display or an older Mac), the same shape hangs from the top centre at menu-bar height, and the two ears join into one row.
- It never leaves the screen.
- `Cutout::of` snaps the camera outward to device pixels with `Display::scale` (the backing scale), and ears are whole points, so both sides of the shape extend past the camera by the same number of pixels.

The window sits above the menu bar (`NSStatusWindowLevel`), borderless and non-activating, on every Space. Only its painted shape takes clicks. Hover is polled from the pointer position, so the front app keeps focus.

## Look

Pure black `#000`, text `#F2F2F4`, secondary `#9A9CA4` and `#B9BBC2`, inner pills `#1C1D21`, your chat bubbles `#1F2026`. The [cursor colour](marker.md) (the `CursorColour` default, Slate `#8A90A6` unless changed) is the only accent: the dot, the cursor glyph, the waveform, the `⇥ tab` pill, choice numbers, progress and the ✓. Ink falls back to the secondary grey, which stays visible on black. Size changes animate over 0.32 s with ease-out, and not at all under Reduce Motion. Only the chat field takes key focus, and focus returns to the app when the chat closes.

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
| reply, miss | cursor glyph | — | the answer layout without the pill; a miss splits its line at ` — ` into bold and secondary and adds `Open Settings →` when a pane helps | collapse after 4 s, only when the chat is closed (a spoken request) |
| done | short count (`3 changes`, from the first number in the receipt) | ✓ (× if unverified) | — | back to watching after `DONE_MS` (1 s) |
| background job | `VM` | progress ring and `4/12` | — | the job finishes |
| operator running | `Step 4` or `VM` at startup | progress ring and count, or `…` without a total | `Press Save` with a **Stop** pill | Clicking Stop stops the job. A verified result opens an answer for approval. |
| operator waiting | cursor glyph | — | `Waiting for you: Send?` with **Approve** and **Stop** pills | Only a click on Approve continues and a click on Stop stops. While a job works or waits Carry listens to no global key, so Tab, Shift+Tab, a held Tab and Esc typed in another app reach that app and never answer the gate ([scenarios](../tests/job_keys.rs)). A Stop in the same batch takes priority. |
| chat | cursor glyph | — | 460 × 300: the last turns (your bubbles right, Carry left), `clear`, and `Ask Carry…  hold ⌥ to talk` | Enter sends and keeps the chat open; Esc, a tap or a click on the notch closes |

There is no `Carry · watching` label anymore. The log still names every state (`Island: watching`, `Island: hover`, `Island: answer · …`), and clickable parts log `Island button: <what> x y w h` for the live checks.

`island::working_line` and `island::waiting_line` write the operator's progress and gate lines. An operator result reuses the answer state with `N changes ready · ⇥ tab` and the goal.
`island::answer` writes the answer lines from the offered changes. Workflow, learned and remembered offers keep to the marker; the island answers explicit requests only.

## Remember and forget

- **Remember.** "remember: new vendors go to Vendor review", typed or spoken with a row selected, shows `Remember this rule` and `Category New vendor → Queue Vendor review` in the answer state, with a bare marker. Tab stores the rule and shows `✓ Carry remembers`. Esc stores nothing. `island::remembered` writes the lines.
- **List.** "what do you remember?" (also `carry remembers`, `show memory`, `forget …`) shows the question state: `Carry remembers · pick one to forget`, each rule as `✕ <rule>`, and `Forget all` last. A click or 1–9 forgets. `island::recalls`, `island::remembers` and `island::forgotten` hold the wording and the choice.

### Preview

`carry-desktop --notch-preview <dir>` paints every state offscreen into PNGs, once on a simulated 14-inch notch (1512 × 982, inset 38, camera 662–850) and once on a display without a notch. A dashed red outline marks the camera. It opens no window.

## Conversation

`island::History` keeps the last `TURNS` (6) turns, oldest first. The chat shows the newest at the bottom, above the input row, and cuts older turns that no longer fit at the top. Typed and spoken requests become **You** turns (`Turn::You`, right-aligned bubbles). Carry's turns are `Answer`, `Question` (an open question shows its choices as pills below the notch), `Reply`, `Missed` and `Done` (✓ or × and the receipt title). A partial transcript is not a turn. Enter in the open chat clears the field, adds the **You** turn at once and keeps the focus. Three quiet dots (`Turn::Pending`, only in the face, never in the history) stand for Carry while it thinks. The answer, reply, miss, question or done that follows replaces them as a Carry turn; the chat does not collapse into a card. In the chat, a question takes a typed number or option name (`Island::pick`). Offers still show the ghosts and the marker in the app, and Tab applies them. **Clear** empties the history and keeps the chat open. Collapsing the island keeps it.

The history lives in process memory only. It is never written to disk, logged or sent to Langfuse. The log prints turn kinds (`Chat turns: you · answer · done`), never their text.

### Replies

`Intent::Reply { text }` comes from the same `request::hear` call site as Do and Correct, and never produces changes. The grammar has canned replies: "hello", "can you hear me" or "are you there" → `Yes, I hear you.`; "help" or "what can you do" → a usage line. With a model configured (default; `CARRY_TALK_MODEL=0` turns it off) the model may answer greetings, help and capability questions with one short sentence (at most 240 characters), still from names only. `Coordinator::reply()` hands it to the island once. A greeting needs no selection.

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

Enter sends the text as a `Request` through `carry_desktop::island::ask`, with the same focus as speech. The rest of the path is shared: the grammar runs first, the model whenever a key is configured unless `CARRY_TALK_MODEL=0`, and Langfuse gets no text.

Before the request, `island::clarify` checks a table focus that names no column, for example a selection spanning multiple columns or entire rows. A column named in the request wins. Otherwise, if the value already appears in exactly one column, that column is used. If not, the island asks `Which column gets <value>?` with the candidate columns. `Asked::choose` continues the same request. Clarification questions from the demo paths (`Decision::Ask`, `--preview`) go to the island as well. They don't print as numbered lists anymore.

### Seeing the front window

Text that goes to the context answer, not a clear command, carries one picture of the frontmost app's front window. [`carry_desktop::sight`](../src/sight.rs) decides; [`macos/shell/sight.rs`](../src/macos/shell/sight.rs) captures. The capture happens when the text is sent. It records that window alone (desktop-independent `ScreenCaptureKit` filter), so the island never covers it. It is at most 1280 px wide, JPEG at quality 0.6, and goes into the same single `answer()` call as the text context. It stays in memory; it is never written to disk, logs, Langfuse or checkpoints.

There is no picture when `CARRY_CHAT_SCREEN=0`, no model is configured, Carry itself is in front, the front app is on change capture's `DENIED_APPS`, or the focused element is an `AXSecureTextField`. Without Screen Recording permission Carry answers from text and appends "Allow Screen Recording so I can see your window." once per run. The status block tells the model `screen: front window shared with each question` or `screen: off, <reason>`, so "can you see my screen?" gets a true answer. `carry-desktop --glance` runs the same path once and prints the status, the size and the time, with no picture kept.

## Code

- [`src/island.rs`](../src/island.rs): states, the history, misses and hints, answer lines, clarification, the remember and forget wording, and the request builder.
- [`src/notch.rs`](../src/notch.rs): the cutout, faces (what each ear and the area below show) and the layout.
- [`src/macos/island/`](../src/macos/island/mod.rs): the panel (it can become key only while the chat is open), the painted notch view, the offscreen preview, the shared `Front`, and a key tap that exists only during a question and takes 1–9 and Esc. Operator jobs take no keys: their Approve and Stop pills are clicked.
- [`src/macos/shell/live.rs`](../src/macos/shell/live.rs): `submit` (focus → clarify → `Coordinator::request`), and the answer and done updates.

The live checks are [`e2e/island.sh`](../../../e2e/island.sh), [`e2e/chat.sh`](../../../e2e/chat.sh) and, for remember and forget, [`e2e/memory.sh`](../../../e2e/memory.sh). The scenarios are in [`tests/island.rs`](../tests/island.rs), [`tests/notch.rs`](../tests/notch.rs), [`tests/chat.rs`](../tests/chat.rs) and [`tests/memory.rs`](../tests/memory.rs).
