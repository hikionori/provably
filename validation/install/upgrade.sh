#!/usr/bin/env bash
# Called by scripts/test-install.sh with its checked, disposable bundle.
# Use a trusted earlier bundle if supplied, otherwise recreate the prior layout.
set -euo pipefail
umask 077
installed=$(realpath "${1:?Run bash scripts/test-install.sh from the checkout}")
prior=${2:-}
cd "$(dirname "$0")/../.."
checkout=$PWD
source scripts/compiler-pins
sha256sum --check --strict --quiet "$installed/SOURCE.sha256"
(cd "$installed" && sha256sum --check --strict --quiet INSTALL.sha256)
tmp=$(realpath "$(mktemp -d)")
trap 'rm -rf -- "$tmp"' EXIT
cache_home=$(realpath "${CARGO_HOME:-$HOME/.cargo}")
prefix="$tmp/cargo home"
store="$prefix/libexec/provably"
mkdir -p "$store/versions" "$prefix/bin" "$tmp/shims"
printf '%s\n' provably-checkout-install-v1 > "$store/INSTALLER"

# Never edit a hard-linked file. Only the private prefix and its activation
# links change during the upgrade, including when testing two real builds.
if [[ -n $prior ]]; then
    digest=$(sha256sum < "$prior/INSTALL.sha256")
    if [[ ${prior##*/} != "${digest%% *}" || ${prior##*/} == "${installed##*/}" ]]; then
        echo 'Expected a distinct, intact previous bundle under versions/' >&2
        exit 1
    fi
    (cd "$prior" && sha256sum --check --strict --quiet INSTALL.sha256)
    if [[ $(stat -c %d "$prior") == "$(stat -c %d "$tmp")" ]]; then
        cp -al -- "$prior" "$tmp/earlier"
    else
        cp -a --reflink=auto -- "$prior" "$tmp/earlier"
    fi
    echo "Testing previous bundle ${prior##*/}"
else
    cp -al -- "$installed" "$tmp/earlier"
    unlink "$tmp/earlier/SOURCE.sha256"
    grep -Fv '  ./SOURCE.sha256' "$installed/INSTALL.sha256" > "$tmp/manifest"
    mv -T "$tmp/manifest" "$tmp/earlier/INSTALL.sha256"
    echo 'Testing a simulated earlier layout with the current executables'
fi
digest=$(sha256sum < "$tmp/earlier/INSTALL.sha256")
previous="$store/versions/${digest%% *}"
mv -T "$tmp/earlier" "$previous"
ln -s "versions/${digest%% *}" "$store/current"
for tool in cargo-provably provably-driver; do
    ln -s "../libexec/provably/current/bin/$tool" "$prefix/bin/$tool"
done

# Cargo may have an existing subcommand in the user's Cargo home. Give the
# application a private home and reuse only the already populated registry.
ln -s "$cache_home/registry" "$prefix/registry"
export CARGO_HOME="$prefix" CARGO_NET_OFFLINE=true RUSTUP_TOOLCHAIN="$toolchain"
export CARGO_TARGET_DIR="$tmp/target" XDG_CACHE_HOME="$tmp/cache" PATH="$prefix/bin:$PATH"
export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
unset PROVABLY_DRIVER Z3 ANTT
cd "$tmp"
cargo provably doctor > "$tmp/earlier.log"
grep -Fq "$previous/bin/provably-driver" "$tmp/earlier.log"
cargo new --lib --vcs none account
cd account
cargo add provably --path "$previous/provably"
# Execute the documented example itself. The report checks below pin its
# function, coverage and behavior before and after the mutation.
awk '/^```rust$/ { copy=1; next } copy && /^```$/ { exit } copy' "$checkout/QUICKSTART.md" > src/lib.rs
cargo check --locked
cargo provably
cp Cargo.toml "$tmp/before.toml"
cp Cargo.lock "$tmp/before.lock"
active=$previous

reject() {
    local status=$1 expected=$2 code=0
    shift 2
    "$@" > "$tmp/refusal.log" 2>&1 || code=$?
    if [[ $code != "$status" ]] || ! grep -Fiq -- "$expected" "$tmp/refusal.log"; then
        echo "Expected exit $status with '$expected', got $code" >&2
        cat "$tmp/refusal.log" >&2
        exit 1
    fi
    [[ $(realpath "$store/current") == "$active" ]]
}

# Wrong commits must be caught even when the toolchain name and components
# are correct. Delegate every other command to the real Rustup installation.
export REAL_RUSTUP
REAL_RUSTUP=$(command -v rustup)
cat > "$tmp/shims/rustup" <<'SH'
#!/usr/bin/env bash
if [[ $1 == run && $3 == "$WRONG_TOOL" && $4 == -vV ]]; then
    echo 'commit-hash: 0000000000000000000000000000000000000000'
else
    exec "$REAL_RUSTUP" "$@"
fi
SH
chmod +x "$tmp/shims/rustup"
for tool in rustc cargo; do
    reject 1 "Unexpected $tool version" env PATH="$tmp/shims:$PATH" WRONG_TOOL="$tool" \
        bash "$checkout/scripts/install.sh" --offline
done
printf '[profile.release.package.antt-core]\noverflow-checks=false\n' > "$prefix/config.toml"
reject 1 'Unsafe AnTT build profile' bash "$checkout/scripts/install.sh" --offline
unlink "$prefix/config.toml"
reject 2 'Z3' env Z3=/bin/false cargo provably doctor
reject 2 'PROVABLY_DRIVER' env PROVABLY_DRIVER=/bin/false cargo provably doctor
reject 2 'AnTT' env ANTT="$tmp" cargo provably doctor

mv -T "$previous/INSTALL.sha256" "$tmp/intact-manifest"
ln -s "$tmp/intact-manifest" "$previous/INSTALL.sha256"
reject 1 'current does not point to an installed bundle' bash "$checkout/scripts/install.sh" --offline
mv -T "$tmp/intact-manifest" "$previous/INSTALL.sha256"

# A working override must not hide a substituted executable in the bundle.
solver="$previous/tools/z3/bin/z3"
mv -T "$solver" "$tmp/original-z3"
install -m 700 /bin/true "$solver"
reject 2 'installed file changed' env Z3="$installed/tools/z3/bin/z3" cargo provably doctor
mv -T "$tmp/original-z3" "$solver"

# A matching manifest alone cannot establish that the existing tools can
# run. Replace just the test copy of the adapter with a non-executable file.
candidate="$store/versions/$(basename "$installed")"
cp -al -- "$installed" "$candidate"
install -m 600 "$installed/bin/provably-driver" "$tmp/no-exec"
mv -T "$tmp/no-exec" "$candidate/bin/provably-driver"
reject 1 'non-executable installed tool' env CARGO_HOME="$cache_home" \
    bash "$checkout/scripts/install.sh" --offline --prefix "$prefix"
mv -T "$candidate" "$tmp/refused"
cargo provably check --locked --backend z3 --no-cache

# Restore the checkout's Cargo cache location for the actual build. The
# prefix remains disposable. Conflicting host settings must not leak in.
CARGO_HOME="$cache_home" RUSTC=/bin/false CARGO_BUILD_TARGET=wasm32-unknown-unknown \
    RUSTFLAGS='-Coverflow-checks=no' CARGO_ENCODED_RUSTFLAGS='-Coverflow-checks=no' \
    CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=false \
    bash "$checkout/scripts/install.sh" --prefix "$prefix" --offline
next=$(realpath "$store/current")
[[ $previous != "$next" ]]
active=$next
for version in "$previous" "$next"; do
    (cd "$version" && sha256sum --check --strict --quiet INSTALL.sha256)
done
(cd "$checkout" && sha256sum --check --strict --quiet "$next/SOURCE.sha256")
cargo provably doctor | tee "$tmp/next.log"
grep -Fq "$next/bin/provably-driver" "$tmp/next.log"
grep -Fq 'core recheck passed' "$tmp/next.log"
grep -Fq 'Z3 screening and compiled replay passed' "$tmp/next.log"

# A solver can report the right version and still be unusable. This fixture
# claims every entry is feasible and every negated goal unsatisfiable, so it
# cannot reproduce doctor's intentionally broken boundary case.
cat > "$tmp/foreign-z3" <<'SH'
#!/usr/bin/env bash
if [[ $1 == --version ]]; then
    echo "${TEST_BANNER:-Z3 version 4.15.4 - 64 bit}"
else
    awk '$0 == "(check-sat)" { print (++n == 1 ? "sat" : "unsat") }'
fi
SH
reject 2 'non-executable Z3' env Z3="$tmp/foreign-z3" cargo provably doctor
chmod 700 "$tmp/foreign-z3"
reject 2 'expected Z3 version 4.15.4 - 64 bit' env Z3="$tmp/foreign-z3" TEST_BANNER='Z3 version 1.2.3 - 64 bit' cargo provably doctor
reject 2 'smoke test failed' env -u TEST_BANNER Z3="$tmp/foreign-z3" cargo provably doctor

cmp "$tmp/before.toml" Cargo.toml
cmp "$tmp/before.lock" Cargo.lock
cargo provably check --locked
cargo add provably --path "$next/provably"
grep -Fq "$(basename "$next")" Cargo.toml
cargo check --locked
cargo provably check --locked --coverage --format json > "$tmp/strict-proof.json"
for mode in fast hybrid; do
    cargo provably check --locked --coverage --no-cache --mode "$mode" --format json > "$tmp/$mode-proof.json"
done
sed -i 's/balance - amount/0/' src/lib.rs
for mode in strict fast hybrid; do
    code=0
    cargo provably check --locked --mode "$mode" --replay --format json > "$tmp/$mode-failure.json" || code=$?
    [[ $code == 1 ]] || { echo "Expected a counterexample in $mode mode, got exit $code" >&2; exit 1; }
done
python3 -I "$checkout/validation/install/check_reports.py" "$tmp"
sed -i 's/^    0$/    balance - amount/' src/lib.rs
cargo provably check --locked --coverage
echo 'Upgrade, retained marker, tool refusals, confirmed disproofs in all three modes and repair passed.'
