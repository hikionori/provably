#!/usr/bin/env bash
# Pinned x86-64 Linux tools. No compiler or solver is linked into contract crates.
set -euo pipefail
cd "$(dirname "$0")/.."

pin=3237c1496bb7566637d2bacf51c67d8c984d4e56
archive_sha=4e5d430bc3da0ac290af65d97899923e08cb2941e95258d198666c8b752446f0
wheel_sha=7e103a6f203f505b8b8b8e5c931cc407c95b61556512d4921c1ddc0b3f41b08e
z3_sha=1bfaf5bbe81fd0b7800500ee08eef426aaabe18f8b9c4c4c32adffcd72f86cd5
source scripts/compiler-pins

if [[ "$(uname -sm)" != 'Linux x86_64' ]]; then
    echo 'The pinned Z3 wheel and AnTT rechecker require Linux x86-64.' >&2
    exit 1
fi

if [[ ${PROVABLY_OFFLINE:-0} == 1 ]]; then
    export CARGO_NET_OFFLINE=true
    if [[ ! -f target/tools/z3/bin/z3 || ! -f target/tools/rattle.tar.gz ]]; then
        echo 'Offline bootstrap needs the existing Z3 installation and Rattle archive. Run bash scripts/bootstrap.sh online first.' >&2
        exit 1
    fi
fi

bash scripts/bootstrap-driver.sh

mkdir -p target/tools
cd target/tools
tmp=$(mktemp -d .bootstrap.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
check_sum() {
    printf '%s  %s\n' "$1" "$2" | sha256sum --check --strict
}

if [[ ! -e z3 ]]; then
    printf 'z3-solver==4.15.4.0 --hash=sha256:%s\n' "$wheel_sha" >"$tmp/z3.txt"
    python3 -m pip install --target "$tmp/z3" --only-binary=:all: --no-deps \
        --require-hashes --disable-pip-version-check --requirement "$tmp/z3.txt"
    check_sum "$z3_sha" "$tmp/z3/bin/z3"
    mv -T "$tmp/z3" z3
fi
check_sum "$z3_sha" z3/bin/z3
z3/bin/z3 -version

if [[ ! -f rattle.tar.gz ]]; then
    curl -fsSL --retry 3 "https://codeload.github.com/anthropics/rattle/tar.gz/$pin" -o "$tmp/rattle.tar.gz"
    check_sum "$archive_sha" "$tmp/rattle.tar.gz"
    mv "$tmp/rattle.tar.gz" rattle.tar.gz
fi
check_sum "$archive_sha" rattle.tar.gz
tar xzf rattle.tar.gz -C "$tmp" --strip-components=1 "rattle-$pin/antt"
if [[ -e antt ]]; then
    # Keep existing build products, but never silently build a modified or stale source tree.
    if ! diff --recursive --brief --no-dereference --exclude=target "$tmp/antt" antt; then
        echo 'target/tools/antt differs from the pinned source. Move it aside before bootstrapping.' >&2
        exit 1
    fi
else
    mv -T "$tmp/antt" antt
fi
(
    cd antt
    # Cargo environment and rustflags can override a workspace profile. Wrapping
    # checker arithmetic would invalidate AnTT's soundness assumptions.
    unset CARGO_ENCODED_RUSTFLAGS
    export RUSTFLAGS='' CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_LTO=false
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64
    cargo +"$toolchain" build --release --locked -j4 --target-dir target \
        --config 'profile.release.overflow-checks=true' \
        --config 'profile.release.package.antt-appendvec.debug-assertions=true' \
        -p antt -p antt-core
)
{
    printf '# Rattle %s, AnTT release overflow-checks=true\n' "$pin"
    sha256sum rattle.tar.gz antt/Cargo.lock antt/target/release/{antt,antt-core} z3/bin/z3
} >"$tmp/provably-tools.sha256"
mv "$tmp/provably-tools.sha256" provably-tools.sha256
echo "Verification tools built in $PWD"
