# shellcheck shell=bash
# Sourced by the checkout build scripts after changing to the repository root.
source scripts/compiler-pins

command -v rustup >/dev/null || {
    echo 'Provably needs Rustup on PATH. Install it from https://rustup.rs/ and reopen the shell.' >&2
    exit 1
}
if [[ ${PROVABLY_OFFLINE:-0} == 1 ]]; then
    export CARGO_NET_OFFLINE=true
fi

# Do not inherit a consumer's cross target, alternate compiler or flags that
# could change arithmetic in the host tools. Use the same Rustup installation
# for all builds as for the full commit checks in bootstrap-driver.sh.
unset RUSTC CARGO_BUILD_RUSTC CARGO_BUILD_TARGET CARGO_ENCODED_RUSTFLAGS
# Cargo can redirect intermediate files independently of --target-dir.
# A consumer's build directory must not relocate the checkout's tool builds
# or change the identity of the bundle selected for an upgrade.
unset CARGO_BUILD_BUILD_DIR CARGO_TARGET_DIR
export RUSTFLAGS='' RUSTC_WRAPPER='' RUSTC_WORKSPACE_WRAPPER=''
export CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true
# An unstable per-package profile can append -Coverflow-checks=no
# independently of both RUSTFLAGS and Cargo's profile booleans.
export CARGO_UNSTABLE_PROFILE_RUSTFLAGS=false

pinned_cargo() {
    local compiler
    compiler=$(rustup which --toolchain "$toolchain" rustc) || return 1
    RUSTC="$compiler" rustup run "$toolchain" cargo "$@"
}
