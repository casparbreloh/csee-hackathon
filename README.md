# Carry

Work in your app as usual. Fill the same kind of empty field on two different records. On a third matching record, Carry shows the proposed value in grey. **Tab** advances through the fields. The final Tab applies the preview and reads it back. **Escape** or typing cancels the preview.

This branch is a focused prototype for forms and editable table cells. It does not submit forms, navigate on your behalf or move files. The team’s full Numbers, Finder and workflow integrations live on `main`.

## Try it

Start with a dedicated Agent Browser session on a trusted test page. Carry attaches to an existing named session and pins the first usable origin. Use a secure top-level page or localhost. Give each record a stable ID, context labels and visible, labelled text inputs. Carry can read table headings, definition lists and read-only inputs. With automatic discovery it needs a single identifying value containing digits.

```sh
cargo run --locked -- --browser work --trace
cargo run --locked -- --browser work --item Ticket --match Kind --trace
cargo run --locked -- --app 'Print Desk' --item Ticket --match Kind --trace
```

Choose one command. Replace the session, app and labels with yours. Focus the first empty target. Edit two records by hand and switch to the next within the same scope. The native adapter uses Agent Desktop accessibility handles and a Rune overlay for one field at a time. On macOS grant Accessibility and keyboard access. Windows and Linux use a clickable marker where the desktop exposes reliable placement. Only macOS has live native verification.

## One decision loop

[Activity](src/agent/activity.rs) waits for focus to settle and records manual edits separately for each workspace. [Memory](src/memory.rs) finds a supported pattern and can copy a varying value from the new record. The [agent](src/agent/mod.rs) selects one proposal. [Review](src/agent/review.rs) binds the focused field to that proposal. The [browser](src/adapters/browser/) and [desktop](src/adapters/desktop.rs) recheck the target before each write. If verification fails, execution stops. An earlier write may remain.

Memory lasts for the session. `--memory PATH` saves examples, including raw labels and values, in local plaintext. Use a private directory. Stop the watcher and run `cargo run --locked -- --memory PATH --forget` to clear it.

For a **local experiment** add `--infer Issue` to an explicit `--item` command. Set `CARRY_MODEL_URL` to a loopback Responses API root such as `http://127.0.0.1:8080/v1` and `CARRY_MODEL` to the served model. Only the named descriptions from the current record and examples enter inference. Their text may contain sensitive data. The model can select a learned group or abstain. It cannot supply field values. It still makes unwanted suggestions on unfamiliar work.

## Verify

```sh
lint/approval
cargo test --locked
cargo run --locked --no-default-features --bin eval -- evals/focus.jsonl
CARRY_FLOWS=evals/activity.jsonl cargo test --locked --no-default-features --test flows replay_activity -- --nocapture
cargo build --locked --bin carry --example browser-check
python3 -B e2e/browser.py
```

`lint/approval` compiles the offline evaluator without the app and checks that Rust rejects skipped, repeated or substituted approvals. The last check needs `agent-browser` on PATH and `AGENT_BROWSER_EXECUTABLE_PATH` pointing to Chromium. It uses a temporary browser profile and a fictional local app.

[Focus cases](evals/focus.jsonl) evaluate one decision against prior examples. [Activity flows](evals/activity.jsonl) replay a sequence of settled observations with a simulated clock. Each line starts with fresh memory. Only the current event reaches the agent. The runner compares the full ordered changes with `expect`, dismisses every offer and fails on any mismatch, model call or write. Point `CARRY_FLOWS` at another JSONL file to score generated histories.

`--trace` emits counts, timings and outcomes with no field contents. Decision time starts with the observed change and excludes rendering. The evaluator reports accuracy, interruptions and decision percentiles. `--langfuse` enables export with `LANGFUSE_BASE_URL`, `LANGFUSE_SECRET_KEY` and either `LANGFUSE_PUBLIC_KEY` or `LANGFUSE_PROJECT_ID`.
