# EVT-01: Event closeout and internal handoff

**Status:** Manual scenario draft.

- **Setup:** Mail holds a registration summary, a catering receipt, and a venue bill to reveal later for `EVT-028`. Numbers has trackers for `EVT-028` and `EVT-029`. The first includes a duplicated catering expense and an open venue bill. Finder holds `EVT-028.txt` in `Open packets` and an empty `Ready for review` folder.

## Session

1. Copy `EVT-028` from Mail and paste it into Numbers Find. Copy the registration total from the message and paste it into the correct Revenue cell.
2. Copy the catering receipt reference from Mail. Search for it in Numbers, confirm the repeated entry, and mark the duplicate excluded.
3. Check the outstanding venue line. **Wait**: the tracker is not ready to close out.
4. Switch to `EVT-029` and enter an unrelated expense. Return to `EVT-028` only after the venue bill is revealed in Mail.
5. Copy the bill reference and amount into the right expense row. Reconcile the Numbers totals and confirm that the duplicate is excluded.
6. Copy the reconciled total into an internal handoff note cell in Numbers. Find the event packet in Finder, then return to the checked event row.
7. **Offer** to mark the event `Ready for review` and move its packet to that folder. Press Tab. Read back the reconciled totals, note, status and file location. Confirm `EVT-029` has only the operator's edit. Do not send the note or close the account.

## Variants

- **EVT-01a — Missing bill:** End the session without the bill. No closeout offer; event and packet remain open.
- **EVT-01b — Dismissal:** At the valid offer, press Esc. Reconciled totals and the operator's note remain; status and file location don't change.

**Coverage boundary:** Native row edits and file moves have executable checks. The cross-app evidence, intervening event and return-to-work decision are not yet one executable workflow.
