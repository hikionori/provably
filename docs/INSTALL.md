# Install from a checkout

Provably is experimental and unpublished. The installer builds the CLI, compiler adapter, proof checker, rechecker and SMT solver setup from the checkout and its pinned dependencies. It also installs a local copy of the Rust marker crate. No registry account or system-wide installation is needed.

## Prerequisites

Use x86-64 Linux with Rustup and its Cargo proxy on `PATH`, a C toolchain, Bash, GNU coreutils, findutils, diffutils, util-linux (`flock`), grep, awk, curl, tar and Python 3 with pip. Installer tests also use sed. The first build needs access to the Rust distribution server, crates.io, PyPI and GitHub's codeload host. No Cargo registry credentials or custom Cargo configuration are required. The initial build downloads a Rust nightly with compiler libraries and builds AnTT. Allow several minutes and roughly 9 GiB of memory for that step. Use a trusted checkout and a user-owned, non-shared prefix. Run as your ordinary account.

```sh
git clone --branch feat/antt-verifier https://github.com/hikionori/provably.git
cd provably
git rev-parse HEAD
bash scripts/install.sh
```

Record the displayed commit for reproducibility. To reproduce the same sources in another checkout, check out that commit before invoking the script. The default prefix is `$CARGO_HOME` or `$HOME/.cargo`. Use `bash scripts/install.sh --prefix "$HOME/.local/provably"` for an isolated install. Follow the printed `PATH` and `cargo add` commands for the prefix used. The installer leaves shell configuration alone.

## Use it in a project

In a new shell with the default install, these commands exercise a real Cargo project.

```sh
prefix="${CARGO_HOME:-$HOME/.cargo}"
export PATH="$prefix/bin:$PATH"
bundle=$(realpath "$prefix/libexec/provably/current")
cargo provably doctor
cargo new --lib account
cd account
cargo add provably --path "$bundle/provably"
```

Add the following function to `src/lib.rs`.

```rust
use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
#[ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}
```

```sh
cargo check
cargo provably
cargo provably check --function withdraw --backend z3 --format json
```

The default backend checks the arithmetic obligations with AnTT and rechecks accepted proofs with antt-core. Z3 also supplies feasibility checks. Explicit `--backend z3` selects solver-only verification. These markers add no executable checks to ordinary builds. Consult the [verification model](VERIFICATION_MODEL.md), [trust model](TRUST_MODEL.md) and [Cargo guide](CARGO.md) for scope, supported targets, confidence levels and caching.

The path dependency above points at one installation on one computer. For a shared project, agree on a fixed checkout revision and a common relative path to the marker crate, or use a reviewed Git dependency pinned to that revision. Keep the consumer lockfile under version control.

## Pins and layout

