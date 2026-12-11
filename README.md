# csee-hackathon

Rust workspace for desktop task autocomplete.

- `crates/core` is the platform-independent library. Future native Swift and Windows clients can use it through a separate FFI crate.
- `crates/desktop` is the Rust desktop client scaffold for the future shared Rune UI. Integrate Agent Desktop through a platform adapter.

Run `cargo build --locked --workspace` from the repo root.
