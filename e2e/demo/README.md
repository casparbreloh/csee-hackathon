# Demo kit: one prefix, five branches

Fictional purchase requests show Carry finishing a process that branches. The prefix is always the same. A request file lands in `Intake`, its row in the Numbers table "Purchase requests" has an ID, Supplier and Amount, and the user sets **Category** and **Size**. That's the decision point. Carry stays quiet until then. When the user touches the request file in Finder and comes back to Numbers, Carry offers the rest of that branch, and Tab applies it.

| Branch | Decided by | Queue | Owner | File → | Draft |
| --- | --- | --- | --- | --- | --- |
| A | Category = New vendor (Small, Standard) | Vendor review | Sam | `Vendor review/` | W-9 request |
| B | Category = Renewal (Small, Standard) | Purchasing | Rio | `Purchasing/` | Renewal note |
| C | Category = Software (Small, Standard) | IT review | Lena | `IT review/` | Security questionnaire |
| D | Size = Large (Supplies, Equipment) | Approval | Mira | `Approval/` | Approval request |
| E | Category = Supplies and Size = Small | Done | `—` (none) | `Archive/` | none |

Size follows the amount: Small is below 1,000 EUR, Standard is up to 9,999 EUR, and Large is 10,000 EUR or more. **Conflicts** are Software + Large (IT review or Approval?) and New vendor + Large (Vendor review or Approval?). Two rules disagree there. The past rows have no example of either combination, so Carry doesn't guess and offers nothing.

## Data

`python3 e2e/demo/generate.py [--out DIR] [--seed N]` writes the kit. The default is `~/CarryWork/demo`, which the VM sees as `/Volumes/My Shared Files/carry/demo`. The output is the same for the same seed. The script only replaces a folder that is empty or that it wrote before (marked by `.carry-demo`).

| Path | Content |
| --- | --- |
| `Purchase requests.csv` | Columns `ID, Supplier, Amount, Category, Size, Queue, Owner, Folder`. 8 open requests on top (P-248 to P-241, Category and Size empty), then 40 completed ones (P-240 to P-201, 8 per branch). Every request has its own supplier. |
| `Intake/` | `P-241.txt` to `P-248.txt`, the open requests. Each names its supplier, amount and a note that hints at the category. |
| `Vendor review/`, `Purchasing/`, `IT review/`, `Approval/`, `Archive/` | The completed requests' files, already sorted |
| `Templates/` | One text template per branch with a draft: `W-9 request.txt`, `Renewal note.txt`, `Security questionnaire.txt`, `Approval request.txt` |
| `Drafts/` | The completed runs' drafts, named by request ID (`P-203.txt`), for TextEdit |
| `events.ndjson` | The event log of the past runs: one case per completed request, 304 events. Fields: `case`, `seq`, `at` (UTC), `activity`, `app`, `phase` (`prefix` or `branch`), `branch` and `attributes`. Prefix: `Request received`, `Row added`, `Category set`, `Size set`. Branch: `Queue set`, `Owner set`, `File moved`, `Draft written` (E has only `Queue set` and `File moved`). |
| `open.tsv` | The open requests with their table row, branch, the Category and Size the demo types, and the expected Queue, Owner and Folder (`a|b` for conflicts) |
| `manifest.json` | Seed, columns, size bands, branches and counts |

`--sample e2e/demo/sample` writes only the table and `open.tsv`. The [offline scenario](../../crates/agent/tests/demo_kit.rs) reads that copy, so regenerate it after changing the generator.

## How Carry handles it today

[`live/demo.json`](live/demo.json) runs one workflow and one routine template with the [live loop](../../crates/desktop/docs/live-loop.md). There are no model calls, no learning and no Rust changes.

- **Trigger** ([`purchase.json`](live/purchase.json)): the request's row is selected in Numbers, then its file in the Finder window `Intake`, within 60 s. [`profiles.json`](live/profiles.json) names the windows `Purchase requests` and `Intake`.
- **Routine** ([`purchase.routine.json`](live/purchase.routine.json)): history facts `[Category, Size]`. Exact matching groups the past rows by that pair, and every row in a group must have done the same thing. The current row's pair picks its group. The offer writes `Queue`, `Owner` and `Folder` into the row and moves `<ID>.txt` from `Intake` to the folder in the `Folder` column. It's shown in Numbers once Numbers is in front again.
- **Quiet prefix:** with Category or Size empty, there is no group, so Carry waits. The trigger comes only from the Finder selection after the row, so typing in Numbers starts nothing.
- **Conflicts:** Software + Large and New vendor + Large have no group, so the decision is Wait. Nothing is offered or written.

### Gaps

