# Routing and evaluation

A demonstration pairs one request’s ordered events with its observed final queue. The model compares the current activity to the examples and can cite a previous request by ID. Rust resolves that citation, checks the destination against the adapter’s exact list and binds the offer to the current request. The model cannot supply an executable target or a new queue.

Keep `kind` first in every variant of the response schema. In live Luna replays, putting a citation before the decision led to missed offers. The offer cites a demonstrated request with `source_id`.

Use `Context::from_reader` or `MatchContext::from_reader` for JSON replay. The `replay` and `replay_match` commands require named JSON objects for each record, including nested events, examples and requests. Invalid input stops before client setup and returns a fixed error with no input text.

Use [purchase.json](tests/fixtures/purchase.json) as the input contract. Each example needs a distinct request ID, visible events for that ID and a final result. The latest event must name the selection exactly. Use one spelling of the selected ID throughout the activity and omit the current queue from the destinations. Carry rejects duplicate request IDs or destinations, including canonically equivalent Unicode spellings. Citations and queue permissions still require exact strings. Treat a demonstrated final queue as terminal for this single-step workflow. Invalid context yields `Wait` before the model call. Invalid model output is an error.

For model-backed routing, examples with the same ordered app and activity text must all lead to one permitted queue. Text comparison preserves case, spacing and event order with Unicode canonical equivalence. IDs identify the items and timestamps establish order. Carry compares all recent events for the selected item in order, even when other items appear in between. If that sequence matches a group exactly, only that group can supply the citation. Tag corrections with the affected item’s ID. An update on a different item cannot authorize a different route. If the exact group cannot support a move, Carry can still ask a question when other consistent groups support different permitted queues. With no available move or clarification it waits locally. The model sees the full history whenever it is called.

Live routes and description matching expect the OpenAI Responses format. A completed response must contain one completed assistant answer with text parts and no error or refusal. Reasoning may precede the answer if its status is absent, null or completed. A gateway that omits completion status or returns multiple messages fails this check. Carry records the attempted generation and any usage but excludes failed decisions from model latency scores.

Decision errors retain the HTTP status when available or the JSON error category for malformed answers. The agent discards response bodies, headers and request URLs from these errors.

A confirmed move requires an exact match on both ID and queue from a fresh read. A stale selection stops before the move. A missing, failed or mismatched read after a move means `Unverified`. Never automatically repeat a move to fix missing evidence.

For multiple desks, the first move or read that fails to verify stops later moves. After the last attempt, Carry reads each earlier desk once more in order, even if the last attempt failed. A failed confirmation marks only that desk `Unverified`. Feedback preserves the reason the route stopped. These sequential checks cannot guarantee an atomic snapshot across apps.

## Match categorical facts

`Matcher::select` returns a zero-based example index or `None`. A match grants no authority to act. The caller chooses how to interpret the facts.

- Use `Matcher::Identity` for canonical labels, codes and units. It compares values locally, preserving case and accepting canonically equivalent Unicode spellings.
- Use `Matcher::Description { client, model, identity: &[] }` for descriptive facts. It checks meaning with one model request, even for a literal match. Another example may mean the same thing, or the description may be tentative. A conflicting selection yields no match.
- For mixed facts, set `identity: &["shop", "code"]` to require both values to match locally using case-sensitive Unicode NFC equality. The caller supplies distinct, exactly spelled fact names outside the JSON. Unknown or repeated names yield no match. If every fact is an identifier, matching stays local.

Carry validates every row before filtering. If no examples qualify, it stays quiet. Otherwise the model receives only the remaining descriptive fields from the current facts and eligible examples, in order. Keep IDs, private data, paths and executable values out of those fields. The returned index always refers to the original examples.

For a settled selection with one explicit categorical value, `Trace::route_exact` takes the current request, its value, pairs of demonstrated values and completed requests, and the adapter’s supported destinations. It uses the same case-sensitive NFC comparison as mixed matching. Multiple distinct requests can support one route. Every matching result must name the same supported destination exactly. The offer counts only those matches. Invalid or conflicting evidence yields `Wait` without a model call. The adapter checks selection and freshness.

