# Checking a Cargo project

Follow the [checkout installation guide](INSTALL.md) to install the CLI, Rust markers and verification tools. The compiler adapter requires the pinned nightly and its compiler development libraries. From the Provably checkout, build it with `bash scripts/bootstrap-driver.sh` and set `PROVABLY_DRIVER` to the absolute path of `driver/target/release/provably-driver`. Installing that executable next to the CLI also works.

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
* Cargo unifies dependency features across the whole selection. For example, `--features ledger/validation` selects a particular package's feature. A workspace check can activate more features than a single-member check. Separate configurations require separate runs. Use a built-in target triple of the pinned compiler with its standard library installed. The wrapper records the effective target. A mismatch with an explicit `--target` is an error. Custom target JSON files are unsupported.
* Without `--function`, every selected target must have an annotated function. Use a unique short name, a module path such as `bank::withdraw`, or a complete identifier such as `ledger::lib::ledger::bank::withdraw`. An ambiguous or missing name is an error. Dependencies of the selected function still have to verify.
* Normal module resolution applies, including external modules, nested modules, conditional compilation and generated Rust. Test harnesses, examples, benchmarks, build scripts and dependency crates outside the selection are outside this verification scope. Rust checks dependencies needed for compilation.
* A compiler capture describes a target. A verifier verdict concerns only the selected functions and the explicitly supported operations in those functions. Compiling a dependency, a macro or an ordinary helper does not establish any contract.

## Calls between selected crates

With `--function`, the verifier can compile additional targets to
resolve the selection. Coverage rows include targets contributing a
checked function or a required dependency. The omitted list belongs to
its own target. Use `--workspace --coverage` without a function filter
to inspect the entire selected workspace.

```sh
cargo provably check --workspace --function client::bin::client::charge
```

A caller can use a public free function from another selected Cargo library when the function has no generic parameters and its signature contains supported built-in types. The value types are unit, integers, booleans, tuples and fixed arrays of these values. An argument can also be a shared or mutable reference to one of these values. Select the defining library and the caller together. For example, `--workspace` makes eligible libraries available even when `--function` filters the verification roots. Checking only `--package client` still compiles the other package as a dependency, but does not authorize using its contracts.

For each direct call, rustc supplies the upstream metadata file it loaded, the strict version hash of that crate, the definition path hash and the full signature, including the mutability of reference inputs, array lengths and tuple fields. The CLI matches these against a freshly compiled selected library in the same Cargo invocation. The target and pointer width must agree. This distinguishes two dependencies with identical Rust library names, versions, exported paths and signatures, including calls through renamed imports. Matching by display name alone would allow a proof about the wrong implementation.

Binary callers work with incremental compilation disabled, including the pinned Cargo default under `CI=true`. In that mode rustc can omit the binary's own crate hash. The adapter only requests a local hash when rustc prepared the required inputs. The imported library must still provide its full identity and pass verification.

Every reachable body must verify against its own contracts and dependencies before a caller uses its summary. Failed and missing dependencies block the caller even when a previous run cached its arithmetic problem. Reports use the complete Cargo function IDs. Reference returns, nested references, named data types, generic external functions, methods, opaque dependencies and calls to libraries outside the selection remain unsupported across crate boundaries. Compiler identity checks rely on rustc, Cargo, the trusted local build and unchanged files during the run. The compiler hashes provide no authentication.

For example, this library function lets a client advance one field of a pair. The client has to show that the field is below 255 before the call. It can then use the guarantee that the field increased by one. The other field is outside the borrowed place and retains its original value.

```rust
use provably::prelude::*;

#[requires(*x < 255)]
#[ensures(*x == old(*x) + 1)]
pub fn increment(x: &mut u8) { *x += 1; }
```

The client imports the library under its Cargo dependency name `ledger`.

```rust
use provably::prelude::*;

#[requires(x < 255)]
#[ensures(result == x + 1)]
pub fn bump(x: u8) -> u8 {
    let mut pair = (x, 7u8);
    ledger::increment(&mut pair.0);
    assert!(pair.1 == 7);
    pair.0
}
```

Cargo proof bindings include the selected compiler capture, absolute source and metadata paths and upstream hashes. Run `--against` from the same checkout and build directory with matching toolchain, features and profile. A dependency edit can invalidate a caller's previously exported proof even when the public specification is unchanged. A standalone source proof carries no Cargo linkage data. Its temporary compiler paths are replaced by the original source location.

