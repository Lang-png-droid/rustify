#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
cargo test --bin rustify
cargo clippy --all-targets -- -D warnings
cargo check
