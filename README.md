# Provably

Provably checks contracts on Rust functions. It uses a pinned Rust compiler to extract typed control flow, generates mathematical verification conditions and checks them with [AnTT](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt). An explicit Z3 mode is available for faster feedback.

```rust
use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
#[ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}
```

For every pair of machine integers satisfying the precondition, the subtraction must be safe and both postconditions must hold. Ordinary compilation erases the static checks. Running the verifier is a separate step. This is an experimental framework for a [restricted Rust subset](docs/VERIFICATION_MODEL.md).

[Install locally](docs/INSTALL.md) · [Follow the ledger tutorial](examples/ledger/README.md) · [Check current coverage](docs/IMPLEMENTATION_STATUS.md) · [Review trust assumptions](docs/TRUST_MODEL.md)

## Try it locally

Use Linux x86-64 with rustup, a C toolchain, curl, tar, Python 3 and pip. Allow several minutes and about 9 GiB of memory for the initial AnTT build. Use trusted sources and tools. Building a Cargo project can execute build scripts and procedural macros. Replaying a standalone counterexample runs compiled code.

```sh
git clone --branch feat/antt-verifier https://github.com/hikionori/provably.git
cd provably
bash scripts/bootstrap.sh
cargo build --workspace --release --locked
export PATH="$PWD/target/release:$PATH"
cargo provably doctor
cargo provably samples/valid.rs
cargo provably check samples/induction.rs --backend z3 --timings
cargo provably samples/invalid.rs --format json   # expected exit 1
```

The bootstrap builds the compiler adapter and only the required AnTT tools. It installs a checksum-pinned Z3 binary for entry feasibility and witness generation. Tool paths can be set explicitly using `PROVABLY_DRIVER`, `ANTT` (the AnTT workspace) and `Z3` (the executable).

For a versioned local installation, use `bash scripts/install.sh` in the checkout. It builds the same tools, stages a copy of the marker crate and verifies a proof before activation. Follow the [installation instructions](docs/INSTALL.md) for prerequisites, an isolated prefix and offline reuse. Registry installation is unavailable while the crates remain unpublished.

## Adopt in a Rust project

The crates are unpublished. With the checkout built and its CLI on PATH, run the following in a Rust library project. Use the absolute checkout path and put the example function in the library.

```sh
cargo add provably --path /path/to/provably
cargo provably
cargo provably check --function withdraw --coverage
cargo provably check --workspace --format json --backend z3 --no-cache
```

Cargo mode uses active features, modules and targets. It checks annotated functions and verifies their local dependencies. An empty target, ambiguous function or unverified callee cannot produce an unconditional success. Use `--coverage` to see which compiler bodies were outside the selection. Standalone mode expects a self-contained file with explicit markers on each function. See [Cargo integration](docs/CARGO.md).

Try the included workspace with a library that calls a second library. The [tutorial](examples/ledger/README.md) walks through a state invariant, a failed dependency, a concrete regression and a repair under the original reviewed contract.

```sh
cargo provably check --workspace --locked --manifest-path examples/ledger/Cargo.toml --coverage
python3 -I scripts/test-ledger.py
```

Use `#[verify]` for a supported safety-only return. Use `#[requires(...)]` and `#[ensures(...)]` for functional properties. Every `#[assumes(...)]` restricts the theorem and must be established by verified callers. Specifications use mathematical arithmetic. Unsigned-only signatures retain truncated subtraction in the logic. Use `math_sub(a,b)` for ordinary integer subtraction or `nat_sub(a,b)` to truncate at zero. Rust body arithmetic always has separate machine safety checks. For optional runtime assertions on scalar functions, see [runtime contracts](src/lib.rs).

## Read a result

| Status | Interpretation |
| --- | --- |
| Proven | All generated obligations passed under the reported conditions. Check the backend and assurance level. |
| Disproven | A concrete input reproduced a panic or false postcondition in compiled Rust. |
| Unknown | Proof search did not settle the request. A displayed model can be spurious. |
| Unsupported | A construct or requested configuration lacks verified semantics. |
| Blocked | A prerequisite failed, including an inconsistent entry condition or an unverified callee. |
| InternalError | A tool or internal consistency check failed. |

Exit 0 requires every result to be Proven. Exit 1 covers Disproven and Unknown. Exit 2 covers unsupported input, blockers, usage and tool errors. Use `cargo provably explain PV0006` for diagnostic guidance. For tools, choose `--format json` or `--format sarif`.

