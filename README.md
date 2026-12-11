# Carry

Native desktop workflow assistant.

- `crates/core` is the platform-independent library. Future native Swift and Windows clients can use it through a separate FFI crate.
- `crates/desktop` is the Rust desktop client scaffold for the future shared Rune UI. Integrate Agent Desktop through a platform adapter.

## Proposed plan and architecture

- [Short project plan](docs/plan.md).
- [High-level architecture and three-person team split](docs/team-architecture.md).
- [Agent-first architecture and Mermaid charts](docs/agent-architecture.md).

Run `cargo test --locked --workspace` from the repo root. See [CI](.github/workflows/ci.yml) for the full check list.
