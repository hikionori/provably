#!/usr/bin/env bash
# The compiler sidecar is a separate locked workspace. Normal applications
# depending on provably never link to rustc_private.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/compiler-pins

compiler_components() {
    local components
    rustup which --toolchain "$toolchain" rustc >/dev/null 2>&1 || return 1
    rustup which --toolchain "$toolchain" cargo >/dev/null 2>&1 || return 1
    components=$(rustup component list --toolchain "$toolchain" --installed) || return 1
    grep -q '^rustc-dev-' <<<"$components" && grep -q '^llvm-tools-' <<<"$components"
}

if [[ ${PROVABLY_OFFLINE:-0} == 1 ]]; then
    export CARGO_NET_OFFLINE=true
    if ! compiler_components; then
        echo "Offline bootstrap needs $toolchain with rustc-dev and llvm-tools-preview. Install it online with bash scripts/bootstrap-driver.sh." >&2
        exit 1
    fi
elif ! compiler_components; then
    rustup toolchain install "$toolchain" --profile minimal --component rustc-dev,llvm-tools-preview --no-self-update
fi
for tool in rustc cargo; do
    version=$(rustup run "$toolchain" "$tool" -vV)
    pin="${tool}_commit"
    if ! grep -Fxq "commit-hash: ${!pin}" <<<"$version"; then
        echo "Unexpected $tool version in $toolchain. Reinstall that pinned toolchain with Rustup." >&2
        exit 1
    fi
done
cargo +"$toolchain" build -Zchecksum-freshness --locked --release --manifest-path driver/Cargo.toml \
    --target-dir driver/target
echo "Built $PWD/driver/target/release/provably-driver"
