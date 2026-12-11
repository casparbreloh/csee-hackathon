# Carry

**Autocomplete for work across apps.** Imagine Cursor Tab for your desktop. Carry learns your routines, suggests the next useful action in place, and operates your apps when you press **Tab**.

You read a purchase request in Mail and select its row in Numbers. Carry suggests **Set P-104’s queue to Vendor review and move its file there in Finder**. Press Tab to make and verify both changes. Keep working and the offer disappears.

## When to help

**Learn the pattern.** Import historical computer events or demonstrate a task live. Compare examples to distinguish the rule from the details that vary. The request ID changes every time. The vendor category determines where it goes.

**Earn the interruption.** Offer help at a natural pause when the work saved outweighs the cost of distraction or error. Stay quiet while the user is busy, evidence conflicts, or the work is done. Ask one short question if it would settle the choice. Use dismissals, corrections, and verified outcomes to improve timing and relevance.

**Honor the offer.** Show every consequential change. On Tab, recheck the item and relevant values. Stop if they changed. Ask again before expanding scope. Confirm success only after fresh reads verify every promised effect.

## Architecture and ownership

| Component | Responsibility | Owner |
| --- | --- | --- |
| [Observation](crates/observation) | Normalize recorded and live events into ordered observations with time, app, item identity, and relevant values. | Teammate 1 |
| [Agent](crates/agent) | Match activity to demonstrations. Choose `Wait`, `Ask`, or `Offer` within available capabilities. Keep workflow logic and verification platform-independent. | Teammate 2 owns reasoning and workflow creation. Teammate 3 owns execution and verification. |
| [Desktop](crates/desktop) | Present offers, handle Tab and dismissal, and expose native reads and actions. | Teammate 1 owns UI and wiring. Teammate 3 owns action adapters. |

Replay familiar workflows as fixed steps with expected effects. For unfamiliar work, let the model choose each step from a fresh observation. Both paths share the approved scope, adapters, and execution history. Pause and inspect unexpected results before retrying.

## How we know it works

Replay unseen tasks with future events hidden. Change only the demonstrations and check that the suggested outcome follows them. Include moments when silence is correct. Measure time saved, unwanted interruptions, offer accuracy, latency, and verified completion after acceptance.
