# Loan reminder trigger

- Observation owns the trigger; it emits a decision, not a reminder or an agent call. The same rule consumes live or recorded normalized NDJSON. Output contains the loan ID, proposed title and three supporting event IDs. No output means hold.
- Focus the body of a TextEdit document titled `Loan 042` (any three-digit ID) containing `Return the demo projector on 12 June.`. Switch directly to Reminders and focus the new reminder's title field within 30 seconds. The rule requires an explicitly labeled `New Reminder` text field with an observed empty value. A generic title field or missing value does not qualify.
- Decisions are single-use per handoff. The rule drops context on an intervening app, Accessibility loss, session change or sequence gap. Use the complete stream, not filtered inspector output. Work with fictional data; raw capture can include unredacted editable text.

## Verify

- Replay the [synthetic fixtures](../tests/fixtures/loan) with `cargo run --locked -p carry-observation --example loan_trigger < crates/observation/tests/fixtures/loan/new-reminder.ndjson`. Expect one decision; substitute `existing-reminder.ndjson` and expect no output.
- Live: pipe `cargo run --locked -p carry-observation --example capture -- --duration-seconds 45` into `cargo run --locked -p carry-observation --example loan_trigger`. Perform the handoff above, then repeat from TextEdit with an existing reminder; only the new reminder should produce a decision.
- The fixtures do not establish native Accessibility labels. If the live handoff holds, check the exact field role, label and value in the [inspector](inspector.md), including the existing-reminder comparison. Do not treat a generic empty title as proof of a new reminder.