* The required toolchain is `nightly-2026-08-15` with `rustc-dev` and `llvm-tools-preview`. [Compiler pins](../scripts/compiler-pins) specify the full Rust and Cargo commit hashes. Bootstrap reuses the installed toolchain when both required components are available, installs missing components online and checks both commits. Keep that toolchain installed. The adapter loads compiler libraries from Rustup. The application's ordinary builds can use their own toolchain.
* [Bootstrap](../scripts/bootstrap.sh) verifies the pinned Rattle archive at `3237c1496bb7566637d2bacf51c67d8c984d4e56`, verifies the Z3 4.15.4.0 wheel and executable hashes, and builds only AnTT with overflow checks enabled. The CLI, adapter and AnTT builds use their lockfiles. The [Z3 notice](../scripts/Z3-LICENSE.txt) comes from the [upstream release license](https://github.com/Z3Prover/z3/blob/z3-4.15.4/LICENSE.txt). The bundle includes AnTT's upstream notices and third-party license texts.
* Executable links in `$prefix/bin` resolve through `$prefix/libexec/provably/current`. Each bundle in `versions/` is named by the digest of its installed file manifest. Its `bin/` holds both Rust executables, `tools/` holds the verification tools and standard library, and `provably/` holds the marker crate. The verifier locates its paired tools relative to the executable. Explicit `ANTT`, `Z3` and `PROVABLY_DRIVER` override discovery. Unset stale overrides before diagnosing an installation.
* Before activation, the script builds the marker crate and runs a proof and recheck with the staged tools. To check installed bytes later, run `(cd "$bundle" && sha256sum --check --strict --quiet INSTALL.sha256)`. The installer and CLI check the manifest against its directory name. The local manifest detects accidental changes. It is unsigned and assumes trusted tools, dynamic libraries, environment, account and file ownership. Locked sources do not guarantee byte-identical binaries across build paths, host libraries or compiler configurations.

## Installed tool checks

`cargo provably doctor` checks the complete installed file set, reports the Rust and Cargo commits and exercises proof generation and rechecking. Keep each installed bundle immutable. Missing files, changed bytes, links, unlisted files, mixed toolchain pins and malformed manifests require a clean install. To recover without overwriting any damaged files, use a new `--prefix` and update `PATH` and the marker dependency.

Each installed verification run checks the manifest, compiler pins, CLI, compiler adapter and Z3. AnTT runs also check the proof tools and their libraries. A standalone `recheck` checks the CLI, pins and AnTT files. These checks read the files on each invocation. The Z3 cache reuses the calculated digests of the same executables for that invocation only.

Explicit environment overrides take priority over bundled paths. Doctor identifies an override by name. The installed integrity checks still cover the relevant bundled copies. An override outside the bundle is separately trusted, including its build options, executable bytes, library contents and kernel compatibility. Use trusted absolute paths, keep AnTT overflow checks enabled and clear inherited overrides when checking a standard installation. Developer binaries run from the checkout have no installation manifest.

## Offline use and migration

After one successful build with dependencies available, run `bash scripts/install.sh --offline` to reinstall from the local Rustup toolchain, Cargo registry cache, Z3 executable and Rattle archive. The bootstrap scripts also accept `PROVABLY_OFFLINE=1`. Missing dependencies cause an error in this mode. For offline checks in a consumer, ensure the project's dependencies and lockfile are available and set `CARGO_NET_OFFLINE=true`.

The installer uses Cargo's checksum freshness mode for the compiler adapter and verifier. A source archive can preserve timestamps older than the last build, so modification times alone cannot establish that the existing executables match the checkout. The first upgrade from a timestamp-based build can trigger a full rebuild of these tools. If staged proof checking fails, the installer leaves the previous version active.

Re-running the installer validates an existing matching bundle or activates a new one via a single symlink switch. An existing unrelated command or a directory owned by another installer stops the installation. To migrate from a previous `cargo install --path cli`, choose a new prefix, put its `bin/` first in `PATH`, and run `cargo provably doctor`. Existing projects can keep qualified marker syntax such as `#[provably::ensures(...)]`. Update the path dependency to the matching installed marker crate, then run the checks again. The old file-only checker could not validate callees or inconsistent preconditions, so earlier passing contracts can now require changes. Revisit mutable state, machine bounds and entry conditions before altering any specification.

Previous versions are kept for pinned consumers. Before removing an old version, check that no active `current` link, project path dependency or saved environment override points to it. `cargo provably clean` clears the workspace's Z3 result cache only.

## Validate the installer

From a bootstrapped checkout with the locked dependencies cached, run `bash scripts/test-install.sh`. It uses temporary prefixes, checks collision refusal and repeated installation, verifies the manifest, builds an external Cargo consumer offline, exercises both backends and rejects a mutated function. It also tests an [uncached benchmark](CARGO.md#benchmark-an-installed-verifier) after warming the Z3 cache. It rejects unavailable offline toolchains, a changed AnTT module, a missing manifest and a missing bundled solver. For full compiler and workspace tests including 32-bit targets, see [Cargo tests](CARGO.md#reproduce-the-cargo-integration-tests).
