# Install from a checkout

Provably is experimental. Its crates are unpublished. A single script builds and checks a versioned local bundle containing the Cargo command, compiler adapter, verification tools and a copy of the Rust marker crate. The [quickstart](../QUICKSTART.md) walks through a proof, a confirmed failure and a repair in a new library.

## Prerequisites

Use x86-64 Linux with Rustup and the Cargo proxy on `PATH`, a C toolchain, Bash, GNU coreutils, findutils, diffutils, util-linux (`flock`), grep, awk, sed, curl, tar and Python 3 with pip. Git is needed for the clone below. Run as an ordinary user with a trusted checkout and a private, user-owned prefix on a filesystem that permits executing binaries.

The first installation needs access to the Rust distribution server, crates.io, PyPI and GitHub's codeload host. No Cargo registry credentials or custom Cargo configuration are required. Building AnTT can take several minutes and roughly 9 GiB of memory. Keep the checkout stable until the installer finishes.

```bash
git clone --branch feat/antt-verifier https://github.com/hikionori/provably.git
cd provably
git rev-parse HEAD
bash scripts/install.sh
```

Record the displayed commit. If you already have an authorized checkout, run the last two commands from its root. For reproducibility use a clean checkout of the reviewed revision. The default prefix is `$CARGO_HOME` or `$HOME/.cargo`. For an isolated installation, use `bash scripts/install.sh --prefix "$HOME/.local/provably"`. The script prints the exact commands for that prefix and leaves shell configuration unchanged.

