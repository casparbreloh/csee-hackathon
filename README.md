# csee-hackathon

Rust workspace for desktop task autocomplete.

- `crates/core` is the platform-independent library. Future native Swift and Windows clients can use it through a separate FFI crate.
- `crates/shell` is the empty Rust entry point for the future shared Rune UI. Integrate Agent Desktop at the shell or platform adapter boundary.

Run `cargo build --locked --workspace` from the repo root.