AnTT checks fresh declarations and `antt-core` rechecks their artifacts. `--backend z3` trusts an SMT solver and does not claim a kernel proof. No result certifies a compiled binary, other configurations or unselected code. See the [trust model](docs/TRUST_MODEL.md) and [implementation status](docs/IMPLEMENTATION_STATUS.md).

Use `--no-replay` to inspect candidate values without executing the witness. Standalone files enable scalar replay by default. Explicit `--replay` also allows supported arrays, tuples and shared inputs, or a freshly built eligible Cargo library. Only run trusted code. See [replay](docs/REPLAY.md) for examples and [integration tools](docs/INTEGRATIONS.md) for the report schema, editor, LSP, MCP, agent skills and regression generation.

## Examples

| Source | Demonstration |
| --- | --- |
| [Arithmetic](samples/valid.rs) | Underflow, capped addition, natural subtraction and early exits |
| [Counterexamples](samples/invalid.rs) | Overflow at u64::MAX and an incorrect return |
| [Storage](samples/storage.rs) | Struct invariants, mutable methods, old values and constructors |
| [Telemetry](samples/telemetry.rs) | Array updates, shared and mutable loans, enums and finite quantifiers |
| [Induction](samples/induction.rs) | Inferred and explicit loop invariants, ranges and decreasing recursion |
| [Proof helpers](samples/proofs.rs) | Safety-only checks, ghosts, claims, frames and lemmas |
| [Charges](samples/charges.rs) | Pure definitions with transitive preconditions and dependencies |
| [Bit operations](samples/bits_shifts.rs) | Symbolic shift counts for 8-bit and 16-bit operands |
| [Wide integers](samples/wide.rs) | Signed and unsigned 128-bit boundaries and casts |
| [Borrowed loop calls](samples/loop_calls.rs) | Induction with a mutating helper and an unchanged neighboring element |
| [Generic functions](samples/generics.rs) | Concrete instances, trait obligations, associated types and const parameters |
| [Quotas](samples/quotas.rs) | An array of structures, indexed writes and nested field invariants |
| [Quantifiers](samples/quantifiers.rs) | Matrix transpose and nested finite domains |
| [Sequences](samples/ordering.rs) | Order, equality and membership over checked intervals |
| [Collections](samples/shrink.rs) | Vector truncation, pop, string clearing and Boolean-key maps |
| [Polynomial order](samples/polynomial_order.rs) | Checked algebraic proof automation |
| [Differential corpus](samples/corpus) | Signed arithmetic, casts, matches, control flow and direct calls |

### Save and recheck evidence

```sh
proof_dir="$(mktemp -d)/withdraw"
cargo provably check samples/valid.rs --function withdraw --export "$proof_dir"
cargo provably recheck "$proof_dir"
cargo provably check samples/valid.rs --function withdraw --against "$proof_dir"
```

The first recheck covers saved formulas. The last command also compiles the selected program again, verifies dependencies, checks feasibility and compares the regenerated problem with the saved one. The binding includes paths and spans, so moving a checkout or changing another function can require a new export. Proof files are not signed. Read [AnTT integration notes](docs/ANTT.md) before interpreting them.

## Development

```sh
rustup component add --toolchain nightly-2026-08-15 rustfmt clippy
rustup target add i686-unknown-linux-gnu --toolchain nightly-2026-08-15
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --release --locked
cargo test --workspace --locked -- --include-ignored
cargo test --workspace --release --locked -- --include-ignored
cargo test --manifest-path driver/Cargo.toml --locked -- --include-ignored
python3 -I scripts/test-samples.py --binary "$PWD/target/release/cargo-provably"
```

The compiler adapter is a separate workspace. Rebuild it with `bash scripts/bootstrap-driver.sh` when the exchange format changes.

[Architecture](docs/ARCHITECTURE.md) · [Frontend](docs/FRONTEND.md) · [Ownership](docs/OWNERSHIP.md) · [Validation](docs/VALIDATION.md) · [Editor and AI integrations](docs/INTEGRATIONS.md) · [Roadmap](docs/ROADMAP.md)

[Migration](docs/MIGRATION.md) · [Adversarial review](docs/ADVERSARIAL_REVIEW.md) · [Engineering decisions](docs/DECISIONS.md) · [Release readiness](docs/RELEASE_READINESS.md)

Apache-2.0. AnTT and Z3 have their own licenses. This project is independent of Anthropic.
