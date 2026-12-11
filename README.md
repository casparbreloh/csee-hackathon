# Carry

Native desktop workflow assistant.

- `crates/observation` (`carry-observation`): event collection, parsing, normalization and filtering; teammate 1.
- `crates/agent` (`carry-agent`): platform-independent agent loop, workflow creation and execution; teammates 2 and 3.
- `crates/desktop` (`carry-desktop`): application wiring, future Rune UI and native action adapters; teammate 1 owns UI, teammate 3 owns action adapters.
- These are compiling crate skeletons only. Desktop depends on both libraries; event sources, contracts, loops, tools and UI are not implemented yet.

## Proposed plan and architecture

- [Short project plan](docs/plan.md).
- [High-level architecture and three-person team split](docs/team-architecture.md).
- [Agent-first architecture and Mermaid charts](docs/agent-architecture.md).

Run `cargo test --locked --workspace` from the repo root. See [CI](.github/workflows/ci.yml) for the full check list.
