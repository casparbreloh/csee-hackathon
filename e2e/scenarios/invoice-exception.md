# INV-01: Invoice exception and corrected receipt

**Status:** [Native checks for the first and corrected handoffs](../README.md#run-inv-01-on-a-mac-or-vm); some variants remain manual.

- **Setup:** In Mail, stage an invoice and receiving slip for `PO-041`, a correction to reveal later, and a distractor invoice for `PO-042`. In Numbers, both orders have empty Received and Review fields; `PO-041` ordered 10 units. Finder holds `PO-041.txt` and `PO-042.txt` in `Intake`, with empty `Receiving review` and `Ready for review` folders.

## Session

1. Copy `PO-041` from the invoice in Mail. Paste it into Numbers Find, select the matching row and check the ordered quantity.
2. Open the receiving slip in Mail, check the PO number and copy the received quantity (8). Paste it into Received for `PO-041`.
3. Switch to the `PO-042` invoice and copy its reference. Return to `PO-041` in Numbers, compare the entry with the slip and commit the row's Receipt checked field.
4. **Wait** during search, paste, and the detour. After the checked row is settled and in front, **offer** to set Review to `Receiving review` and move `PO-041.txt` from Intake to that folder. Press Tab.
5. Read the Review cell and both Finder folders. Confirm the file moved once, its content is unchanged, and `PO-042` is untouched.
6. Reveal the corrected slip in Mail. Copy the corrected cumulative quantity (10), paste it into `PO-041`, and commit the new receipt reference after checking it.
7. **Offer** a new, separately approved update: set Review to `Ready for review` and move the file there from Receiving review. After Tab, read back the row and verify the file exists only in Ready for review. There is no payment or outgoing mail.

## Variants

- **INV-01a — Clean receipt:** The first slip says 10. After the receipt check, offer Ready for review directly from Intake; never route to Receiving review.
- **INV-01b — Wrong row:** With the `PO-041` slip as the source, paste 8 into `PO-042`. Do not offer a write for either order. Undo, then paste and confirm on `PO-041` before expecting the offer.
- **INV-01c — Stale after offer:** After the first offer appears, change Received before accepting. A subsequent Tab must not apply either proposed change and must preserve the operator's edit.

**Coverage boundary:** The native harness uses operator-confirmed Numbers values and scripted Finder selections. `corrected` keeps the same workbook and files and relaunches Carry with a second routine before the correction. It does not interpret receipts, bind clipboard provenance, or prove Carry switches routines on its own.
