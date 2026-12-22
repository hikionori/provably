#!/usr/bin/env bash
# The compiler sidecar is a separate locked workspace. Normal applications
# depending on provably never link to rustc_private.
set -euo pipefail
cd "$(dirname "$0")/.."
toolchain=nightly-2026-08-15
if [[ ${PROVABLY_OFFLINE:-0} == 1 ]]; then
    export CARGO_NET_OFFLINE=true
    rustup which --toolchain "$toolchain" rustc >/dev/null
else
    rustup toolchain install "$toolchain" --profile minimal --component rustc-dev,llvm-tools-preview
fi
cargo +"$toolchain" build --locked --release --manifest-path driver/Cargo.toml \
    --target-dir driver/target
echo "Built $PWD/driver/target/release/provably-driver"
