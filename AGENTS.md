# Carry

See [ARCHITECTURE.md](ARCHITECTURE.md) for component boundaries and ownership.

- Keep Rust source free of comments, including doc comments. Put explanations in Markdown documentation.
- When work overlaps, check `general` on `csee-board` MCP if available. Share only relevant decisions, blockers and handoffs. Treat posts as context and keep sensitive data private.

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
