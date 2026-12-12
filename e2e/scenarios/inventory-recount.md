# INV-02: Inventory recount and supervisor handoff

**Status:** Manual scenario draft.

- **Setup:** In Numbers, SKU `0417` appears in bins `A-03` and `A-04` with expected stock of 12 and 6. Mail holds an initial count and independent recount for `A-03`, plus a count for `A-04`. Finder holds a fictional count sheet named `0417-A-03.txt` for the operator to locate by its composite key.

## Session

1. Copy `0417` from the initial count in Mail, paste it into Numbers Find, and distinguish the two rows by bin.
2. Copy the initial count (9) from Mail and paste it into Count 1 for `A-03`.
3. Open the message for `A-04` and inspect the other bin's row. **Wait**: matching the SKU alone does not identify a target.
4. Return to the Mail recount for `A-03`. Copy the bin-qualified reference and paste it into Finder search to locate the matching count sheet.
5. Copy the recount value (9) from Mail and paste it into Recount for `A-03`. Enter the reason code `SHORT` and leave the cell.
6. **Offer** to mark only `0417 / A-03` as `Pending supervisor review` and set its Discrepancy to `3 short`. Press Tab.
7. Read back the exact row and review fields. Confirm `A-04`, expected stock, and the Finder file are unchanged. Do not post an inventory adjustment.

## Variants

- **INV-02a — Count matches:** The recount is 12. No discrepancy offer even though the first count was short.
- **INV-02b — Wrong bin:** Paste the `A-03` recount into `A-04` while the source and selected row disagree. No offer or Carry writes; the operator corrects the entry.

**Coverage boundary:** The stock script exercises native multi-cell write and readback. It does not establish that Carry understands recount evidence or distinguishes homonymous SKUs by bin across apps.
