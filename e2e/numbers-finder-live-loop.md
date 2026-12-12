# Numbers → Finder live-loop acceptance draft (L6)

- Use the shared [fictional two-request replay](../crates/observation/tests/fixtures/purchase/live-loop-handoff.ndjson). Events 1–8 cover the first handoff and return to Numbers; events 9–12 switch requests and complete a second handoff.
- The [Observation integration test](../crates/observation/tests/purchase_trigger_scenarios.rs) exercises the existing candidate boundary.
- The [live-loop scenarios](../crates/agent/tests/live_loop.rs) replay the same file through `LiveSource::replay_observations`, with the shipped [`purchase.json`](../crates/desktop/live/purchase.json) config, into the coordinator with a fake desk.

## Offline integration

| Case | Replay or driver action | Expected result | Scenario |
| --- | --- | --- | --- |
| Wait for the right app | Replay through event 5 (wrong file), then 6 (matching file, Finder foreground), then 8 (same Numbers target). | No trigger through 5. One trigger at 6 whose facts all name P-104, but no offer while Finder is foreground. One offer on return to the same Numbers target. Event 8's `finder-to-numbers` match for the same item adds no second offer. No writes. | `the_recorded_handoff_waits_in_finder_and_offers_once_on_the_return_to_numbers` |
| Reject a lookalike | At the return to Numbers, bind the adapter to a different document containing the same request ID. | No offer or writes. A matching title or request ID does not prove document identity. | **Gap:** the coordinator's `Desk` reads a table by name in the front document. It has no document identity yet. |
| Respect the original deadline | Advance the replay clock just past the candidate's deadline before returning to Numbers. | No offer or writes; returning does not renew the candidate. | `the_recorded_handoff_does_not_renew_its_deadline_on_return` |
| Discard a late decision | Hold the first decision after event 8, then deliver the later matches through event 12 (the switch to P-105), then release the first result. | The first result cannot surface or write. The next offer names P-105 only. | `a_late_first_decision_cannot_surface_after_the_second_request_matches` |
| Dismiss or accept | On a fresh offer, repeat with Esc, Tab after the target changes, and Tab with both targets unchanged. | Esc and changed-target Tab write nothing. Unchanged Tab changes the row and moves the file; both are read back before reporting success. | `on_the_recorded_handoff_esc_and_a_changed_target_write_nothing_and_tab_verifies_both` |

- Use a controllable completion and a replay clock rather than sleeps. Assert no native writes on hold, dismissal, or stale context.
- At the new L4 boundary, check the exact item, session, event cursor and selection facts for each trigger. The wrong-file baseline and the other request's facts must not appear in the first match.

## macOS VM

- [`live-loop.sh`](live-loop.sh) covers the handoff, Esc and Pause live. The lookalike check is still open.
- Use fictional data. Select the Numbers request, select the wrong file and then the right one in Finder, and return to the original Numbers target. Verify that only the return makes the offer visible and Carry does not force focus.
- Repeat with Esc and with Tab. Independently read the Numbers cell and both Finder locations, as in the [existing VM checks](README.md#what-p104-proves). The existing checks do not prove the Observation-driven wake-up path.
