# Carry

A native macOS assistant for CSEE × OpenAI, designed to recognize recurring tasks and offer to complete them.

[Vision and architecture](VISION.md) · [Contributor guide](AGENTS.md) · [Live observation inspector](crates/observation/docs/inspector.md)

## Try Carry on macOS

Set `OPENAI_API_KEY` in your shell or in the main checkout’s ignored `.env`. Carry reads that key from linked Git worktrees too. The shell takes precedence. Set `CARRY_MODEL` in your shell to override `gpt-6-luna`. A custom `OPENAI_BASE_URL` requires an explicit shell key.

Use a dedicated Mac desktop session for interactive tests. Grant Accessibility to the app launching Carry. The [agent evaluation](crates/agent/README.md) runs without focusing apps or sending input.

### Numbers

```sh
cargo run --locked -p carry-desktop -- --numbers
```

1. Allow Automation access to Numbers if macOS asks. Carry creates an unsaved document using the Blank template. Leave the sample at its default zoom (125% on the test Mac).
2. Select **C6** (“New vendor”). Carry reads the four completed examples and the selected request from the sample table. It sends these observations to OpenAI to decide whether to offer **D6 → Vendor review**.
3. Press **Tab** while the suggestion is visible. Carry rechecks the document, sheet, selection, sample values and blank destination, then fills D6. A checkmark means it read the value back from Numbers. Close the sample without saving when finished.

The model matches the selection to completed examples. This sample adapter supports only Vendor review. The adapter only targets the generated sample. The panel position assumes the default table layout. Carry embeds Agent Desktop for window bounds and uses in-process AppleScript for Numbers cells.

### Finder

```sh
cargo run --locked -p carry-desktop
```

Select `P-104.txt` in the newly opened Intake folder in Finder list view. **Tab** moves the sample to Vendor review after Carry rechecks its selection and contents. Carry uses the embedded Agent Desktop adapter to confirm Finder selected the destination file, then reads it back. The temporary folders remain available for inspection.

Both demos run once. **Esc**, another key, a click, scrolling or leaving the app dismisses the suggestion. It expires after 15 seconds. Only the sample observations go to the model. A clarification is printed in the terminal and ends the run.

## Preview the offer card

```sh
cargo run --locked -p carry-desktop -- --preview crates/agent/tests/fixtures/invoice.json
cargo run --locked -p carry-desktop -- --preview crates/agent/tests/fixtures/invoice-partial.json
```

Shows the card for a scenario's expected proposal for six seconds, without a model call, Accessibility access or a target app. The file holds a `context` and an `expected` proposal, or only a proposal.

The UI renders a `Proposal`: `wait`, `ask` (`question` and up to three `options`) or `offer` (a `Plan`). A plan names the `action` with its `branch` (`route`, `follow_up` or `remind`) and parameters, a `reason` quoting the observed text, `runs` (cited examples) and an optional `alternative`. When a plan has an alternative, **⌥Tab** picks it. `Decision::proposal()` converts a live decision. The invoice fixtures are Marble's two recorded runs with the reply text and the result added, plus a new case to decide; they are not yet wired to a native adapter.

## Replay a purchase trigger offline

[Try the Numbers → Finder replay](crates/observation/docs/purchase-trigger.md#offline-replay) to see Observation stay quiet until a matching file is selected. No app or model is needed.

## Replay a decision

```sh
cargo run --locked -p carry-agent --example replay < crates/agent/tests/fixtures/purchase.json
```

The command reads one context and prints one JSON decision. Supply ordered demonstrations with their final results, recent observations oldest first, the selected request and supported destinations. The desktop UI can call `carry_agent::decide` directly and match the result.

- `Wait` keeps the UI quiet.
- `Ask` requests a clarification with up to three short answers. Record the question and its answer together in the next observation, then decide again.
- `Offer` identifies the selected request, its source queue and the destination, with a quote from the cited example. Hold the returned offer while visible. Drop it on dismissal or call `offer.accept(&mut desk)` on acceptance.

On a decision error, clear the visible offer and report the provider or parsing failure. Keep the offer in the desktop process until acceptance or dismissal. The native adapter implements `PurchaseDesk` to conditionally move the selected request and read it back by ID. Display success only for `Outcome::Verified`. An `Unverified` result means the adapter reported a move but Carry could not confirm it on a fresh read. Inspect the desk before retrying.

See [agent evaluation](crates/agent/README.md) for the eight-case replay suite, verification rules and optional Langfuse tracing.