For planning, a [timed offline install](BENCHMARKS.md#installation-and-first-use)
with the Rust toolchain and source dependencies already available took
10 minutes 39 seconds on a four-CPU Linux host. The first consumer proof
took another 6.66 seconds. Allow additional time and disk space for a
new Rust toolchain and downloads. The registry commands are unavailable
until the crates are published.

## Use it in a project

In a fresh Bash session, set `prefix` to the installation directory you chose. The example uses the default. If your shell has no default Rust toolchain, use `export RUSTUP_TOOLCHAIN=nightly-2026-08-15` for this session.

**Existing Cargo command.** The pinned Cargo looks in its own `bin/` before searching `PATH`. If a previous installation in Cargo home would take precedence, the installer prints direct commands. Use `"$prefix/bin/cargo-provably" doctor` and `"$prefix/bin/cargo-provably" check --locked` in place of the corresponding `cargo provably` commands below.

```bash
prefix="${CARGO_HOME:-$HOME/.cargo}"
export PATH="$prefix/bin:$PATH"
unset PROVABLY_DRIVER Z3 ANTT
bundle=$(realpath "$prefix/libexec/provably/current")
cargo provably doctor
```

Doctor should print the pinned commits and confirm that proof generation, rechecking and compiled replay passed. Check that its adapter and tool paths resolve under `$bundle`.

In **your application's directory**, outside the Provably checkout, add the local dependency. Resolving `current` first pins this project to a specific copy of the markers.

```bash
cargo add provably --path "$bundle/provably"
```

Add the [example contract](../QUICKSTART.md#prove-a-withdrawal) or annotate one of your own functions. Ordinary builds erase the static checks. Cargo verification requires an annotated function in each selected target.

```bash
cargo check --locked
cargo provably
cargo provably check --locked --coverage
```

Choose one policy for the selected functions and their dependencies. Z3 supplies feasibility checks and candidate inputs in every mode. Use either the `--mode` option or a compatible `--backend` spelling in a command.

| Check | Evidence for a successful result |
| --- | --- |
| `cargo provably` or `--mode strict` | `KernelChecked` after AnTT proof generation and independent rechecking by `antt-core`. The alias is `--backend antt`. |
| `--mode fast` | `SolverVerified` using Z3 alone. The alias is `--backend z3`. |
| `--mode hybrid` | `KernelChecked` after screening with Z3, proving with AnTT and rechecking with `antt-core`. |

See the [verification model](VERIFICATION_MODEL.md), [trust model](TRUST_MODEL.md) and [Cargo guide](CARGO.md) for supported targets, assurance levels and caching.

The local dependency points at a directory on this computer. For a shared project, agree on a fixed checkout revision and a common relative path to the marker crate, or use a reviewed Git dependency pinned to that revision. Keep the consumer lockfile under version control.

## Pins and layout

Per-profile Rust flags are disabled for host tool builds. Remove any
`profile.*.rustflags` settings from inherited Cargo configuration if
bootstrap rejects them. They can turn off compiler overflow checks even
when the Cargo unit graph reports that its profile enables them. The
[installation tests](../validation/install/compiler.sh) also exercise the
effective compiler configuration with a disposable probe.

* [Compiler pins](../scripts/compiler-pins) specify full Rust and Cargo commit hashes. Bootstrap reuses or provisions `nightly-2026-08-15` with `rustc-dev` and `llvm-tools-preview`, checks both commits and builds through Rustup with the selected compiler. Keep that toolchain installed. The adapter loads compiler libraries from Rustup. Ordinary application builds can use their own compatible toolchain.
* [Bootstrap](../scripts/bootstrap.sh) checks the Rattle archive at `3237c1496bb7566637d2bacf51c67d8c984d4e56`, compares extracted sources with any cached tree and verifies the Z3 4.15.4.0 executable. New wheel downloads require the pinned wheel digest. The CLI, adapter and AnTT builds use lockfiles.
* The build scripts clear inherited compiler wrappers, cross-target environment settings and Rust flags. Bootstrap inspects Cargo's resolved build plan before compiling AnTT. Every compiled unit must have overflow checks enabled and `antt-appendvec` must retain debug assertions. A conflicting package-specific profile stops the build. The build environment and local caches must still be trusted.
* Executable links in `$prefix/bin` resolve through `$prefix/libexec/provably/current`. Each directory under `versions/` is named by the SHA-256 digest of its installed file manifest. The bundle contains `bin/` for both Rust executables, `tools/` for the verification tools and libraries, and `provably/` for the marker crate. It includes AnTT's notices, third-party license texts and the [Z3 notice](../scripts/Z3-LICENSE.txt) from the [upstream release license](https://github.com/Z3Prover/z3/blob/z3-4.15.4/LICENSE.txt).

## Check an installation

`cargo provably doctor` checks all installed files, executable paths, compiler pins and the Z3 version. It runs two built-in examples in hybrid mode. One must pass AnTT and the independent recheck. The other must reproduce a wrong result in compiled Rust at the upper bound of `u8`. The installer runs these checks before activation. This tests the tools independently of your application.

Missing files, changed bytes, links, unlisted files, mixed compiler pins and malformed manifests trigger errors. Keep each bundle immutable. Use a new prefix to recover without overwriting damaged files.

The installer records checkout inputs in `SOURCE.sha256`, verification tool provenance in `BOOTSTRAP.sha256` and installed bytes in `INSTALL.sha256`. The installer and CLI check the installed manifest against its directory name. To compare the bundle with a matching, bootstrapped checkout, run the following from that checkout with `bundle` set as above.

```bash
(cd "$bundle" && sha256sum --check --strict --quiet INSTALL.sha256)
sha256sum --check --strict --quiet "$bundle/SOURCE.sha256"
(cd target/tools && sha256sum --check --strict --quiet "$bundle/BOOTSTRAP.sha256")
```

The last check includes the cached archive and the locally built AnTT binaries. Different build paths, compiler configurations and host libraries can yield different binaries. These unsigned manifests detect accidental changes. They assume trusted tools, dynamic libraries, environment, account and file ownership.

Each installed verification checks the manifest, compiler pins, CLI, adapter and Z3. AnTT runs also check the proof tools and their libraries. Standalone `recheck` checks the CLI, pins and AnTT files. Checks read the relevant files on each invocation. The Z3 cache reuses the calculated digests of the same executables during that invocation only.

Explicit `PROVABLY_DRIVER`, `Z3` and `ANTT` overrides take priority over bundled paths. Doctor names the overrides. Integrity checks still cover the relevant bundled files. An override outside the bundle is separately trusted, including its executable, libraries, build options and kernel compatibility. Use trusted absolute paths and keep AnTT overflow checks enabled. Developer binaries run from the checkout have no installation manifest.

## Offline use and migration

After a successful build, use `bash scripts/install.sh --offline` with the same prefix to reinstall from the local Rustup toolchain, Cargo registry cache, Z3 executable and Rattle archive. The bootstrap scripts also accept `PROVABLY_OFFLINE=1`. Missing dependencies cause an error. For offline checks in a consumer, ensure the project's dependencies and lockfile are available and set `CARGO_NET_OFFLINE=true`.

The installer uses Cargo's checksum freshness mode for the compiler adapter and verifier. A source archive can preserve timestamps older than the last build. The first upgrade from a timestamp-based build can trigger a full rebuild. A changed checkout input, failed build or failed staged proof stops activation of the new bundle.

The host-tool bootstrap clears `CARGO_TARGET_DIR` and
`CARGO_BUILD_BUILD_DIR` in the installer subprocess. Cargo can move
intermediate files independently of `--target-dir`. Inheriting the
application's intermediate tree can force a different build and bundle
identity during an upgrade. Consumer builds retain their own environment.

### Upgrade a checkout installation

1. Record the current bundle, then run the installer from the new reviewed checkout. Repeating the install validates a matching bundle. A changed bundle is activated with a single symlink switch.

   ```bash
   previous=$(realpath "$prefix/libexec/provably/current")
   bash scripts/install.sh --prefix "$prefix"
   bundle=$(realpath "$prefix/libexec/provably/current")
   cargo provably doctor
   ```

2. Existing applications still refer to the previous marker directory. From each application's directory, update that path explicitly and check the same targets and features you used before.

   ```bash
   cargo add provably --path "$bundle/provably"
   cargo check --locked
   cargo provably check --locked --coverage
   ```

3. To compare with the previous version, use its matching marker dependency and invoke `"$previous/bin/cargo-provably" doctor` and `"$previous/bin/cargo-provably" check --locked` directly. This leaves the active command unchanged. For a permanent return to an earlier version, rerun the installer from the corresponding reviewed revision and update the marker path again.

Unrelated commands and unmanaged directories stop installation. When migrating from `cargo install --path cli`, choose a new prefix and use the direct commands above until the older Cargo subcommand is retired. See [migration notes](MIGRATION.md) for findings that the old file-only checker could miss.

To stop using an isolated prefix, remove its `bin/` entry from your shell path. For a shared Cargo prefix, remove only the two installer-created symlinks after inspecting their destinations. Before deleting an old bundle, check that no active `current` link, project path dependency or saved environment override refers to it. `cargo provably clean` clears the workspace's Z3 result cache only.

## Troubleshoot setup

| Symptom | Next check |
| --- | --- |
| Cargo cannot find `provably` | Check `command -v cargo-provably`, the printed `PATH` command and which Cargo home the shell uses. |
| An unexpected compiler commit or missing components | Run `bash scripts/bootstrap-driver.sh` online. If a commit differs, inspect the named toolchain in Rustup and reinstall the pinned version. |
| Unsafe AnTT build profile | Check Cargo configuration in ancestor directories and `$CARGO_HOME` for package-specific overrides. Remove any that disable required arithmetic or assertion checks. |
| Archive, solver or source mismatch | Keep the suspect files for inspection. Move the affected cached component aside, then bootstrap online from a trusted checkout. |
| No annotated function or an unexpected target | Check the working directory and `--coverage`. Narrow the request with `--lib`, `--bin NAME` or `--package NAME`. |
| A different Z3 version, stale tool paths or a damaged installation | Clear explicit overrides and run doctor. Expect Z3 4.15.4, 64 bit. If the bundle fails inspection, install into a fresh prefix and repoint the marker dependency. |

## Validate the installer

From a clean reviewed checkout on a connected host, prepare the pinned tools and Cargo cache. The installer tests themselves run offline in temporary prefixes.

```bash
bash scripts/bootstrap.sh
rustup run nightly-2026-08-15 cargo fetch --locked
bash scripts/test-install.sh
```

The [installer suite](../scripts/test-install.sh) covers collision refusal, repeated installation, manifest integrity, an external Cargo consumer, both backends, cache reuse and an [uncached benchmark](CARGO.md#benchmark-an-installed-verifier). It rejects an unavailable offline toolchain, a changed AnTT module, a missing manifest and a missing bundled solver. A [compiler probe](../validation/install/compiler.sh) checks that rustc reports overflow checking even with conflicting environment and target flags.

The [upgrade test](../validation/install/upgrade.sh) uses a temporary Cargo home and the Rust example from the quickstart. By default it recreates the previous bundle layout by omitting `SOURCE.sha256` and regenerating the installed manifest, reusing the same compiler and verifier executables. It rejects wrong Rust or Cargo commits, an unsafe Cargo profile, a non-executable installed adapter, a substituted solver and unusable explicit tools. A solver with the correct version string that always accepts the goals must also fail doctor. The suite checks activation of a new bundle, preservation of an existing project's dependency, explicit marker migration, evidence and confirmed compiled disproofs in all three modes, and a successful repair.

To exercise two different builds, leave the earlier compatible bundle active in `$prefix` and run these commands from the new checkout before installing the new version there. Use a trusted previous bundle only. The test executes its programs in a temporary prefix. It leaves the original activation links untouched.

```bash
previous=$(realpath "$prefix/libexec/provably/current")
bash scripts/test-install.sh --previous-bundle "$previous"
```

The default simulation covers layout migration and local activation. The optional test covers only the selected pair of local builds. Neither exercises a machine without Rustup or downloads with empty caches. For wider compiler and workspace tests, see [Cargo tests](CARGO.md#reproduce-the-cargo-integration-tests).