## Resource settings

In a workspace manifest, use the following settings as a starting point.

```toml
[workspace.metadata.provably]
jobs = 2
timeout-ms = 10000
max-steps = 512
```

All values must be positive integers and `jobs` must be at most 64. Unknown settings are rejected. Settings in `[package.metadata.provably]` override individual workspace defaults when exactly one package is selected. Multi-package runs share the workspace settings. CLI overrides take priority. The solver timeout is separate from Cargo's limit of 15 minutes per process.

## Why a fresh compiler capture matters

The CLI obtains package identities and metadata via `cargo metadata --no-deps` and active target roots via the pinned nightly's `cargo check -Zunstable-options --unit-graph`. One Cargo check then compiles the selection with a workspace compiler wrapper. The wrapper registers a fresh `PROVABLY_OUTPUT` directory with rustc's environment dependency tracking. This forces the next capture while keeping Cargo artifact names stable and preserving user-visible `cfg` selection. The driver reserves `PROVABLY_OUTPUT` and `PROVABLY_REPLAY_FUNCTION`. Do not read them in application code. Arithmetic checks are enabled, MIR optimization is minimized and the driver checks the effective compiler settings. Cargo retains dependency build products and uses checksum freshness.

Every root must have matching compilation evidence including package, manifest, name, kind, source and active features. The wrapper writes fresh, versioned MIR in a private temporary directory. The CLI validates the crate name and canonical source path. Stale artifacts, absent captures and ambiguous matches cannot establish success. Project verification never falls back to independently compiling an extracted function.

Use trusted workspaces and tools. Cargo can execute build scripts and procedural macros with the invoking user's privileges. Keep sources, tools and build configuration fixed during a run. The compiler adapter and Cargo unit graph are tied to the pinned nightly. An incompatible compiler, package profile override or unsupported target can produce an explicit tool error. The verified profile can differ from a release build, especially for `cfg(debug_assertions)`, `cfg(overflow_checks)`, target options or feature selection.

## Confirming a counterexample

A model for a failed obligation can be a spurious counterexample, especially when the obligation uses a callee summary. The default Cargo command leaves these candidates `Unknown`. In a trusted project, opt in to compiling and **executing user code** with these arguments.

```sh
cargo provably check --workspace --function bank::withdraw --backend z3 --replay
```

The CLI supports direct calls to public free functions in public modules of a Rust library (`lib` or `rlib`) compiled for the x86-64 Linux host. The return value must be an integer or boolean. Inputs can also use unit, fixed arrays, tuples and top-level shared borrows of supported values. See [replay examples and exact limits](REPLAY.md). The CLI selects the library's active features, requests a locked offline build in a fresh directory and captures the MIR used for code generation. It checks the target and artifact identity, requires the same MIR and contracts as the original check, then links that library into a separate harness. The harness runs with the invoking user's privileges. Build scripts, native code and dependencies are in the trust boundary. There is no execution sandbox.

A confirmed failing return or panic under feasible entry conditions can establish `Disproven` for that input. If the codegen capture differs, compilation fails, the target is ineligible, or the input fails to reproduce the violation, a candidate alone still leaves the outcome `Unknown`. Cross-compilation, binary targets, private functions, associated functions and mutable arguments cannot be replayed this way. Replay also rejects candidates that depend transitively on a cross-crate summary. A code generation build produces different crate hashes and metadata paths, so the replay comparison excludes the linkage record and only accepts a closed set of local calls. A fresh build can take seconds and uses the configured timeout. A successful proof or cache hit needs no replay. Standalone source checking has separate defaults and accepts `--no-replay` to disable execution.

## Incremental Z3 checks

`cargo provably check --backend z3` can remember a successful query for each function. A fresh compiler capture and symbolic execution still run. Reuse requires the same verifier and Z3 executable bytes, canonical workspace identity and complete typed verification problem. This includes the variables, entry conditions, dependencies' substituted contracts, path facts, assertions and source spans. An implementation edit that produces an identical problem can reuse the result. A failed dependency must still block the caller, even if the caller's problem is unchanged. Only successful runs with feasible entry conditions and all goals discharged qualify.

