# Event inspector

- **Goal:** Review observation events in a local browser, independently of desktop.
- **Revision:** 1; default variant; approved.
- **Approval:** User explicitly approved revision 1: “mockup approved.” Applies to the default variant and its normal, empty and disconnected states; production scenarios remain unapproved.
- **Layout:** Light developer console; filters above a newest-first event table, persistent details on the right. Details stack below the list on narrow screens.
- **Interactions:** Simulated events every 2.2 seconds; pause/resume generation, clear buffer, combined text/app/type/source filters, select event, overview/JSON tabs, copy JSON.
- **Selection:** Fixed to an event ID as new events arrive. Hidden or evicted selections leave details empty rather than silently selecting another event.
- **States:** Normal, empty (initially paused), disconnected (retains buffer; simulated reconnect).
- **Buffer:** Last 250 events. Pause stops mock generation; clear removes current events but does not stop generation. All timestamps UTC.
- **Assumptions:** Safari and Notes are fictional examples, not agreed integration targets. Event fields are illustrative; observation currently has no implemented event contract.
- **Limitations:** No backend, actual observation, persistence, real reconnect or desktop integration. Overview and JSON represent the same fabricated event, not separate raw/normalized streams.
- **Review:** Use the shared toolbar's States menu. Changing toolbar state reloads the iframe and resets interactions. Agentation annotations can be copied into chat; include revision 1 and state.
- **Checks:** HTTP/module serving only before review; no browser rendering or interaction verification claimed.
- **Next gate:** Agree implementation approach, then executable scenario approval before production implementation.
