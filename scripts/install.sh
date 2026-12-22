#!/usr/bin/env bash
# Install a checked, versioned bundle from this checkout. No sudo or publication.
set -euo pipefail
umask 077

fail_install() {
    printf 'provably install: %s\n' "$*" >&2
    exit 1
}

cargo_home=${CARGO_HOME:-"${HOME:-}/.cargo"}
prefix=$cargo_home
while (($#)); do
    case "$1" in
        --prefix)
            [[ $# -ge 2 && -n $2 && $2 != --* ]] || fail_install '--prefix needs a directory'
            prefix=$2
            shift 2
            ;;
        --offline)
            export PROVABLY_OFFLINE=1 CARGO_NET_OFFLINE=true
            shift
            ;;
        --help|-h)
            echo 'Usage: bash scripts/install.sh [--prefix DIRECTORY] [--offline]'
            echo 'Default prefix is CARGO_HOME or ~/.cargo. Offline mode requires a previously bootstrapped checkout.'
            exit 0
            ;;
        *) fail_install "unknown option $1" ;;
    esac
done

[[ $prefix != *$'\n'* ]] || fail_install 'choose a prefix without newlines'
prefix=$(realpath -m -- "$prefix")
cargo_home=$(realpath -m -- "$cargo_home")
[[ $prefix != / && $prefix != /.cargo && $prefix != *:* && $prefix != *$'\n'* ]] ||
    fail_install 'choose a non-root prefix without colons or newlines'
cd "$(dirname "$0")/.."
store="$prefix/libexec/provably"
marker=provably-checkout-install-v1
source scripts/bootstrap-env.sh
command -v flock >/dev/null || fail_install 'install util-linux for the flock command'