On Unix the cache lives under `$XDG_CACHE_HOME/provably-z3-v1` or `$HOME/.cache/provably-z3-v1`, with a separate directory per workspace. The CLI checks path ownership and permissions, refuses symbolic links and workspace-local cache locations, and publishes each result by atomic rename. A missing or malformed entry cannot establish a successful result. The cache stores digests only. SHA-256 keys detect mismatched contents, but anyone with access as the invoking user could still fabricate a result. This relies on a trusted account, workspace, executable installation, dynamic libraries and environment. Never import this directory as a proof bundle or share it between trust domains.

Use `--no-cache` to force fresh solver queries, including for independent checks in CI. AnTT never uses these entries. `cargo provably clean` removes only the current workspace's private Z3 entries. It leaves Cargo build products and user files untouched.

## Benchmark an installed verifier

After [installing the tools](INSTALL.md), run this command from the checkout. It measures the [ledger example](../examples/ledger) and its checked payment dependency.

```sh
python3 -I scripts/bench.py --binary "$(command -v cargo-provably)" \
    --manifest-path examples/ledger/Cargo.toml --workspace --function settle \
    --backend z3 --runs 10
```

Use `--backend antt` for rechecked proofs. To measure a separate consumer, supply its manifest and select a unique function. The script requires an existing Cargo.lock. It runs the verifier in the manifest's directory with `--locked --no-cache` and records the first invocation separately. This gives Cargo a chance to compile dependencies before the measured runs. Every selected function and its dependencies must have fresh successful proofs with at least one obligation each.

The JSON includes samples, medians and the nearest-rank 95th percentile in microseconds. Wall time includes process startup and output. Frontend time includes installation checks, Cargo discovery and compilation. Verification time includes symbolic execution and proof work. The benchmark hashes the verifier, installed bundle manifest when present, requested and workspace manifests, lockfile and source files named by verified functions. This bookkeeping happens outside the timed calls. The script rejects drift in those inputs, proof dependencies, obligation counts, target triples, feature lists or pointer widths. These hashes identify the measured inputs without recording every file a build script or procedural macro could read.

### External consumer measurement

The [installation example](INSTALL.md#use-it-in-a-project) produced four obligations for `account::lib::account::withdraw`. The following measurements used a release build of verifier sources at `4d71985`, installed with Cargo checksum freshness, and benchmark script `764735d`. The machine ran `x86_64-unknown-linux-gnu` under a shared four-CPU quota with the pinned nightly, Z3 and AnTT. Cargo was offline. Each backend ran once for warm-up and 11 more times with fresh verification. Times are milliseconds, reported as median / p95. With 11 runs the nearest-rank p95 is the maximum.

| Backend | Wall | Frontend | Verification |
| --- | ---: | ---: | ---: |
| Z3 | 230.7 / 327.4 | 213.9 / 299.3 | 13.9 / 26.4 |
| AnTT and core recheck | 672.9 / 897.1 | 300.6 / 459.5 | 351.7 / 432.6 |

The first Z3 invocation took 3.95 seconds including a dependency build. The AnTT warm-up reused Cargo build products and took 0.55 seconds. These small-function measurements exclude installation time. They provide no timing guarantee for other contracts, machine loads or tool versions. To repeat them after following the installation example, run this from the checkout and substitute the external manifest path.

```sh
for backend in z3 antt; do
    CARGO_NET_OFFLINE=true python3 -I scripts/bench.py \
        --binary "$(command -v cargo-provably)" --manifest-path /path/to/account/Cargo.toml \
        --function withdraw --backend "$backend" --runs 11
done
```

## Reproduce the Cargo integration tests

The full ignored suite uses the real compiler adapter, both proof backends and a 32-bit Rust standard library. On x86-64 Linux, run these commands from the checkout.

```sh
bash scripts/bootstrap.sh
rustup target add i686-unknown-linux-gnu --toolchain nightly-2026-08-15
cargo test --locked -p cargo-provably --bin cargo-provably -- project:: --include-ignored
cargo test --locked -p cargo-provably --test cargo -- --include-ignored
```

No 32-bit linker is needed. The cross-target regression checks signed and unsigned pointer-width limits under i686, verifies that x86-64 has violating inputs, repeats i686 to check cache isolation and rejects replay on the host of a cross-target witness. The other tests exercise real Cargo dispatch, module edits, feature selection, dependent calls, stale captures, failed proofs and cleanup. The workspace tests also exercise aliases of identically named libraries, failed dependencies, call preconditions, fresh AnTT verification of a transitive caller and rejection of its old proof after a dependency edit.
