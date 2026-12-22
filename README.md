# Provably

**Prove Rust contracts with `cargo provably`. No new language required.**

Anthropic built [Rattle](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle), a language for verified software. Provably takes the proof assistant from the same project, [AnTT](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt), and puts it to work on Rust functions in your existing crate.

Take a withdrawal function. Keep its body and add three attributes.

```rust
use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
#[ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}
```

`result <= balance` looks reassuring. A function that always returns zero would satisfy it, even if you withdrew nothing. The other postcondition catches that bug by requiring every unit of the original balance to be accounted for.

For every pair of `u64` inputs where `amount <= balance`, Provably checks both postconditions and proves the subtraction cannot underflow. The caller still has to meet the precondition. These attributes add no runtime checks.

```text
PROVED withdraw · 4 obligations · antt · L3 · strict · KernelChecked
```

**Experimental · Linux x86-64 · [Supported Rust subset](docs/SUPPORTED_RUST.md)**

[Quickstart](QUICKSTART.md) · [Installation](docs/INSTALL.md) · [Ledger tutorial](examples/ledger/README.md) · [Soundness evidence](docs/SOUNDNESS_AUDIT.md) · [Benchmarks](docs/BENCHMARKS.md) · [Real projects](docs/REAL_WORLD_EVALUATION.md)

## Why a crate and a Cargo command?

Suppose you maintain a ledger in Rust and want to verify one withdrawal function. With Provably, you add a small marker crate to your dependencies. Your usual build still goes through `rustc`. When you ask for verification, a Cargo command reads the compiler’s typed intermediate representation (MIR) and translates the selected code and contracts into proof obligations.

[Rattle](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle) also offers a Rust dialect. The important difference is how far the proof goes.

| | Rattle | Provably |
| --- | --- | --- |
| Where you start | A program accepted by the Rattle frontend | An existing Rust crate with annotated functions |
| What you can check | For supported builds without foreign code, a verified backend carries guarantees through to a Linux x86-64 executable | In strict mode, `antt-core` rechecks proofs of the obligations generated from Rust MIR |
| What you still trust | The frontend translation into Rattle’s intermediate representation | Rust’s frontend and Provably’s translation from MIR to logic, among [other assumptions](docs/TRUST_MODEL.md) |

If you need a guarantee about the executable, Provably stops too early. If you want to verify a function without moving it out of your crate, [try it on a two-crate ledger](examples/ledger/README.md).

Provably is an independent project. No endorsement by Anthropic is implied.

## Try it locally

Use Linux x86-64 with rustup, a C toolchain, curl, tar, Python 3 and pip. Allow several minutes and about 9 GiB of memory for the initial AnTT build. Use trusted sources and tools. Building a Cargo project can execute build scripts and procedural macros. Replaying a standalone counterexample runs compiled code.

```sh
git clone --branch feat/antt-verifier https://github.com/hikionori/provably.git
cd provably
bash scripts/install.sh
prefix="${CARGO_HOME:-$HOME/.cargo}"
export PATH="$prefix/bin:$PATH"
export RUSTUP_TOOLCHAIN=nightly-2026-08-15
unset PROVABLY_DRIVER Z3 ANTT
bundle=$(realpath "$prefix/libexec/provably/current")
cargo provably doctor
cargo provably check samples/valid.rs --function withdraw
```

The local installer builds a versioned bundle, provisions the pinned Rust nightly if needed and checks both a proof and a replay before activation. The crates are unpublished. See [installation](docs/INSTALL.md) for isolated prefixes, offline reuse and upgrades.

The last command checks [`withdraw`](samples/valid.rs) and reports the four proved obligations shown above. The other three functions in the file are outside the selection.

Now try the [incorrect implementation](samples/invalid.rs). It returns zero whenever `amount < balance`. The following command exits 1.

```sh
cargo provably check samples/invalid.rs --function wrong
```

An excerpt from one run shows a valid input and its actual return value.

