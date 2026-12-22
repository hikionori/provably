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
source scripts/bootstrap-env.sh
cd "$tmp"
pinned_cargo rustc --release --offline --target-dir target -- --print cfg > cfg
grep -Fxq overflow_checks cfg || { echo 'Host compiler lost overflow checks' >&2; exit 1; }
