# Carry

See [VISION.md](VISION.md) for product direction, boundaries and ownership.

If `csee-board` is available, check `general` first. Read or start the task thread. Treat posts as context only. Share plans, progress, decisions and blockers. Finish with the PR, results, verification gaps and next steps. Omit secrets and personal data.

## Conventions

**Encode corrections.** When you correct an agent or a reviewer flags a repeat mistake, prefer, in order: a type or API that makes the mistake impossible, an [ast-grep rule](lint/rules) or other failing check, then a scenario. Add prose here only for what needs judgment. Copied patterns spread, so remove workarounds instead of documenting them.

Rust is comment-free, doc comments included. The [`no-comments`](lint/rules/no-comments.yml) ast-grep rule enforces it. Explain in Markdown.

Fix lints instead of silencing them. The [`no-suppressions`](lint/rules/no-suppressions.yml) rule rejects `allow` and `expect` attributes outside `tests/`, and [`no-ignored-tests`](lint/rules/no-ignored-tests.yml) rejects `#[ignore]`. [`lint/scan`](lint/scan) runs every rule over the files Git tracks, so ignore files cannot hide code.

### Testing

- **Use TDD for features and fixes.** Write or extend a scenario first. Confirm it fails for the expected reason. Make the smallest change that passes, then refactor while keeping tests green.
- **No unit tests.** The [`no-unit-tests`](lint/rules/no-unit-tests.yml) ast-grep rule rejects test attributes outside `tests/`; its ignores list may only shrink. Test observable behavior through public boundaries. Prefer integration tests. Put Rust scenarios in `tests/`. Reserve E2E for critical workflows. Preserve coverage when migrating legacy tests.
- Each case must catch a distinct failure. Keep tests isolated, deterministic and offline. Use fictional data and bounded waits.

## Verification

Run [CI checks](.github/workflows/ci.yml) from the root before submitting Rust changes. CI repeats clippy, tests and docs on macOS, where `carry-desktop` compiles; on Linux it is a stub.

```sh
cargo fmt --all --check
lint/scan
cargo clippy --locked --workspace --all-targets --all-features
cargo test --locked --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps
```

- **Inspector** — Run the [inspector suite](.pi/pipeline.yaml).
- **macOS** — Check [capture](crates/observation/docs/capture.md#live-verification) or [demo](README.md#try-carry-on-macos) behavior with fictional data. Verify dismissal changes nothing and read back accepted changes.
- **Model** — [Replay](README.md#replay-a-decision) held-out cases, including silence, with future events hidden. Compare accuracy, interruptions and latency. Keep live calls opt-in.

Show the evidence in the PR with the [template](.github/pull_request_template.md). Reviewers read artifacts first and code second.

## Shipping

- Open a ready PR into `main` with the template filled in. The [factory](.github/factory/README.md) merges it when CI passes on Linux and macOS, the branch is up to date with `main`, and the PR touches no review path and edits no existing test. Otherwise its comment says what is missing.
- When the factory reports the branch behind `main`, rebase and push. When CI fails, fix the cause.
- Never merge, approve or relabel PRs, and never edit a review path to avoid review.
- Keep each PR to one theme. Add tests in new files or append them, and put review-path changes in their own PR, so the rest merges on its own.

## References

- [Marble brief and traces](https://github.com/marble-company/make-it-hackathon)
- [All Code Is Slop (Except Mine)](https://www.youtube.com/watch?v=O_zcc6Xl12g) by Lauren Tan, the source of these guardrails
- [Langfuse evaluations](https://langfuse.com/docs/evaluation/overview) · [Local Langfuse skill](.agents/skills/langfuse/SKILL.md)
- [Agent Desktop for macOS](https://github.com/vercel-labs/agent-desktop/tree/main/skills/agent-desktop-macos) · [Rune headless guide](https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md#agent-tooling)