```text
UNPROVED wrong · PV0001 Disproven · samples/invalid.rs:8:2 · strict · ConcreteCounterexample
  bb4 ensures #1 (result + amount == balance)
  Replayed inputs · amount = 0, balance = 1
  Compiled Rust returned 0u8 and violated a postcondition.
  The only return value satisfying the contract for these inputs is 1u8 (Z3).
```

Withdrawing nothing should leave the balance unchanged. Returning `balance - amount` on both branches fixes the error. A solver can choose different inputs. A failed proof alone leaves the question open.

## How much Rust works today?

Start with small integer algorithms or state transitions with clear boundaries. The verifier supports selected arithmetic, branches, structs, borrows, loops with induction, concrete generic instances and a limited set of collection operations. Unsafe code, arbitrary heap effects, escaping borrows, floating point and dynamic dispatch lie outside the model. Read the [supported Rust guide](docs/SUPPORTED_RUST.md) and [limitations](docs/LIMITATIONS.md) before selecting a project.

In [seven published libraries](docs/REAL_WORLD_EVALUATION.md), 49 of 154 inspected functions made it through translation. **17 received functional proofs with their original bodies intact.**

The [first soundness review](docs/SOUNDNESS_AUDIT.md) paired 2,024 correct implementations with 2,024 deliberately broken versions under unchanged contracts. Neither proof path accepted a broken version in that corpus. AnTT left 40 correct cases unresolved and reported 12 internal errors on broken cases. This was an internal experiment on a pinned revision. See also the [independent translation checks](validation/correspondence/README.md).

## Adopt in a Rust project

From a Rust library project in the same shell, add the local marker crate, then put the example function in the library. The [quickstart](QUICKSTART.md) includes a disposable project and a repair exercise.

```sh
cargo add provably --path "$bundle/provably"
cargo provably
cargo provably check --function withdraw --coverage
cargo provably check --workspace --format json --mode fast --no-cache
```

Cargo mode uses active features, modules and targets. It checks annotated functions and verifies their local dependencies. An empty target, ambiguous function or unverified callee cannot produce an unconditional success. Use `--coverage` to see which compiler bodies were outside the selection. Standalone mode expects a self-contained file with explicit markers on each function. See [Cargo integration](docs/CARGO.md).

Back in the Provably checkout, try the included workspace with a library that calls a second library. The [tutorial](examples/ledger/README.md) walks through a state invariant, a failed dependency, a concrete regression and a repair under the original reviewed contract.

```sh
cargo provably check --workspace --locked --manifest-path examples/ledger/Cargo.toml --coverage
python3 -I scripts/test-ledger.py
```

Use `#[verify]` for a supported safety-only return. Use `#[requires(...)]` and `#[ensures(...)]` for functional properties. Every `#[assumes(...)]` restricts the theorem and must be established by verified callers. Specifications use mathematical arithmetic. Unsigned-only signatures retain truncated subtraction in the logic. Use `math_sub(a,b)` for ordinary integer subtraction or `nat_sub(a,b)` to truncate at zero. Rust body arithmetic always has separate machine safety checks. For optional runtime assertions on scalar functions, see [runtime contracts](src/lib.rs).

## Choose the assurance you need

A pinned Rust compiler supplies typed control flow. Provably extracts contracts and generates mathematical obligations for each selected function and its dependencies. All three modes use Z3 to check that the entry conditions are satisfiable.

| Mode | Evidence on success | What happens |
| --- | --- | --- |
| `strict`, the default | `KernelChecked` | AnTT proves the generated declarations and `antt-core` rechecks the artifacts. |
| `fast` | `SolverVerified` | Z3 refutes each negated obligation. A matching private cache can reuse successful queries. |
| `hybrid` | `KernelChecked` | Z3 screens for failures before the same AnTT proof and core recheck required by strict mode. |

Use `--mode fast` for solver feedback, or `--mode hybrid` to screen for failures while requiring kernel evidence on success. The aliases `--backend antt` and `--backend z3` select strict and fast respectively. An inconclusive strict check stays inconclusive.

