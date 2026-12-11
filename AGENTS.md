# AGENTS.md

Keep this file brief. We're building a native desktop workflow assistant for CSEE × OpenAI.

- [Marble brief and traces](https://github.com/marble-company/make-it-hackathon). One fictional workflow across two Mac apps.
- Rust workspace. Keep `crates/core` platform-independent. Put Rune, native UI, and desktop drivers outside the core. Verify with `bash scripts/check.sh`.
- [Langfuse evals](https://langfuse.com/docs/evaluation/overview). Compare variants on offer accuracy, interruptions, verified completion, and latency.
