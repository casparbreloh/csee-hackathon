#!/usr/bin/env bash
set -euo pipefail

export CARGO_BUILD_WARNINGS=deny

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features
cargo test --locked --workspace
cargo test --locked --workspace --all-features --release
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps
cargo build --locked --workspace --all-features --release
