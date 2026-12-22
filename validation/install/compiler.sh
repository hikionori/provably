#!/usr/bin/env bash
# Check effective rustc flags as well as Cargo's resolved AnTT profiles.
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp=$(realpath "$(mktemp -d)")
trap 'rm -rf -- "$tmp"' EXIT
mkdir "$tmp/src" "$tmp/.cargo"
printf 'fn main() {}\n' > "$tmp/src/main.rs"
cat > "$tmp/Cargo.toml" <<'TOML'
[workspace]
[package]
name = "overflow-probe"
version = "0.0.0"
edition = "2024"
[profile.release]
overflow-checks = false
TOML
cat > "$tmp/.cargo/config.toml" <<'TOML'
[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "overflow-checks=no"]
TOML
export RUSTC=/bin/false RUSTC_WRAPPER=/bin/false CARGO_BUILD_TARGET=wasm32-unknown-unknown
export RUSTFLAGS=-Coverflow-checks=no CARGO_ENCODED_RUSTFLAGS=-Coverflow-checks=no
export CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=false
export CARGO_UNSTABLE_PROFILE_RUSTFLAGS=true
export CARGO_BUILD_BUILD_DIR="$tmp/consumer/build" CARGO_TARGET_DIR="$tmp/consumer/target"
source scripts/bootstrap-env.sh
cd "$tmp"
pinned_cargo rustc --release --offline --target-dir target -- --print cfg > cfg
grep -Fxq overflow_checks cfg || { echo 'Host compiler lost overflow checks' >&2; exit 1; }
[[ ! -e "$tmp/consumer" && ! -v CARGO_TARGET_DIR && ! -v CARGO_BUILD_BUILD_DIR ]] || {
    echo 'Host build used the consumer output directories' >&2
    exit 1
}

# Simulate a per-package flag that Cargo can apply after resolving a checked
# profile. On the pinned compiler, disabling this feature rejects the config.
cat >> .cargo/config.toml <<'TOML'
[unstable]
profile-rustflags = true
[profile.release.package.overflow-probe]
rustflags = ["-Coverflow-checks=no"]
TOML
if pinned_cargo rustc --release --offline --target-dir target \
    --config 'profile.release.overflow-checks=true' \
    --config 'profile.release.package.overflow-probe.debug-assertions=true' \
    -- --print cfg > cfg 2> compiler.log; then
    echo 'Unexpected acceptance of inherited per-package rustflags' >&2
    exit 1
fi
grep -Fq 'profile-rustflags' compiler.log || { cat compiler.log >&2; exit 1; }
