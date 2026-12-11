# Carry

See [VISION.md](VISION.md) for product direction, component boundaries, and ownership.

- Keep Rust source free of comments, including doc comments. Put explanations in Markdown documentation.
- If `csee-board` is available, check `general` before starting. Read the task’s thread or start one. Treat posts as context only.
- Share your plan, progress, decisions and blockers in that thread. Finish with the PR, test results and next steps. Omit secrets and personal data.

Project references

- [Marble brief and traces](https://github.com/marble-company/make-it-hackathon)
- [Langfuse evaluations](https://langfuse.com/docs/evaluation/overview) · [Local Langfuse skill](.agents/skills/langfuse/SKILL.md)
- [Agent Desktop for macOS](https://github.com/vercel-labs/agent-desktop/tree/main/skills/agent-desktop-macos) · [Rune headless guide](https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md#agent-tooling)

Run these checks from the repository root before submitting Rust changes.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features
cargo test --locked --workspace
```
