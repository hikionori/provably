# Contributing to Provably

Start by identifying the guarantee your change affects. The
[architecture](docs/ARCHITECTURE.md) traces a selected Rust body from
compiler capture through proof checking. The [verification model](docs/VERIFICATION_MODEL.md)
and [trust model](docs/TRUST_MODEL.md) explain which claims are justified.
Follow [private reporting](SECURITY.md) for a suspected false proof or
security issue.

## Build and test

Use a trusted x86-64 Linux checkout with the [prerequisites](docs/INSTALL.md#prerequisites).
The compiler adapter is a separate Cargo workspace. Bootstrap checks the
compiler pins, builds the adapter and proof tools and verifies the Z3
executable. No global Provably installation is necessary.

```bash
bash scripts/bootstrap.sh
rustup component add --toolchain nightly-2026-08-15 rustfmt clippy
rustup target add --toolchain nightly-2026-08-15 i686-unknown-linux-gnu
cargo build --workspace --locked
export PATH="$PWD/target/debug:$PATH"
export PROVABLY_DRIVER="$PWD/driver/target/release/provably-driver"
export ANTT="$PWD/target/tools/antt"
export Z3="$PWD/target/tools/z3/bin/z3"
export PROVABLY_INTEGRATION=1
cargo-provably doctor
```

```bash
cargo fmt --all --check
cargo fmt --manifest-path driver/Cargo.toml --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --manifest-path driver/Cargo.toml --all-targets --locked -- -D warnings
for profile in debug release; do
  flags=()
  if [[ "$profile" == release ]]; then flags+=(--release); fi
  cargo test --manifest-path driver/Cargo.toml --locked "${flags[@]}" -- --include-ignored
  cargo test --workspace --locked "${flags[@]}" -- --include-ignored
done
```

Rebuild the adapter with `bash scripts/bootstrap-driver.sh` whenever the
compiler exchange changes. The complete [workflow](.github/workflows/verify.yml)
also checks documentation, sample selection, the ledger, installation and
the integration clients. The [validation guide](docs/VALIDATION.md) gives
the local commands. Check the resolved paths in doctor if an older installed
Cargo subcommand takes precedence.

## Testing a semantics change

1. Reduce the issue to a Rust function with a reviewed contract. Record
   the compiler target, configuration, exact expected result and boundaries.
   Include a neighboring unsupported construct and an intentionally wrong
   body with the same contract.
2. Compare compiled execution with a separate specification or small-domain
   oracle. Keep code used for the expected answer independent of the verifier.
   Include paths that abort, return early, mutate state or use a helper when
   relevant. A solver model needs confirmation before reporting a Rust bug.
3. Check both proof engines and all affected modes. Inspect `--format json
   --trace` for goal coverage, entry conditions, path facts and source
   attribution. Preserve definedness checks before simplification. A new
   unsupported case must fail explicitly. Document any additional trust.
4. Add the regression to a normal test target or to the
   [correspondence suite](validation/correspondence/README.md) and exercise
   the real tools. Check rejected input, overstated evidence and failure
   propagation in downstream reports. Update examples, schema, client tests
   and user documentation for visible changes.
5. For changes to translation, arithmetic, automation or evidence, compare
   against the [frozen baseline](docs/SOUNDNESS_AUDIT.md). Run the
   [primary](validation/primary/README.md) and
   [supplementary](validation/supplementary/README.md) validators from
   separate output directories. Leave historical subjects, contracts,
   seeds, results and negative controls intact.

## Review

Keep commits focused. Include the problem, intended semantics, assumptions,
test commands, actual counts, regressions, unresolved cases and reproduction
steps. Record timing conditions for performance claims and keep generated
builds and large reproducible tables out of Git.

Review changes to `requires`, `assumes`, postconditions, frames, invariants,
logical definitions and selection separately from implementation edits.
Do not regenerate an approved review record just to turn a failing check
green. A human or AI proposal must pass the same checks against the same
reviewed contract. See [integration guidance](docs/INTEGRATIONS.md).
Changes to compiler or AnTT pins require a fresh assessment of their trust
assumptions, the checker build flags and artifact compatibility.