- **Conflicts don't ask yet.** A routine decision is Offer or Wait. Asking "IT review or Approval?" in the island needs the routine to return Ask when the facts point at different consistent groups. That's an agent change.
- **E needs an Owner value.** Every slot column must be filled in a past row and must change on Tab, and only one workflow can start a routine for an item. So E shares the template, and its Owner is `—`.
- **No drafts in the live demo.** A `text` slot fills fields of a window that is already open, and it applies to every branch. E has no draft, and Carry can't create the TextEdit document. The drafts and templates are data for now.
- **The `Folder` column exists for the file slot.** The file slot reads each past run's destination from a column. E's queue (`Done`) differs from its folder (`Archive`), so the queue can't double as the folder.
- **Category alone isn't enough.** With facts `[Category]`, Supplies mixes Approval and Done and Carry stays quiet on E, while Software + Large is guessed as IT review. The scenario `conflicting_category_and_size_offer_no_guess` catches that. "Category decides the value" in learning would still need a rule that combines two facts.

## Run the demo in the VM

`e2e/demo.sh` follows the [live checks](../README.md#run). It copies the kit to `~/Documents/carry-demo` because Numbers can't open documents on the VM share. It opens the table in Numbers (left) and `Intake` in Finder (right), hides other apps, and starts `carry-desktop --shell --live e2e/demo/live/demo.json` with `CARRY_FILE_ROOT` set to that copy. For each open request:

1. Bring `Intake` to the front with nothing selected, select the row, then type Category, Tab, Size and Return with real key events. Check that Carry stays quiet.
2. Select the row's ID again. In Finder, type the file name so that type-select picks it. Check the trigger, then bring Numbers to the front. A selection made by AppleScript alone didn't reliably reach capture, but typing does.
3. Branches: check that the offer writes the branch's Queue, Owner and Folder and moves the file, and that it changes nothing by itself. Tab must verify both changes, and Numbers and the folder must read them back. P-248 (B) checks that Esc writes nothing.
4. Conflicts: no offer within 6 s and nothing written. An `INFO` line notes that no island question appears.

```sh
python3 e2e/demo/generate.py            # on the host, into ~/CarryWork/demo
e2e/demo.sh                             # in the guest: 8 requests, about 3 minutes
DEMO_PACE=1.2 e2e/demo.sh record        # A, C and one conflict, with a cropped recording
```

| Variable | Default | Purpose |
| --- | --- | --- |
| `DEMO_SOURCE` | `/Volumes/My Shared Files/carry/demo`, then `~/CarryWork/demo` | Generated kit to copy |
| `DEMO_ROOT` | `~/Documents/carry-demo` | Working copy, replaced on every run |
| `DEMO_PACE` | `0` | Extra seconds between steps, for watching or recording |

`record` writes `demo.mov`, cropped to the Numbers and Finder windows and the island, which keeps the desktop widgets out of frame. In the VM, run from a copy of the repository in the guest's home. Reading Carry's log through the share lags, so the checks would miss lines that are already written. Each run also writes `<ID>-offer.png`, `<ID>-applied.png` and `<ID>-conflict.png` under `target/e2e/demo-<mode>-<time>/`.

## Run it on a Mac

From a clone with Python 3, Rust via rustup, Xcode Command Line Tools and Numbers, run one command.

```sh
python3 -B e2e/demo/run.py
```

This starts the [combined live shell](live/combined.json) with purchase routing, inventory recount and chat. Each run gets a new temporary Desk, an Inventory folder and separate memory. Keep the terminal open. Stop with Ctrl+C or **Quit Carry**. The first build downloads dependencies. The command leaves the sample files available for inspection.

- Without an exported `OPENAI_API_KEY`, try the local workflows and grammar commands. A key in a project file alone does not switch on autocomplete in this launcher.
- Export `OPENAI_API_KEY` before launch to enable AI chat and activity autocomplete. Eligible foreground text and examples can go to the model. Use fictional data. To share the front window with context questions, also set `CARRY_CHAT_SCREEN=1` and grant Screen Recording.
- In **Permissions…** check Accessibility for the launcher, Input Monitoring for the shortcut and Automation for Numbers and Finder. Restart after granting Accessibility. **Chat with Carry…** opens typed chat without a microphone.

In Finder, press **⇧⌘G** and paste the printed Desk path. Open **Purchase requests.csv** in Numbers. Name the table **Purchase requests**, leave the first rows visible at 125% zoom and open **Intake** in Finder list view.

1. Enter **New vendor** in D9 and **Standard** in E9. Select A9 (P-241), wait two seconds, then select **P-241.txt** in Intake within 60 seconds. Return to Numbers.
2. Wait for the full handoff offer. One **Tab** fills F9:H9 with **Vendor review**, **Sam** and **Vendor review** and moves the file into **Vendor review**. Check both the row and folder.
3. Repeat with P-248 on row 2 using **Renewal** and **Standard**. Use **Esc**. The cells should remain blank and the file should stay in Intake.
4. Try P-246 on row 4 with **Software** and **Large**. No matching workflow history exists. For a strict silence test run without a key so independent typing suggestions are off.

The sibling Inventory folder contains [recount fixtures](../scenarios/inventory-recount.md). For an offline setup check, `python3 -B e2e/demo/run.py --dry-run` prepares the fictional files and prints the command without launching Carry. Run the launcher checks with `python3 -B e2e/demo/test_run.py`.