[Levels](docs/VERIFICATION_MODEL.md) describe scope separately. L0 is ordinary compilation and L1 is opt-in runtime checking. L2 covers modeled safety. L3 adds a functional postcondition. L4 covers a verified functional contract with dependencies or checked state invariants or frames. L5 records recheckable artifacts for a selected subject. A proof concerns the generated obligations for the selected configuration. The [trust model](docs/TRUST_MODEL.md) includes the translation from Rust and both proof interfaces.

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

Add `--verbose` for mathematical premises and claims, `--timings` for phase totals or `--format json --trace` for generated paths and obligations. No result certifies a compiled binary, other configurations or unselected code.

Use `--no-replay` to inspect candidate values without executing the witness. Standalone files enable scalar replay by default. Explicit `--replay` also allows supported arrays, tuples and shared inputs, or a freshly built eligible Cargo library. Only run trusted code. See [replay](docs/REPLAY.md) for examples and [integration tools](docs/INTEGRATIONS.md) for the report schema, editor, LSP, MCP, agent skills and regression generation.

## Examples

<details>
<summary>Browse 17 examples, from arithmetic to loop invariants and collections</summary>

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

</details>

## Save and recheck evidence

```sh
proof_dir="$(mktemp -d)/withdraw"
cargo provably check samples/valid.rs --function withdraw --export "$proof_dir"
cargo provably recheck "$proof_dir"
cargo provably check samples/valid.rs --function withdraw --against "$proof_dir"
```

The first recheck covers saved formulas. The last command also compiles the selected program again, verifies dependencies, checks feasibility and compares the regenerated problem with the saved one. The binding includes paths and spans, so moving a checkout or changing another function can require a new export. Proof files are not signed. Read [AnTT integration notes](docs/ANTT.md) before interpreting them.

## Other Rust verification tools

| Approach | What to compare |
| --- | --- |
| Rust unit and property tests | Tests observe specific executions, including behavior outside this subset. Keep them alongside proofs, especially for integration and assumptions at API boundaries. |
| [Kani](https://github.com/model-checking/kani/blob/8ce0d94a9885348d4df3b84a1e7a0c5c44ba6995/README.md) | Bit-precise model checking uses verification harnesses. Provably uses contracts, explicit machine-range checks and inductive rules for admitted loops. |
| [Verus](https://github.com/verus-lang/verus/blob/462108d3a767b9538586c705bf3e5b523518f6b8/README.md) and [Flux](https://github.com/flux-rs/flux/blob/94a22733fc198adc88b5f84855c2846dea4874d6/README.md) | Verus supports proof code and solver-backed specifications. Flux uses refinement types. Provably exposes Rust attributes and a choice of solver or kernel evidence. |

These comparisons use the projects’ documentation. We have no head-to-head performance or coverage measurements. See [engineering decisions](docs/DECISIONS.md).

## Development

Start from a trusted checkout. [Contributing](CONTRIBUTING.md) describes the compiler adapter, proof tools, tests and review policy.

<details>
<summary>Build and run the test suites</summary>

```sh
bash scripts/bootstrap.sh
cargo build --workspace --locked --release
export PATH="$PWD/target/release:$PATH"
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

</details>

[Architecture](docs/ARCHITECTURE.md) · [Frontend](docs/FRONTEND.md) · [Ownership](docs/OWNERSHIP.md) · [Validation](docs/VALIDATION.md) · [Editor and AI integrations](docs/INTEGRATIONS.md) · [Roadmap](docs/ROADMAP.md)

[Migration](docs/MIGRATION.md) · [Adversarial review](docs/ADVERSARIAL_REVIEW.md) · [Engineering decisions](docs/DECISIONS.md) · [Release readiness](docs/RELEASE_READINESS.md)

[Apache-2.0](LICENSE). AnTT and Z3 have their own licenses. See [security reporting](SECURITY.md) and the [changelog](CHANGELOG.md).
