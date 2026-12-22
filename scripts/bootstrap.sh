#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
pin=3237c1496bb7566637d2bacf51c67d8c984d4e56
rustup toolchain install nightly-2026-08-15 --profile minimal
mkdir -p target/tools
if [[ ! -e target/tools/antt ]]; then
  curl -fsSL "https://codeload.github.com/anthropics/rattle/tar.gz/$pin" -o target/tools/rattle.tar.gz
  tar xzf target/tools/rattle.tar.gz -C target/tools --strip-components=1 "rattle-$pin/antt"
fi
cd target/tools/antt
CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64 cargo +nightly-2026-08-15 build --release --locked -j4 -p antt -p antt-core
