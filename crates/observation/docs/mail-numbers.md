# Mail → Numbers request correlation

- Opt-in `--mail-numbers` capture samples foreground Mail and the fictional Numbers sheet every 250 ms. In Mail it reads only the focused standard window’s Accessibility title; it does not inspect message bodies, attachments or focused controls. Only `Carry Purchase Request P-###` titles are emitted. Other titles are reported as unavailable (`null`).
- Switch directly from Mail to Numbers and select the request ID in `Carry Observation Requests`. A matching Numbers sample within 30 seconds yields one result with `request_id` and the Mail and Numbers event IDs, in that order. Missing, unsupported or mismatched IDs do not correlate. No Finder or desktop action is required.
- The sampler observes selection state, not clicks. Pick a different cell before starting if you want to test a new selection. The Numbers adapter depends on the English selection summary; other layouts can yield an unreadable selection.

## Live check

1. Open [the fictional CSV](../tests/fixtures/purchase/demo/Carry%20Observation%20Requests.csv) in Numbers and select A3 (`P-105`) or leave the request unselected.
2. From the repository root, run:

   ```sh
   cargo run --locked -p carry-observation --example capture -- --mail-numbers --duration-seconds 90 \
     | cargo run --locked -p carry-observation --example mail_numbers
   ```

3. Open [the fictional P-104 message](../tests/fixtures/purchase/demo/Request%20P-104.eml) in Apple Mail, pause briefly, then switch directly to Numbers. Select A2 (`P-104`) and pause. Expect one JSON line with `P-104` and two evidence IDs. For a mismatch, repeat but leave A3 selected; expect no output.
4. If there is no match, run capture without the pipe. Check for Accessibility permission, a Mail `window_focused` event with the exact fictional subject, and a Numbers `selection_changed` event with the request ID.

The [offline scenarios](../tests/mail_numbers_scenarios.rs) exercise correlation and the normalized event boundary without requiring macOS.
