# Checking a Cargo project

Install the CLI and verification tools as described in the [README](../README.md). The compiler adapter requires the pinned nightly and its compiler development libraries. From the Provably checkout, build it with `bash scripts/bootstrap-driver.sh` and set `PROVABLY_DRIVER` to the absolute path of `driver/target/release/provably-driver`. Installing that executable next to the CLI also works.

Run these commands from a project that uses the matching Provably markers. Substitute the names of the actual package, binary, function and features.

```sh
cargo provably
cargo provably check --workspace --locked
cargo provably check --package ledger --lib --function withdraw
cargo provably check --bin debit --features validation
cargo provably check --manifest-path crates/ledger/Cargo.toml --no-default-features
cargo provably check --all-features --target x86_64-unknown-linux-gnu
```

## Which code is checked

* Cargo resolves the workspace and selects the active library and binary targets in its development check profile. Running at a virtual workspace root uses Cargo's default members. Running inside a member selects that member. `--workspace` selects all members. `--package NAME` selects one exact workspace package.
* `--lib` and `--bin NAME` restrict the selected targets. An implicit check follows Cargo's `required-features` rules. Naming a disabled binary directly fails. Missing packages, targets and empty selections are errors.
* Cargo unifies dependency features across the whole selection. For example, `--features ledger/validation` selects a particular package's feature. A workspace check can activate more features than a single-member check. Separate configurations require separate runs. The requested Rust target must already be installed.
* Normal module resolution applies, including external modules, nested modules, conditional compilation and generated Rust. Test harnesses, examples, benchmarks, build scripts and dependency crates outside the selection are outside this verification scope. Rust checks dependencies needed for compilation.
* A compiler capture describes a target. A verifier verdict concerns only the selected functions and the explicitly supported operations in those functions. Compiling a dependency, a macro or an ordinary helper does not establish any contract.

## Resource settings

In a workspace manifest, use the following settings as a starting point.

```toml
[workspace.metadata.provably]
jobs = 2
timeout-ms = 10000
max-steps = 512
```

All values must be positive integers. Unknown settings are rejected. Settings in `[package.metadata.provably]` override individual workspace defaults when exactly one package is selected. Multi-package runs share the workspace settings. CLI overrides take priority. The solver timeout is separate from Cargo's limit of 15 minutes per process.

## Why a fresh compiler capture matters

The CLI obtains package identities and metadata via `cargo metadata --no-deps` and active target roots via the pinned nightly's `cargo check -Zunstable-options --unit-graph`. One Cargo check then compiles the selection with a workspace compiler wrapper. Each selected package gets a fresh MIR dump directory argument to force compilation without toggling a user-visible `cfg`. Arithmetic checks are enabled, MIR optimization is minimized and the driver checks the effective compiler settings. Cargo retains dependency build products and uses checksum freshness.

Every root must have matching compilation evidence including package, manifest, name, kind, source and active features. The wrapper writes fresh, versioned MIR in a private temporary directory. The CLI validates the crate name and canonical source path. Stale artifacts, absent captures and ambiguous matches cannot establish success. Project verification never falls back to independently compiling an extracted function.

Use trusted workspaces and tools. Cargo can execute build scripts and procedural macros with the invoking user's privileges. Keep sources, tools and build configuration fixed during a run. The compiler adapter and Cargo unit graph are tied to the pinned nightly. An incompatible compiler, package profile override or unsupported target can produce an explicit tool error. The verified profile can differ from a release build, especially for `cfg(debug_assertions)`, `cfg(overflow_checks)`, target options or feature selection.
