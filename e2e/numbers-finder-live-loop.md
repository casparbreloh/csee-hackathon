# Numbers → Finder live-loop acceptance draft (L6)

- Use the shared [fictional two-request replay](../crates/observation/tests/fixtures/purchase/live-loop-handoff.ndjson). Events 1–8 cover the first handoff and return to Numbers; events 9–12 switch requests and complete a second handoff.
- The [Observation integration test](../crates/observation/tests/purchase_trigger_scenarios.rs) exercises the existing candidate boundary. The cases below are for the planned L3/L4 integration, not behaviors verified by that test.

## Offline integration, after L3/L4

| Case | Replay or driver action | Expected result |
| --- | --- | --- |
| Wait for the right app | Replay through event 5 (wrong file), then 6 (matching file, Finder foreground), then 8 (same Numbers target). Use a supported exact route. | No trigger through 5. One trigger at 6, but no offer while Finder is foreground. One offer on return to the same Numbers target. No writes. |
| Reject a lookalike | At the return to Numbers, bind the adapter to a different document containing the same request ID. | No offer or writes. A matching title or request ID does not prove document identity. |
| Respect the original deadline | Advance the replay clock just past the candidate's deadline before returning to Numbers. | No offer or writes; returning does not renew the candidate. |
| Discard a late decision | Hold the first decision after event 8, deliver event 9 (switch request), then release the first result. | The first result cannot surface or write in the second request's context. |
| Dismiss or accept | On a fresh offer, repeat with Esc, Tab after the target changes, and Tab with both targets unchanged. | Esc and changed-target Tab write nothing. Unchanged Tab changes the row and moves the file; both are read back before reporting success. |

- Use a controllable completion and a replay clock rather than sleeps. Assert no native writes on hold, dismissal, or stale context.
- At the new L4 boundary, check the exact item, session, event cursor and selection facts for each trigger. The wrong-file baseline and the other request's facts must not appear in the first match.

## macOS VM, after wiring

- Use fictional data. Select the Numbers request, select the wrong file and then the right one in Finder, and return to the original Numbers target. Verify that only the return makes the offer visible and Carry does not force focus.
- Repeat with Esc and with Tab. Independently read the Numbers cell and both Finder locations, as in the [existing VM checks](README.md#what-p104-proves). The existing checks do not prove the Observation-driven wake-up path.
