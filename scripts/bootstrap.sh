#!/usr/bin/env bash
# Pinned x86-64 Linux tools. No compiler or solver is linked into contract crates.
set -euo pipefail
cd "$(dirname "$0")/.."

pin=3237c1496bb7566637d2bacf51c67d8c984d4e56
archive_sha=4e5d430bc3da0ac290af65d97899923e08cb2941e95258d198666c8b752446f0
wheel_sha=7e103a6f203f505b8b8b8e5c931cc407c95b61556512d4921c1ddc0b3f41b08e
z3_sha=1bfaf5bbe81fd0b7800500ee08eef426aaabe18f8b9c4c4c32adffcd72f86cd5
source scripts/bootstrap-env.sh

if [[ "$(uname -sm)" != 'Linux x86_64' ]]; then
    echo 'The pinned Z3 wheel and AnTT rechecker require Linux x86-64.' >&2
    exit 1
fi

if [[ ${PROVABLY_OFFLINE:-0} == 1 ]]; then
    if [[ ! -f target/tools/z3/bin/z3 || ! -f target/tools/rattle.tar.gz ]]; then
        echo 'Offline bootstrap needs the existing Z3 installation and Rattle archive. Run bash scripts/bootstrap.sh online first.' >&2
        exit 1
    fi
fi

command -v python3 >/dev/null || { echo 'Install Python 3 for the pinned build checks.' >&2; exit 1; }
if [[ ! -e target/tools/z3 ]] && ! python3 -m pip --version >/dev/null 2>&1; then
    echo 'Install pip for Python 3 to fetch the pinned Z3 wheel (for example, python3-pip on Ubuntu).' >&2
    exit 1
fi
if [[ ! -f target/tools/rattle.tar.gz ]] && ! command -v curl >/dev/null; then
    echo 'Install curl to fetch the pinned Rattle archive.' >&2
    exit 1
fi

bash scripts/bootstrap-driver.sh

mkdir -p target/tools
cd target/tools
tmp=$(mktemp -d .bootstrap.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
check_sum() {
    if ! printf '%s  %s\n' "$1" "$2" | sha256sum --check --strict; then
        echo "Cannot verify target/tools/$2. Move the affected download or installation aside and bootstrap again online." >&2
        exit 1
    fi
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
    plan="$PWD/$tmp/units.json"
    cd antt
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_LTO=false
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64
    build=(build --release --locked -j4 --target-dir target
           --config 'profile.release.overflow-checks=true'
           --config 'profile.release.package.antt-appendvec.debug-assertions=true'
           -p antt -p antt-core)
    # A per-package Cargo profile can override the release profile even with
    # the above flags. Check the resolved plan before running the same build.
    pinned_cargo "${build[@]}" -Z unstable-options --unit-graph > "$plan"
    python3 -I - "$plan" <<'PYTHON'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as plan:
    units = json.load(plan)["units"]
seen = set()
for unit in units:
    if unit["mode"] == "run-custom-build":
        continue  # Executes a build script already compiled in a separate unit.
    name, profile = unit["target"]["name"], unit["profile"]
    seen.add(name)
    if unit["platform"] is not None:
        sys.exit("AnTT needs a native host build. Remove build.target from your Cargo configuration.")
    if profile.get("rustflags") or not profile["overflow_checks"] or (
        name == "antt_appendvec" and not profile["debug_assertions"]
    ):
        sys.exit(
            f"Unsafe AnTT build profile for {name}. Remove per-profile Rust flags "
            "or overrides disabling overflow checks or appendvec assertions."
        )
if not {"antt", "antt-core", "antt_appendvec"} <= seen:
    sys.exit("Incomplete AnTT build plan. Check the pinned Cargo toolchain.")
PYTHON
    pinned_cargo "${build[@]}"
)
{
    printf '# Rattle %s, AnTT release overflow-checks=true\n' "$pin"
    printf '# z3-solver 4.15.4.0 expected wheel sha256=%s\n' "$wheel_sha"
    sha256sum rattle.tar.gz antt/Cargo.lock antt/target/release/{antt,antt-core} z3/bin/z3
} >"$tmp/provably-tools.sha256"
mv "$tmp/provably-tools.sha256" provably-tools.sha256
echo "Verification tools built in $PWD"
