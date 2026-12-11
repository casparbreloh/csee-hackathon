# Numbers → Finder purchase trigger

- Observation emits one decision for a request selection in Numbers followed directly by a change to the matching file selection in Finder within 30 seconds. A file already selected on entry, a different file, an ambiguous selection or interrupted capture produces no decision. The decision gives both observation IDs; it does not call the agent, edit the sheet or move the file.
- The opt-in capture mode samples only the named demo windows every 250 ms, without tracking global keys or ordinary editable field values. It reads a single text selection from the English Numbers selection summary and a single selected row's filename from Finder List view. Unknown layouts yield no selection. Pause briefly after selecting so the sampler can observe it.
- Replay fixtures are trimmed and de-identified versions of the live sequences. Run `cargo test --locked -p carry-observation --test purchase_trigger_scenarios`.

## Live check

1. Open [Carry Observation Requests.csv](../tests/fixtures/purchase/demo/Carry%20Observation%20Requests.csv) in Numbers and the [Carry Observation Intake](../tests/fixtures/purchase/demo/Carry%20Observation%20Intake) folder in Finder. Use List view (⌘2).
2. Run from the repository root:

   ```sh
   cargo run --locked -p carry-observation --example capture -- --purchase-selections --duration-seconds 90 \
     | cargo run --locked -p carry-observation --example purchase_trigger
   ```

3. Select `P-105.txt` in Finder. Select Numbers cell A2 (`P-104`), switch directly to Finder, wait a second, then select `P-104.txt`. Expect one JSON line in the terminal.
4. Repeat from Numbers A2 but select `P-105.txt` in Finder. Expect no new output. The inspector still runs its separate, general capture and does not display these decisions.
