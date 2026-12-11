# AGENTS.md

Keep this file brief. Carry is a native desktop workflow assistant for CSEE × OpenAI.

- [Marble brief and traces](https://github.com/marble-company/make-it-hackathon). Use demonstrations to identify when to offer, ask, or wait in one fictional workflow across two Mac apps.
- Rust workspace. Keep `crates/core` platform-independent. Put Rune, native UI, and desktop drivers outside the core.
- [Langfuse evals](https://langfuse.com/docs/evaluation/overview). Compare variants on offer accuracy, interruptions, verified completion, and latency.
- For integration work, use the [Langfuse skill](.agents/skills/langfuse/SKILL.md), [Agent Desktop macOS skill](https://github.com/vercel-labs/agent-desktop/tree/main/skills/agent-desktop-macos), and [Rune headless guide](https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md#agent-tooling).
