#!/usr/bin/env bash
# Exercise only disposable local prefixes. Precondition: the checkout has
# completed bootstrap and fetched the locked Rust dependencies.
set -euo pipefail
umask 077
previous=()
if (($#)); then
    if [[ $# != 2 || $1 != --previous-bundle ]]; then
        echo 'Usage: bash scripts/test-install.sh [--previous-bundle TRUSTED_DIRECTORY]' >&2
        exit 2
    fi
    previous=("$(realpath -e -- "$2")")
    [[ -f ${previous[0]}/INSTALL.sha256 ]] || { echo 'Missing previous bundle manifest' >&2; exit 2; }
fi
cd "$(dirname "$0")/.."
checkout=$PWD
tmp=$(realpath "$(mktemp -d)")
trap 'rm -rf -- "$tmp"' EXIT
prefix="$tmp/private prefix"
export CARGO_NET_OFFLINE=true
unset ANTT Z3 PROVABLY_DRIVER
export XDG_CACHE_HOME="$tmp/user-cache"

expect_refusal() {
    if bash scripts/install.sh --offline --prefix "$1" >"$tmp/conflict.log" 2>&1; then
        echo "unexpected install success for $1" >&2
        exit 1
    fi
    grep -F -- "$2" "$tmp/conflict.log"
}

if RUSTUP_HOME="$tmp/no-toolchain" PROVABLY_OFFLINE=1 bash scripts/bootstrap-driver.sh >"$tmp/compiler.log" 2>&1; then
    echo 'unexpected offline success with no Rust toolchain' >&2
    exit 1
fi
grep -Fq 'Offline bootstrap needs' "$tmp/compiler.log"
bash validation/install/compiler.sh

mkdir -p "$tmp/occupied/bin" "$tmp/unmanaged/libexec/provably"
printf 'keep this file\n' >"$tmp/occupied/bin/cargo-provably"
expect_refusal "$tmp/occupied" 'refusing to overwrite'
grep -Fxq 'keep this file' "$tmp/occupied/bin/cargo-provably"
expect_refusal "$tmp/unmanaged" 'unmanaged directory'
mkdir -p "$tmp/dangling/bin"
ln -s -- elsewhere "$tmp/dangling/bin/provably-driver"
expect_refusal "$tmp/dangling" 'refusing to overwrite'
[[ $(readlink "$tmp/dangling/bin/provably-driver") == elsewhere ]]

mkdir -p "$tmp/linked" "$tmp/elsewhere"
ln -s "$tmp/elsewhere" "$tmp/linked/bin"
expect_refusal "$tmp/linked" 'unsafe directory'
[[ -z $(find "$tmp/elsewhere" -mindepth 1 -print -quit) ]]
mkdir -m 770 "$tmp/shared"
expect_refusal "$tmp/shared" 'group or world writable directory'

bash scripts/install.sh --offline --prefix "$prefix"
current="$prefix/libexec/provably/current"
installed=$(realpath "$current")
(cd "$installed" && sha256sum --check --strict --quiet INSTALL.sha256)
for module in reals/src/Rational.antt solver/examples/src/Rational.antt; do
    cmp "target/tools/antt/lib/$module" "$installed/tools/antt/lib/$module"
done
bash scripts/install.sh --offline --prefix "$prefix"
[[ $(realpath "$current") == "$installed" ]]

bash validation/install/upgrade.sh "$installed" "${previous[@]}"

# Keep discovery independent of commands already in the user's Cargo home.
mkdir "$tmp/consumer-home"
ln -s "$(realpath "${CARGO_HOME:-$HOME/.cargo}/registry")" "$tmp/consumer-home/registry"
export CARGO_HOME="$tmp/consumer-home"
export PATH="$prefix/bin:$PATH" CARGO_TARGET_DIR="$tmp/target"
export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
cd "$tmp"
cargo +nightly-2026-08-15 new --offline --lib --vcs none consumer
cd consumer
cargo +nightly-2026-08-15 add --offline provably --path "$installed/provably"
cat > src/lib.rs <<'RS'
use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 { balance - amount }
RS
cargo +nightly-2026-08-15 check --locked --offline
cargo +nightly-2026-08-15 provably doctor | tee "$tmp/doctor.log"
grep -Fq -- "$installed/tools/antt" "$tmp/doctor.log"
grep -Fq -- "$installed/tools/z3/bin/z3" "$tmp/doctor.log"
grep -Fq -- "$installed/bin/provably-driver" "$tmp/doctor.log"
cargo +nightly-2026-08-15 provably
cargo +nightly-2026-08-15 provably check --locked --backend z3 --no-cache
for run in first second; do
    cargo +nightly-2026-08-15 provably check --locked --backend z3 --format json >"$tmp/$run.json"
done
python3 -I - "$tmp/first.json" "$tmp/second.json" <<'PYTHON'
import json
import sys

for path, expected in zip(sys.argv[1:], (False, True)):
    with open(path, encoding="utf-8") as report:
        rows = json.load(report)["results"]
    assert len(rows) == 1 and rows[0]["cached"] is expected, rows
PYTHON

# Time an installed consumer while its successful cache entry is still present.
python3 -I "$checkout/scripts/bench.py" --binary "$prefix/bin/cargo-provably" \
    --manifest-path "$PWD/Cargo.toml" --runs 1 --backend z3 > "$tmp/benchmark.json"
python3 -I - "$tmp/benchmark.json" "$installed" <<'PYTHON'
import hashlib
import json
from pathlib import Path
import sys

report = json.loads(Path(sys.argv[1]).read_text())
for key, path in [
    ("cargo_lock_sha256", Path("Cargo.lock")),
    ("bundle_sha256", Path(sys.argv[2]) / "INSTALL.sha256"),
]:
    assert report[key] == hashlib.sha256(path.read_bytes()).hexdigest()
assert report["selected"] == "consumer::lib::consumer::withdraw"
assert report["targets"][0]["target_triple"] == "x86_64-unknown-linux-gnu"
assert len(report["samples"]) == 1
for sample in [report["warmup"], report["samples"][0]]:
    assert 0 < sample["verification_us"] <= sample["wall_us"]
    assert 0 < sample["frontend_us"] <= sample["wall_us"]
PYTHON

# Damage a relevant file in the temporary prefix. An unrelated solver
# check still validates its own tools without reading the AnTT library.
module="$installed/tools/antt/lib/reals/src/Rational.antt"
cp "$module" "$tmp/saved.antt"
printf '\n' >> "$module"
if cargo +nightly-2026-08-15 provably >"$tmp/changed.log" 2>&1; then
    echo 'unexpected success with a modified AnTT module' >&2
    exit 1
fi
grep -Fq 'installed file changed' "$tmp/changed.log"
cargo +nightly-2026-08-15 provably check --backend z3 --no-cache
cp "$tmp/saved.antt" "$module"

mv "$installed/INSTALL.sha256" "$tmp/manifest"
if cargo +nightly-2026-08-15 provably check --backend z3 >"$tmp/missing.log" 2>&1; then
    echo 'unexpected success with a missing manifest' >&2
    exit 1
fi
grep -Fq 'invalid Provably installation' "$tmp/missing.log"
mv "$tmp/manifest" "$installed/INSTALL.sha256"

sed -i 's/balance - amount/0/' src/lib.rs
if cargo +nightly-2026-08-15 provably check --backend z3 --format json > "$tmp/failure.json"; then
    echo 'unexpected success on mutated Rust' >&2
    exit 1
fi
python3 -I - "$tmp/failure.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as report:
    rows = json.load(report)["results"]
assert len(rows) == 1 and rows[0]["function"].endswith("::withdraw"), rows
assert rows[0]["status"] in ("Unknown", "Disproven") and rows[0]["counterexample"], rows
PY
if python3 -I "$checkout/scripts/bench.py" --binary "$prefix/bin/cargo-provably" \
    --manifest-path "$PWD/Cargo.toml" --runs 1 --backend z3 >"$tmp/failed-benchmark.log" 2>&1; then
    echo 'unexpected benchmark success on mutated Rust' >&2
    exit 1
fi
grep -Fq 'Verification failed' "$tmp/failed-benchmark.log"

# A missing installed component must not pick up the development checkout.
mv "$installed/tools/z3/bin/z3" "$tmp/held-z3"
if cargo +nightly-2026-08-15 provably doctor; then
    echo 'unexpected fallback for missing bundled Z3' >&2
    exit 1
fi
echo 'Offline installation, isolation and mutation checks passed.'
