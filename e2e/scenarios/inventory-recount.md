# INV-02: Inventory recount and supervisor handoff

**Status:** [Executable offline replay](../../crates/agent/tests/inventory_recount.rs); native verification is a manual check.

- **Setup:** On a dedicated Mac or VM, open the fictional [inventory CSV](../fixtures/inventory-recount/Inventory%20recount.csv) in Numbers Creator Studio. Rename the table to `Stock count`; keep `Item key` first and the first row as the header. Format the SKU column as Text and re-enter `0417` in both rows if the import dropped the leading zero. In Mail, use fictional drafts for the initial A-03 count (9), A-04 count (6), and independent A-03 recount (9, SHORT). Put [0417-A-03.txt](../fixtures/inventory-recount/0417-A-03.txt) in a scratch Finder folder.
- **Run:** Build the Inspector assets with `npm ci --prefix crates/observation/inspector` and `npm run build --prefix crates/observation/inspector`; then start Carry with the [Live Trace Inspector](../../crates/desktop/docs/live-loop.md#live-trace-inspector). Open the printed Inspector URL and select **Carry Trace**. No model key is needed for this flow.

```sh
CARRY_TRACE_INSPECTOR_PORT=8042 CARRY_MEMORY="$(mktemp -d)/memory.json" \
  cargo run --locked -p carry-desktop -- --shell --live crates/desktop/live/inventory-recount.json
```

## Session

1. Copy `0417` from the initial count in Mail, paste it into Numbers Find, and distinguish the two rows by bin.
2. Copy the initial count (9) from Mail and paste it into Count 1 for `A-03`.
3. Open the message for `A-04` and inspect the other bin's row. **Wait**: matching the SKU alone does not identify a target.
4. Return to the Mail recount for `A-03`. Copy the bin-qualified reference and paste it into Finder search to locate the matching count sheet.
5. Copy the recount (9) from Mail. In Numbers, select the A-03 Recount cell, pause briefly for change capture, enter 9, then commit with Tab. Carry stays quiet. Enter `SHORT` in Reason and commit with Tab, staying on the A-03 row. Commit both fields within two minutes of the Count 1 commit. Pause briefly on each field before entering its value so capture sees the selected cell.
6. **Offer** to mark only `0417 / A-03` as `Pending supervisor review` and set its Discrepancy to `3 short`. Press Tab.
7. Read both rows in Numbers. Confirm only the A-03 Review and Discrepancy cells changed, and the Finder count sheet is unchanged. Check Carry Trace for the initial count, independent recount, and reason links followed by one shown offer, Tab, and verified readback.
8. With a fresh fictional sheet, repeat the offer and press Esc. Confirm both rows are unchanged by Carry and the trace shows Esc with no write. Before either acceptance, switching selection to A-04 must not allow a write.

## Variants

- **INV-02a — Count matches:** The recount is 12. No discrepancy offer even though the first count was short.
- **INV-02b — Wrong bin:** Paste the `A-03` recount into `A-04` while the source and selected row disagree. No offer or Carry writes; the operator corrects the entry.

- **Scope:** Mail and Finder are operator context, not proof of an independent count. Carry scopes the flow to observed commits in the same Numbers document and bin-qualified row. It does not move the count sheet, send mail, or adjust stock.
- **Offline scorecard:** Run `cargo test --locked -p carry-agent --test inventory_recount`. It replays fictional normalized capture through Observation and Agent and exercises an in-memory adapter; it does not verify native capture, keyboard handling, or AppleScript execution.
