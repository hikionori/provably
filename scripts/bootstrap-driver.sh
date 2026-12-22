#!/usr/bin/env bash
# The compiler sidecar is a separate locked workspace. Normal applications
# depending on provably never link to rustc_private.
set -euo pipefail
cd "$(dirname "$0")/.."
toolchain=nightly-2026-08-15
rustup toolchain install "$toolchain" --profile minimal --component rustc-dev,llvm-tools-preview
cargo +"$toolchain" build --locked --release --manifest-path driver/Cargo.toml \
    --target-dir driver/target
echo "Built $PWD/driver/target/release/provably-driver"
