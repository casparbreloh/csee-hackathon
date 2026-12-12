# Request extraction profiles

- [The version 1 profile set](../profiles/purchase.v1.json) owns app bundle IDs, demo window titles, request ID format and app-specific selectors. Both Mail → Numbers and Numbers → Finder use the same Numbers entry.
- Rust embeds the default profile for replay and scoped capture. The [live inspector](inspector.md) can load an override with `--profiles PATH`. It validates the whole version 1 JSON file (up to 64 KiB) and uses the same profile for the Swift helper and the matcher. Version 1 supports the three targeted read shapes below, not arbitrary Accessibility queries.
- Capture keeps the existing `window_focused` and `selection_changed` events. Matchers compare extracted IDs without changing event IDs, handoff timing or Finder baseline rules. Unreadable or ambiguous native selections stay `unknown`; they are not evidence of an empty selection.

## Why capture uses targeted Accessibility reads

Compared Agent Desktop 1.4.1 read-only snapshots and native capture on macOS with the fictional [demo files](../tests/fixtures/purchase/demo). No screenshots, message body or attachment reads are needed.

| App | Snapshot result | Evidence required by capture |
| --- | --- | --- |
| Mail | A depth-zero snapshot exposed `Carry Purchase Request P-104` as the window name, but described the node only as `window`. | Read only the foreground focused window’s title and require `AXStandardWindow`. |
| Numbers | The named sheet snapshot contained the focused scroll area and `Text` / `P-104` summary, but reported their parent as generic `group`. | Read the summary sibling under the focused scroll area’s `AXSplitGroup`; require exactly one valid candidate. |
| Finder | The List view snapshot showed `P-105.txt` with a selected state, but reported incomplete coverage and no authoritative selected-row count. | Read `AXSelectedRows` count and the selected filename cells. Only a confirmed count of zero means empty. |

None of those snapshots preserved all of the existing evidence checks, so capture does not depend on Agent Desktop at runtime. To repeat the comparison, use `agent-desktop list-windows --app <app>` to identify the fictional window, then `agent-desktop snapshot --window-id <id> --max-depth <depth>` (Mail: `0`; Numbers and Finder: `14`). Compare against scoped capture using the live checks below.

## Verification

- [Mail → Numbers live check](mail-numbers.md#live-check) and [Numbers → Finder live check](purchase-trigger.md#live-check).
- [Mail → Numbers scenarios](../tests/mail_numbers_scenarios.rs) and [Numbers → Finder scenarios](../tests/purchase_trigger_scenarios.rs) cover match, mismatch, unknown and selector changes, including the original evidence IDs.
