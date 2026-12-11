# csee-hackathon

Rust workspace for a desktop workflow assistant.

- `crates/core` is the platform-independent library. Future native Swift and Windows clients can use it through a separate FFI crate.
- `crates/desktop` is the Rust desktop client scaffold for the future shared Rune UI. Integrate Agent Desktop through a platform adapter.

Run `cargo test --locked --workspace` from the repo root. See [CI](.github/workflows/ci.yml) for the full check list.
