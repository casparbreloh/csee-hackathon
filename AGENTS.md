# Carry

See the [prototype guide](README.md) for the product boundary and entry points.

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

Run [CI checks](.github/workflows/ci.yml) from the root before submitting Rust changes. CI runs Clippy, tests and docs on Linux and macOS and checks the desktop build on Windows.

```sh
cargo fmt --all --check
lint/scan
cargo clippy --locked --workspace --all-targets --all-features
cargo test --locked --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps
```

- **Browser** — Run the [headless scenarios](README.md#verify) in a dedicated local session.
- **Native** — Verify the Rune marker with fictional data on a dedicated machine. Check that dismissal leaves the target empty and read back accepted values independently.
- **Model** — Replay held-out cases with future events hidden. Include quiet cases. Report accuracy, interruptions, model calls and latency. Keep inference and export opt-in.

Show the evidence in the PR with the [template](.github/pull_request_template.md). Reviewers read artifacts first and code second.

## References

- [Marble brief and traces](https://github.com/marble-company/make-it-hackathon)
- [All Code Is Slop (Except Mine)](https://www.youtube.com/watch?v=O_zcc6Xl12g) by Lauren Tan, the source of these guardrails
- [Langfuse evaluations](https://langfuse.com/docs/evaluation/overview) · [Local Langfuse skill](.agents/skills/langfuse/SKILL.md)
- [Agent Desktop for macOS](https://github.com/vercel-labs/agent-desktop/tree/main/skills/agent-desktop-macos) · [Rune headless guide](https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md#agent-tooling)
