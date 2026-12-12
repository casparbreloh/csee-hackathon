# Manual E2E scenario library

These drafts describe full operator sessions and the Carry behavior we want to measure. They are **not workflow configs, executable checks, or evidence that Carry supports every step**.

| ID | Scenario | Closest executable coverage (only a slice) |
| --- | --- | --- |
| INV-01 | [Invoice exception and corrected receipt](invoice-exception.md) | [Invoice handoffs: Tab, Esc, stale and corrected](../README.md#run-inv-01-on-a-mac-or-vm) |
| INV-02 | [Inventory recount and supervisor handoff](inventory-recount.md) | [INV-02 raw-observation replay](../../crates/agent/tests/inventory_recount.rs) |
| EVT-01 | [Event closeout and internal handoff](event-closeout.md) | [Finder move and Numbers update, tested separately](../README.md#run) |

## Maintain and run

- Keep one Markdown file per process and stable IDs for the main case and variants. Use fictional starting state, operator steps, expected decisions and independent readback. Change the expectation only when the intended behavior changes.
- Use only Mail, Numbers and Finder for the operator session. Prepare local fictional messages, a fresh workbook and a temporary Finder root on a dedicated Mac or VM. Never send mail, pay invoices, post stock adjustments or close real accounts.
- Record a manual baseline on the same starting state with Carry paused. For Carry runs, label the quiet intervals and the offer window (from the stated checkpoint until the relevant state or selection changes). Use real Cmd+C/Cmd+V; judge the committed app state, not inferred clipboard contents.
- Keep Markdown for the full human journey. Once a slice is reproducible, add an executable replay or native check under its scenario ID and link it here. Let the check own its exact assertions; workflow JSON should describe what Carry can observe and do, not every operator gesture.
- For shared traces, use synthetic case/run keys and report missed, premature, late and duplicate offers separately from independent readback. Record eligibility-to-offer and Tab-to-readback time; compare hands-on time only for correct end states. Mark unexercised checkpoints as **not run**, not passed. Keep clipboard values, raw messages and recordings out of shared telemetry.