# A user-owned prefix is required. Never follow a link inside the prefix
# when creating a directory, and never replace unrelated executable names.
install_directory() {
    if [[ ! -e $1 && ! -L $1 ]]; then
        mkdir -- "$1"
    fi
    [[ -d $1 && ! -L $1 && -O $1 ]] || fail_install "unsafe directory $1"
    local mode
    mode=$(stat -c '%a' -- "$1")
    (( (8#$mode & 022) == 0 )) || fail_install "group or world writable directory $1"
}

mkdir -p -- "$prefix"
install_directory "$prefix"
install_directory "$prefix/bin"
install_directory "$prefix/libexec"
exec 9<"$prefix/libexec"
flock -n 9 || fail_install "another installation is active under $prefix"

for name in cargo-provably provably-driver; do
    link="$prefix/bin/$name"
    if [[ -e $link || -L $link ]]; then
        [[ -L $link && $(readlink -- "$link") == "../libexec/provably/current/bin/$name" ]] ||
            fail_install "refusing to overwrite $link. Choose --prefix or move the existing command"
    fi
done
if [[ ! -e $store && ! -L $store ]]; then
    mkdir -- "$store"
    printf '%s\n' "$marker" > "$store/INSTALLER"
fi
install_directory "$store"
[[ -f $store/INSTALLER && ! -L $store/INSTALLER && $(<"$store/INSTALLER") == "$marker" ]] ||
    fail_install "unmanaged directory $store"
install_directory "$store/versions"
if [[ -e $store/current || -L $store/current ]]; then
    [[ -L $store/current ]] || fail_install "refusing to replace $store/current"
    old=$(readlink -- "$store/current")
    [[ $old =~ ^versions/[0-9a-f]{64}$ && ! -L $store/$old && -f $store/$old/INSTALL.sha256 && ! -L $store/$old/INSTALL.sha256 ]] ||
        fail_install 'current does not point to an installed bundle'
    old_hash=$(sha256sum < "$store/$old/INSTALL.sha256")
    [[ ${old_hash%% *} == "${old#versions/}" ]] || fail_install 'installed manifest was modified'
fi

work=$(mktemp -d "$store/.install-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
bundle="$work/bundle"
mkdir -p "$bundle/bin" "$bundle/tools/antt/target/release" "$bundle/tools/z3/bin"
# Record the checkout inputs, including embedded AnTT sources. A Git commit
# alone would not identify a local patch or a build from a source archive.
source_manifest() {
    {
        printf '%s\0' Cargo.toml Cargo.lock LICENSE rust-toolchain.toml cli/Cargo.toml macros/Cargo.toml \
            driver/Cargo.toml driver/Cargo.lock scripts/{compiler-pins,Z3-LICENSE.txt,bootstrap-env.sh,bootstrap-driver.sh,bootstrap.sh,install.sh}
        find src macros/src cli/src driver/src -type f -print0
    } | LC_ALL=C sort -z | xargs -0 sha256sum
}
source_manifest > "$bundle/SOURCE.sha256"

printf 'Preparing %s, Z3 and AnTT for %s\n' "$toolchain" "$prefix"
bash scripts/bootstrap.sh
# Archive extraction can preserve source timestamps older than existing
# build products. The driver and verifier must both track content changes.
pinned_cargo build -Zchecksum-freshness --release --locked \
    -p cargo-provably -p provably --target-dir target
install -m 700 target/release/cargo-provably driver/target/release/provably-driver "$bundle/bin/"
install -m 700 target/tools/antt/target/release/{antt,antt-core} "$bundle/tools/antt/target/release/"
install -m 700 target/tools/z3/bin/z3 "$bundle/tools/z3/bin/"
cp scripts/Z3-LICENSE.txt "$bundle/tools/z3/LICENSE.txt"
cp scripts/compiler-pins "$bundle/compiler-pins"
cp target/tools/provably-tools.sha256 "$bundle/BOOTSTRAP.sha256"
cp target/tools/antt/{Cargo.lock,LICENSE,NOTICE.md} "$bundle/tools/antt/"
# The standard library contains relative links into third_party. Preserve
# their contents and upstream notices without depending on the checkout.
cp -RL target/tools/antt/lib "$bundle/tools/antt/"
(
    cd target/tools/antt
    find -L third_party -type f \( -name 'LICENSE*' -o -name 'LICENCE*' -o -name 'NOTICE*' -o -name 'COPYRIGHT*' \) \
        -exec cp --parents -t "$bundle/tools/antt" -- {} +
)

# The marker crate and its macros remain path dependencies until publication.
# Give them a separate workspace, without the checkout's CLI or profiles.
mkdir -p "$bundle/provably/macros"
cp -R src LICENSE Cargo.lock "$bundle/provably/"
cp -R macros/{Cargo.toml,src} "$bundle/provably/macros/"
{
    printf '[workspace]\nmembers = ["macros"]\nresolver = "3"\n\n'
    awk '/^\[package\]/{pkg=1} /^\[profile\./{exit} pkg' Cargo.toml
} > "$bundle/provably/Cargo.toml"
pinned_cargo metadata --offline --format-version 1 --manifest-path "$bundle/provably/Cargo.toml" >/dev/null
pinned_cargo check --offline --locked --manifest-path "$bundle/provably/Cargo.toml" --target-dir "$work/check"
source_manifest | cmp -s "$bundle/SOURCE.sha256" - ||
    fail_install 'checkout inputs changed while building. Retry from a stable checkout'
(
    cd "$bundle"
    find . -type f ! -name INSTALL.sha256 -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > INSTALL.sha256
)
digest=$(sha256sum < "$bundle/INSTALL.sha256")
digest=${digest%% *}
mv -T -- "$bundle" "$work/$digest"
bundle="$work/$digest"
printf 'Checking the staged compiler, proof and independent recheck\n'
if ! result=$(env -u PROVABLY_DRIVER -u Z3 -u ANTT "$bundle/bin/cargo-provably" doctor 2>&1); then
    fail_install "staged bundle failed its proof smoke test: $result"
fi
(cd "$bundle" && sha256sum --check --strict --quiet INSTALL.sha256)
version="versions/$digest"
if [[ -e $store/$version || -L $store/$version ]]; then
    [[ -d $store/$version && ! -L $store/$version ]] ||
        fail_install "refusing to replace $store/$version"
    diff -qr --no-dereference "$bundle" "$store/$version" >/dev/null ||
        fail_install "existing bundle $store/$version was modified"
    # A byte-for-byte comparison does not catch lost execute permission.
    for file in bin/{cargo-provably,provably-driver} tools/z3/bin/z3 tools/antt/target/release/{antt,antt-core}; do
        [[ -x $store/$version/$file ]] || fail_install "non-executable installed tool $store/$version/$file. Use a new prefix"
    done
else
    mv -T -- "$bundle" "$store/$version"
fi

# Activate only after the staged tools have proved and rechecked a theorem.
for name in cargo-provably provably-driver; do
    if [[ ! -L $prefix/bin/$name ]]; then
        ln -sT -- "../libexec/provably/current/bin/$name" "$prefix/bin/$name"
    fi
done
ln -s -- "$version" "$work/next"
mv -T -- "$work/next" "$store/current"
printf 'Installed Provably in %s\n' "$store/$version"
printf 'export PATH=%q:"$PATH"\n' "$prefix/bin"
if [[ -v PROVABLY_DRIVER || -v Z3 || -v ANTT ]]; then
    printf '# Clear inherited overrides to use the checked bundle\nunset PROVABLY_DRIVER Z3 ANTT\n'
fi
command_name='cargo provably'
# Cargo checks its own bin directory before PATH for external subcommands.
if [[ -x $cargo_home/bin/cargo-provably && $(realpath -- "$cargo_home/bin/cargo-provably") != "$store/$version/bin/cargo-provably" ]]; then
    printf '# Cargo gives %q priority over PATH. Run this installation directly.\n' "$cargo_home/bin/cargo-provably"
    printf -v command_name '%q' "$prefix/bin/cargo-provably"
fi
printf '%s doctor\n' "$command_name"
printf '# Run these commands in your application directory, outside this checkout\n'
printf 'cargo add provably --path %q\n' "$store/$version/provably"
printf '# Add a contract to your Rust code as shown in QUICKSTART.md\n'
printf '%s\n' "$command_name"