The replay reads one JSON object and prints a one-based `selection` or zero. This exact match prints `{"selection":2}` offline.

```sh
echo '{"current":{"drink":"tea"},"examples":[{"facts":{"drink":"coffee"}},{"facts":{"drink":"tea"}}]}' | cargo run --locked -p carry-agent --example replay_match
```

Replay defaults to identity matching. Opt in to description matching with `-- --live`, which loads credentials at startup. Repeat `--identity KEY` for each exact fact. In this example only the second row qualifies. The model sees just the drink names, and a confirmed match prints `{"selection":2}`.

```sh
echo '{"current":{"shop":"A","code":"X1","drink":"thé"},"examples":[{"facts":{"shop":"B","code":"X1","drink":"tea"}},{"facts":{"shop":"A","code":"X1","drink":"tea"}}]}' | cargo run --locked -p carry-agent --example replay_match -- --live --identity shop --identity code
```

Empty evidence, blank fields or irregular spacing, invisible characters, inconsistent keys and duplicate examples yield zero locally. Duplicate JSON keys in a fact map are rejected. Zero and out-of-range positions mean abstention. Malformed or incomplete replies fail the replay.

## Run the evaluation

From the repository root, run the offline suite with no credentials. It exercises the schema, decision guards, simulated desk, scoring and a loopback Langfuse receiver.

```sh
cargo test --locked -p carry-agent
```

See [shared model settings](../../README.md#shared-model-settings). The eight cases use seven model requests and simulate acceptance in memory. Conflicting examples resolve locally. It never operates the desktop.

```sh
cargo run --locked -p carry-agent --bin carry-evaluate
```

Each JSON line gives the case, expected and actual decisions, outcome, decision latency and trace ID. The last line summarizes the run. A mismatch, unexpected model use or omission, provider failure or configured export failure exits nonzero. Local waits record decision time and contribute no model latency sample. The [cases](src/bin/carry-evaluate/cases.rs) keep labels and desk faults out of the model input.

| Case | Expected decision | Expected after Tab |
| --- | --- | --- |
| New vendor | Vendor review | Verified |
| Same selection, reversed examples | Purchasing | Verified |
| Renewal | Purchasing | Verified |
| Missing category | Ask | No action |
| Editing or conflicting examples (two cases) | Wait | No interruption |
| Selection changed | Vendor review | Context changed |
| Readback failed | Vendor review | Unverified |

A perfect run has eight correct decisions and **three verified moves out of five simulated accepts**. The two remaining cases check that Carry withholds success. Ask is scored by decision kind. Review the wording separately. Scripted responses test the evaluator and cannot establish model accuracy.

## Replay typed routines

Pass one or more JSON files in replay order. Local exact matching needs no OpenAI credentials. Configured Langfuse export applies in either mode.

For description matching, put `--live` after `--routine`. Use only fictional data. List every private fact name with `--identity KEY` before the first file, for example `--routine --live --identity area --identity code sample.json`. Carry compares those fields locally and removes them from the request. The model can see every remaining fact in the current item and eligible examples. If all fields are identifiers, matching stays local.

Use each name once and spell it exactly as it appears in the current facts and every example in every file. An unknown or repeated name stops the entire batch before scoring or export. With valid options, incomplete or conflicting evidence can still earn a correct wait.

```sh
cargo run --locked -p carry-agent --bin carry-evaluate -- --routine crates/agent/tests/fixtures/routines/*.json
```

The [eight fictional fixtures](tests/fixtures/routines) should yield four offers, four waits and zero model calls. Compare each `-offer.json` with its `-wait.json`. One input changes in each pair.

| Target | Offer | Reason to wait |
| --- | --- | --- |
| Cells | Route a split spine to Repair | The examples do not cover ink stains |
| Text | Draft a reminder for a glazing class | The organizer already wrote a reminder |
| File | Move an interview recording to Voices | Voices is unavailable |
| Compound | Assign a pickup bin and copy the current print job’s envelope code | The code is missing, so neither edit is offered |

Each [fixture](tests/fixtures/routine.json) contains a `context` (`Routine`) and an `expected` proposal. Include only prior examples, fictional permissions and the snapshot at decision time. Use `{"kind":"wait"}` or an offer with at least one change. For offers, an optional top-level `source_id` names the expected example and must be visible under the same rules as a demonstration ID.

The evaluator parses every file with `RoutineCase::from_json` before replay. It reads both the fixture and the proposal as named objects directly from JSON bytes so duplicate fields fail. Use string tags and nonempty lists for each demonstration’s changes, cell columns, values and text fields.

An offer must match every app and target in order, including `before`, `guessed` and the citation if supplied. Wording and other plan metadata are ignored. Replay never accepts a preview or touches the desktop.

Use the one-based `ordinal` to locate a fixture. The input’s supported targets determine `target_kind` for offers and quiet cases alike. A single target produces a `decision_correct_cells`, `decision_correct_text` or `decision_correct_file` score. Several targets produce `decision_correct_compound`. No targets means only global scores apply. Every evaluation records `model_called` and elapsed `decision_ms`, including local and failed decisions. The latency mean still covers successful model responses only.

### Compare two builds

Run two previously built `carry-evaluate` executables on the same unchanged, independently labelled fixture files, in the same order. Keep the NDJSON even if a run exits nonzero on decision mismatches:

```sh
"$BASELINE_EVALUATOR" --routine crates/agent/tests/fixtures/routines/*.json > baseline.ndjson
"$CANDIDATE_EVALUATOR" --routine crates/agent/tests/fixtures/routines/*.json > candidate.ndjson
cargo run --locked -p carry-agent --bin carry-evaluate -- --compare baseline.ndjson candidate.ndjson
```

- The report shows correct decisions, missed offers, unwanted interruptions, errors, mean decision time, and fixture ordinals that improved or regressed. It rejects incomplete runs and mismatched row labels or target kinds. It cannot verify that the fixture contents were identical; use the same files for both runs.
- These fixtures cover Offer and Wait, not Ask or native execution. Keep Tab/read-back and Esc/no-write checks in [live E2E](../../e2e/README.md). For new cases from a captured run, take only the context available at decision time and author the expected result separately; don’t copy Carry’s recorded outcome as the answer.

## Live loop

`carry_agent::live` turns a workflow trigger from observation's `LiveSource` into a routine offer. A `RoutineTemplate` per workflow says how to build the `Routine` from the host's `Desk` reads, and the `Coordinator` owns the lifecycle: pending candidate, deadline, item switches, dedup, decision, fresh reads and Tab. See the [live loop guide](../desktop/docs/live-loop.md).

A live decision tries exact matching first. Only a miss can use an enabled description matcher. Both attempts share one measurement. If the fresh read fails or changes before display, `Trace::superseded()` is true and the offer receives no acceptance score. A new item or an interruption while the marker is visible also ends the offer without scoring it.

## Learn from repetition

`carry_agent::learn` turns the user's own repeated edits into routines, without a workflow file or a routine template. Two consistent examples on different items are enough. The third similar item gets an offer.

- **Input:** `ObservedEdit { at_ms, app, item: ItemKey, target: Target }`. The `target` is a `Cells`, `Text` or `File` target with `before` values.
  - For a table row, the `ItemKey` is the row key and must equal `target.row`.
  - For a form, the key names the window or document and its field set.
  - For a file, the key is the name stem and must match `target.name`.
  - `History::record` rejects an edit whose key names another item.
- **History:** `History` holds the last `History::CAPACITY` edits of a session, in memory only. Edits on the same item merge from the first `before` to the last `after`. A value the user reverted drops out, so repeating work on one item counts once.
- **Shapes:** examples group by app and shape.
  - Cells: the table and the set of edited columns.
  - Text: the set of field labels, compared like `same_label`.
  - File: the from-folder and the to-folder.
- **Landing:** `History::learned(&Landing)` returns a `Learned` routine only when all of these hold:
  - exactly one shape fits the landing's `Place` (`Table`, `Form` with the labels present, or `Folder`);
  - that shape has at least two examples;
  - the landed item is not one of them.
- **Binding decides.** `Learned::routine(item, session, desk)` builds an ordinary `Routine` from fresh `Desk` reads. Every example shares one constant fact, so `Matcher::Identity` compares them as one group. Each column or field gets a rule:
  - `fixed` when every example wrote the same value;
  - `current` when every example's value equals a fact of its own row, read fresh from the table.
  - When no rule fits all examples, the latest example's value is written as `fixed`, and the quiet-twin rule keeps the group silent.
  - When several rules fit but predict different values for the new item, the snapshot is marked incomplete, so the decision is Wait.
  - A new item that already holds the values stays quiet, because nothing would change.
  - Forms and files learn constants only. Their examples cannot be reread.
- **Offers.** `Coordinator::record(edit)` stores an edit. `Coordinator::land(landing)` follows the same [live lifecycle](../desktop/docs/live-loop.md#lifecycle) as workflow triggers. Call `present` after layout to check the foreground app, generation and deadline before display. Tab repeats these checks around a fresh read. Deduplication uses the item, session and a hash of the built routine. Learned routines never call a model. `Coordinator::evidence(trace_id)` names the last two example items in process. `Coordinator::forget()` clears the history, for example when a new capture session starts.
- **Trace:** `Coordinator::with_trace` reports settled demonstrations by pattern under opaque keys. Learning starts an attempt only when a new item fits a recurring pattern. It links the two latest demonstrations and the landing by observation ID when available; older change-only replays have no observation IDs. Forgetting the history clears pending patterns.
- **Privacy:** edit values, item names and paths stay in process. Trace input titles name roles, not captured labels or values.

### From live capture

The host does not build `ObservedEdit`s or `Landing`s itself. It passes what [change capture](../observation/docs/change-capture.md) reports:

- **`Coordinator::notice(&ChangeEvent) -> Noticed`** maps the change with `ObservedEdit::from_change`, then records it.
  - A cell becomes `Cells { table, row: row_key }` with item = row key.
  - A field becomes `Text` with item = window title.
  - A file move becomes `File { name, from, to }` with item = name stem.
  - A change without a window, label or name stem, or one that `record` rejects, returns `Rejected`.
- **`Coordinator::arrive(&Presence, desk) -> bool`** turns where the user is into a `land` with a 30 s deadline.
  - A selected row gives `Place::Table`.
  - A selected file gives `Place::Folder` of its parent.
  - A focused field lands only when a text shape is already learned for that app and the window is not the one already pending. Then one `desk.fields` read supplies `Place::Form(labels)`; secure fields are left out.
  - A presence on another item in the same app ends the learned offer that is pending, prepared, deciding or showing. A form offer read in one window can't write into the next.
- **Carry's own writes are not examples.** After a Tab, `accept(offered, desk, sync, adapters)` marks the app, target and before and after values for each written cell, field or file move. The first clock reading from `sync` starts the window. A captured change that matches a mark within 60 s consumes it and returns `Own`. The same value on another item, a different value, or a match after 60 s is recorded as usual.
- **Sessions.** A change or presence from a new capture session calls `forget()` first. `forget()` also drops the marks.

## Explicit requests

`carry_agent::request` is the entry point for something the user asks for directly, such as speech from [Talk to Carry](../desktop/docs/talk.md). It is the third source next to workflow triggers and learned repetitions.

- **Input:** `Coordinator::request(Request { transcript, focus, session_id, at_ms })`. `Focus` holds names only:
  - `Table { app, table, columns, rows, column }`: the selected row keys, plus the focused column if the selection spans exactly one;
  - `Form { app, labels, field }`;
  - `Files { app, folder, names }`: the files selected in Finder, by name, in one folder relative to the file root;
  - `Suggestion { changes }`: the offer on screen, for a correction.
- **Path:** the usual `due → decide → settle → accept`.
  - `due` reads the table or form.
  - `decide` interprets the request.
  - `settle` rereads and checks every `before`.
  - On Tab, `accept` checks the generation, rereads, and runs the shared executor with its precheck and read-back.
  - Requests have their own dedup key, and `Ready::explicit()` and `Offered::explicit()` tell them apart.
- **Intent:** `request::hear` returns a `Heard { reply, intent }` plus a `Trace`. `intent` is `Intent::Do { changes }`, `Intent::Correct { value }`, `Intent::Remember { rule }`, `Intent::Operate { goal }` or `Intent::Unclear`; `reply` is what Carry says, alone or next to the offer.
  - **Do:** writes one value into one column or field, for every selected row. Rows that already hold the value are skipped. The key column, unknown names and an empty result are `Unclear`.
  - **Do on files:** "move these to Vendor review" with a `Files` focus moves every selected name from its folder to the destination. The destination is snapped to an existing folder next to the source or at the root, compared case-insensitively. A name missing from the fresh listing, a repeated name, the source folder itself or a folder that doesn't exist on the fresh read is `Unclear`. Files that aren't selected are never part of the offer.
  - **Remember:** see [memory](#memory).
  - **Correct:** replaces the ghost value of the visible suggestion everywhere the offer writes it: cells and fields with that value, and a companion file move whose `to` equals it. The destination folder must exist on the fresh read.
  - **Snapping:** a spoken value is trimmed of trailing punctuation and snapped to the spelling of an existing value in the same column, compared case-insensitively. This happens in-process. Values never leave it.
  - **Reply:** one short sentence for a greeting, "can you hear me", help or a capability question. It never produces changes. `Decided` carries it and `Coordinator::reply()` hands it out once, for the current generation only. Its trace decision is `reply`.
  - **Operate:** a task that typed changes on the focus can't express goes to the operator as a free-form goal. Nothing is offered. `Decided` carries it next to the reply, and `Coordinator::operate()` hands it out once, for the current generation only. The goal has 1 to 500 characters, with its whitespace folded and trailing punctuation removed. Its trace decision is `operate`.
  - **Unclear:** makes no offer; the desktop says why in the island.
- **Model:** one call site, opt-in. Pass `Matcher::Description` to `Coordinator::decide`. Every chat or spoken message that the grammar doesn't bind as an exact command makes one call with the full context (About, status, last 6 chat turns, focus names, activity) and answers `{"steps": [...]}`, a list of tool calls:
  - `answer {text}`: talk, explain or ask a follow-up. Blank or over 480 characters is dropped.
  - `propose_changes {changes: [{target, value}]}`: each change is bound by Rust like a typed `set`, so the model can't pick rows, write the key column or invent a target. Valid changes from one message form one offer; an invalid one becomes an explaining sentence in the reply.
  - `correct {value}`, `remember {when, then}`, `never {value}`: the same binding as the grammar's `no, …`, `remember …` and `never suggest …`.
  - `delegate {goal}`: `Intent::Operate`, unless the message is a question, a negation or a stop (`asks`/`declined`); then it becomes an explanation.
  - `move_files {names, to}`: with a `Files` focus, selected names only, into a folder that exists on the fresh read.

  Changes and one other action don't mix; the first kind wins and the reply says so. When every action is rejected, the model's own text is dropped so it can't claim a change. A question (`asks`) is answered from the same call but never acts. Nothing is written before ⇥. The model never sees cell values.
- **Fast path:** with a model, an exact grammar command (`set <column|these> to …`, `no, …`, `remember …`, `never suggest …`, `Carry, do …`) that binds is handled without a call; `stop` and `cancel` never call.
- **Grammar:** `request::parse` is used without a model, exactly as before. It understands `set|move <column|these|it> to <value>`, `make it <value>`, `no, <value>`, `remember[ that] <when> go(es) to <then>`, `never suggest <value>[ here]` and the German `setze … auf …`, `nein, …` and `merk dir … gehen zu …`. Canned replies cover "hello", "hi", "can you hear me", "are you there" and "help" (and "hallo", "hörst du", "hilfe"). Without a model, only an explicit prefix routes to the operator: `do: <goal>`, `Carry, do <goal>`, `carry do <goal>`, `mach: <goal>` and `Carry, mach <goal>`. A plain `do these …` stays unclear.
- **Correct keeps the original.** A correcting request doesn't bump the generation. If it is unclear, the visible suggestion is still valid. If it succeeds, the shell ends the original with `Coordinator::end(…, Dismissed)` and shows the corrected offer.
- **Learning:** accepted requests, including corrections, leave no echo mark, so the captured change counts as an ordinary example through `notice`. There is no second learning path.
- **Langfuse:** a `carry-request` agent span and, when the model ran, an `interpret-request` generation. They carry kinds and counts only: no transcript, goal, names, values or session. An operate decision is recorded as `operate`.

## Safety gate

`carry_agent::gate::check(app, &act, &run)` decides whether the operator may take one step. It is pure and is covered by [`tests/gate.rs`](tests/gate.rs). It returns `Allow`, `Ask { question }` or `Refuse { reason }`.

- **Secure fields:** `Act::Type` into an `AXSecureTextField`, or into a field flagged secure, is refused in every run.
- **Foreground runs:** `Run::Foreground { allowed }` refuses any app outside the allowlist, compared case-insensitively. `Run::Background` (the VM) has no allowlist. It still asks before an irreversible step, because a guest app can still send mail.
- **Irreversible presses:** `Act::Press` on a pressable role (button, menu item, link, menu or pop-up button, Dock item, or an unknown role) asks when its label contains one of these words: send, submit, delete, pay, buy, purchase, sign, publish, post, transfer, checkout, erase, unsubscribe and confirm, or the phrases place order, order now, check out and empty trash. The German words are senden, absenden, abschicken, verschicken, versenden, einreichen, übermitteln, löschen, bezahlen, zahlen, kaufen, bestellen, unterschreiben, unterzeichnen, signieren, veröffentlichen, überweisen, bestätigen and entleeren. Words are compared whole, so "Sending options" passes. Sign in, sign up and sign out pass. Text fields, static text and cells never ask.
- **Unknown effect:** a pressable role whose label has no readable word (empty, an icon glyph like `↑`, an SF Symbol) asks `Press this unlabelled control?`. Labels alone can miss an external submission, so Carry asks rather than guesses.
- **Questions:** the label with its trailing ellipsis replaced by "?", for example `Submit request?` or `Sofort löschen?`. A send verb in a mail app (Mail, Outlook, Spark, Airmail, Thunderbird, Mimestream) asks `Send this email?`.
- **Key combos (`Act::Keys`):** `cmd+return` and `shift+cmd+d` ask `Send this email?` in mail apps only. Return and `cmd+return` ask `Send this message?` in chat apps (Messages, Slack, WhatsApp, Teams, Telegram, Discord, Signal), and so does a send button there. `cmd+delete` asks `Move to Trash?`, `option+cmd+delete` asks `Delete immediately?` and `shift+cmd+delete` asks `Empty the Trash?`. The symbols ⌘ ⇧ ⌥ ⌃ ⏎ ⌫ work too.

## Memory

`carry_agent::memory::Memory` is Carry's persistent, local memory: typed rules in one JSON file. It is the fourth kind of evidence, next to workflow templates, learned history and explicit requests. **A rule never writes without Tab.**

```json
{"version": 1, "rules": [{"rule": {"kind": "cells", "app": "Numbers", "table": "Lantern requests",
  "when": {"column": "Category", "value": "Renewal"}, "column": "Queue", "value": "Purchasing"},
  "source": "correct", "created_ms": 1765550000000, "uses": 1}]}
```

| Rule `kind` | Fields | Meaning |
| --- | --- | --- |
| `cells` | `app`, `table`, `when {column, value}`, `column`, `value` | In this table, a row whose `when` column holds that value gets `column = value` |
| `never` | `app`, `table`, optional `when`, `column`, `value` | Never suggest `column = value` here |
| `form` | `app`, `label`, `value` | A field with this label in this app gets the value |
| `file` | `app`, `from`, `to` | A file selected in `from` moves to `to` |

Rules are keyed by names only. Each records its `source` (`correct`, `explicit` or `learned`), when it was created and how often an accepted Tab used it. A new rule replaces the one with the same key, for example the same table, condition and column. A `cells` rule and a `never` rule for the same value replace each other. Writes go to a temporary file first, then rename. `Memory::open(path)` treats a missing file as empty and rejects an unknown version or field.

### Where rules come from

- **Correct.** A correction (`Focus::Suggestion`) that Tab verifies is generalised from a fresh read of the table. Each corrected cell looks for a condition column in its row: not the key, not the target, with a value that other rows share, and no filled peer that holds a different target value. One candidate whose peers already agree wins, otherwise the only candidate. Anything else stores nothing. "No, Purchasing" on a Renewal row gives `Category Renewal → Queue Purchasing`, while the same correction on a one-off row, or on a New vendor row whose peers went to Vendor review, stores nothing.
- **Explicit.** "remember: new vendors go to Vendor review" with a table focus becomes `Intent::Remember`. Rust binds both phrases to the fresh grid. The condition is the one column holding the `when` phrase, compared without case or a plural `s`. The target is the one other column holding `then`, or else the focused column. "never suggest Vendor review here" becomes a `never` rule. The model, when opted in, answers `remember` or `never` from the transcript and names only. The offer has no changes. `Offered::rule()` names it for the island, and `Coordinator::confirm(offered, now_ms)` stores it on Tab. Esc stores nothing.
- **Learned.** When Tab verifies a learned offer, its changes become rules: cells through the same generalisation, form fields as `form` rules and file moves as `file` rules. They survive a restart even though the learned history doesn't.

### How rules enter decisions

- **Recall.** `arrive` on a row, field or file that memory covers starts a `memory` candidate, with the learned routine for the same landing as its fallback. `due` reads the table, form or folder fresh and applies every rule whose condition holds on the item. If no rule applies, the learned fallback runs as before.
- **Quiet.** Carry stays quiet when:
  - two rules disagree on one column;
  - a `never` rule matches;
  - the target already holds another value;
  - another row with the same condition already holds a different value.
  A target that already holds the rule's value needs nothing.
- **Same path.** A recalled offer is bound changes like a request. `settle` rereads before display and `accept` rereads on Tab, with the generation, deadline and focus checks and the shared executor. Carry's own writes are echo-marked, so they never become examples. Only a fully verified Tab counts a use.
- **Veto.** A workflow or learned offer whose change a rule contradicts, or that a `never` rule forbids, is dropped in `settle`. The table is read for this only when a rule names it.
- **Privacy.** The file stays local. Langfuse gets a `carry-memory` span with the number of rules and the change kinds. A remember request exports the `carry-request` span with kind `rule`. No names, values or paths are exported, and the model never sees the memory.

## Langfuse

Set `LANGFUSE_BASE_URL` to your project’s HTTPS origin, plus `LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` in the process environment. Omit all three to disable export. Only loopback endpoints allow plain HTTP. Keep keys out of fixture files.

For a route, keep the offer and its read-only trace. Call `offer.accept(&mut desk)`, `offer.accept_each(&mut desks)` or `offer.end(exit)` once, then export the trace. Dropping the offer leaves acceptance unscored. The same calls on an offer from `decide` work without tracing.

For a typed route, call `offer.bind(&plan.changes)` before display. A route can set the selected row’s Queue cell or move a file named for the request from the current queue to its destination. Empty projections, unrelated targets and guessed values are rejected. Adapters remain responsible for native document identity and freshness. A fixed scenario uses `Trace::scenario(&plan.changes)` without a model.

The one-use `Approval` borrows the displayed changes. Call `accept_changes` for the whole plan or `accept_primary` for the first in-place edit and all companions outside its app and target kind. Use `end` for dismissal or expiry. A mismatch in scope, order or content stops before the first adapter call. The executor checks all targets before writing, applies and reads back in order, stops at the first unverified change, then rereads the earlier changes.

For a typed routine, call `Trace::decide_routine(matcher, &routine)` to receive the same decision as `routine.preview(matcher)` plus a read-only `Trace`. It can report time and export a decision. It cannot accept a route or record a dismissal.

To act on a routine, call `Trace::offer_routine(matcher, routine, fresh)`. It makes the same decision, then calls `fresh()` once for a new snapshot and binds the changes with `changes_at`. If there is no preview, `fresh` is never called. A failed read or a changed snapshot returns no offer. The returned `RoutineOffer` owns the trace's feedback slot and exposes the bound `changes()` for presentation. Resolve it once:

- `offer.end(exit)` for Esc, timeout or focus loss. No adapter is built.
- `offer.accept(&current, adapter)` on Tab. Pass a snapshot read at that moment. If it differs from the bound one, Carry records `context_changed` and returns `None` without building an adapter. Otherwise `adapter(change)` supplies one adapter per change, by target kind, and an `Approval` bound to exactly those changes runs them through `accept_changes`. A kind without an adapter fails its precheck, so nothing is written. `Executed::receipt()` gives the shared receipt.

The caller chooses the matcher. Identity matching never calls a model. Telemetry for the offer and its feedback uses the same redacted spans and scores as a route. A routine span includes the demonstration count, decision kind and the ordered target kinds and count. The citation, facts, edit contents, paths and session identifiers stay out of the trace. Local decisions emit no generation. A semantic request emits one `match-example` generation, including when the provider fails. Its input counts only the examples sent after grouping and identity filtering.

`decision_ms()` measures every decision before export. `latency_ms()` returns that duration only for a valid decision involving a model. The local routine replay and read-only previews do not export. A presented routine offer can export after its interaction. The exporter rejects caller-supplied `accepted`, `verified_completion`, `context_changed` and `latency_ms` scores before transmitting any data. Those scores come from the trace itself.

The live desktop flow and route replay can export after the interaction. An export failure leaves the decision and verification result intact. The evaluation runner reports export errors separately. Look up a trace ID from the JSON output in Langfuse. Inspect the agent span and any model generation or execution spans. The evaluation environment separates simulated actions from desktop feedback.

- `decision_correct` counts errors as failures. `wrong_offer` measures incorrect offers among offers. `unwanted_interruption` counts both questions and offers on quiet cases. The summary counts every expected Wait in `quiet_cases`, even when the model fails.
- Tab scores `accepted=1` and Esc scores `accepted=0`. A visible offer that expires sets `timed_out=true` on the agent output. Timeout, focus loss and unrelated input leave acceptance unscored.
- If the Tab recheck finds a changed sheet or file, the agent reports `context_changed` with `context_changed=1` and `verified_completion=0`. Nothing ran, so there is no `move-and-verify` span. A change detected inside `move_if_current` produces the same scores with the actual call recorded.
- If the Tab recheck fails to read the selection or a linked file, Carry reports that nothing was done. The agent records `refresh_error` with `accepted=1`, `verified_completion=0` and `context_changed=0`. It exports neither the error text nor a tool span.
- `outcome_correct` compares the actual outcome to the expected one on simulated accepts.
- `verified_completion` is 1 only when at least one effect ran and all effects verified. An empty acceptance reports `no_effects`.
- The `move-and-verify` tool span records `move_if_current_calls` and `read_request_calls`, including failures and confirmations. Each method’s `_ms` field sums elapsed milliseconds and is absent for zero calls. The ordered `effects` metadata repeats these fields per desk, with zero calls for skipped desks.
- `latency_ms` measures model decisions before interaction or export, including wrong decisions. Failed or skipped calls have a null row latency and no latency score. The summary reports `latency_samples` and their `mean_latency_ms`, which is null for zero samples. Generation spans include model and available token counts.

The [OTLP exporter](https://langfuse.com/integrations/native/opentelemetry) sends counts, decision kind, destination index, timings, model usage, outcome and static evaluation labels. [Scores](https://langfuse.com/docs/evaluation/evaluation-methods/scores-via-sdk) link by trace ID. Raw activities, request IDs, queue names, questions and credentials stay out of telemetry. Model-backed decisions send their context to OpenAI. Use fictional data.
