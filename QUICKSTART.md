# Verify your first Rust crate

Provably checks contracts on Rust functions. This walkthrough proves a withdrawal correct, reproduces a bad withdrawal in compiled Rust and checks the repair. You can run it in a fresh Bash session on x86-64 Linux.

## Install the unpublished tools

Start at the root of a trusted Provably checkout. You need Rustup, a C toolchain, Python 3 with pip and the [other Linux utilities](docs/INSTALL.md#prerequisites). The first build downloads a pinned Rust nightly, Z3 and AnTT. Allow several minutes and about 9 GiB of memory for AnTT. The commands below use the default installation prefix.

```bash
bash scripts/install.sh
prefix="${CARGO_HOME:-$HOME/.cargo}"
export PATH="$prefix/bin:$PATH"
export RUSTUP_TOOLCHAIN=nightly-2026-08-15
unset PROVABLY_DRIVER Z3 ANTT
bundle=$(realpath "$prefix/libexec/provably/current")
cargo provably doctor
```

Doctor should show tools under the resolved bundle, confirm a proof and its independent recheck, and report that compiled replay passed. It runs a built-in example with a deliberate bug to check that the installation can also confirm failures. The environment changes apply to this shell. The demo uses the pinned toolchain for ordinary Cargo commands too. Your application can keep its own compatible Rust toolchain.

## Prove a withdrawal

Create a disposable library outside the verifier checkout. The local path supplies the unpublished `provably` dependency. For an existing project, run just the `cargo add` command from its directory and add the function alongside your existing code.

```bash
demo=$(mktemp -d)
cd "$demo"
cargo new --lib --vcs none account
cd account
cargo add provably --path "$bundle/provably"
```

Replace **only the new demo's** `src/lib.rs` with this code.

```rust
use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
#[ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}
```

```bash
cargo check --locked
cargo provably
```

Expect a proved result for `account::lib::account::withdraw` with backend `antt` and evidence `KernelChecked`. The caller must supply an amount no greater than the balance. For every such input, subtraction is safe, adding the withdrawal back recovers the starting balance and the result cannot exceed it. The attributes add no checks to ordinary builds. Running the verifier is a separate step.

## Reproduce a wrong answer

Use the disposable demo for the edits below. Keep the contract and change the function body to return zero. Run replay only on trusted projects. Cargo can execute build scripts and procedural macros, and `--replay` runs a compiled program under your account.

```bash
sed -i 's/balance - amount/0/' src/lib.rs
cargo provably check --locked --replay
```

Expect exit **1** and `PV0001 Disproven`. For example, a balance of 1 and a withdrawal of 0 should leave 1. The compiled function returned 0. The verifier can choose another failing input. In Cargo mode, a candidate without confirmed replay can remain `Unknown`.

For a more detailed explanation, rerun the failing command with
`--verbose`. Look for an open goal and its source location. The lines
marked `given` list what the verifier knows on this path. The `show`
line states what the implementation must establish.

## Repair and check coverage

```bash
sed -i 's/^    0$/    balance - amount/' src/lib.rs
cargo provably check --locked --coverage
```

Expect exit **0**. The demo should have one discovered function, one annotated, one checked and one proven. Check the selected targets, assumptions and omissions before drawing conclusions about a larger project.

The default `strict` mode uses AnTT and its independent core rechecker. Z3 checks feasibility and supplies candidate inputs. For solver-only feedback, run `cargo provably check --locked --mode fast` or the equivalent `--backend z3`. Successful fast checks report `SolverVerified`. The optional `--mode hybrid` checks for potential failures with Z3 first and still requires a rechecked proof for success. Add `--format json` for machine-readable results.

Next, try the [two-crate ledger](examples/ledger/README.md), read about [counterexample replay](docs/REPLAY.md) or review [installation and upgrades](docs/INSTALL.md). Provably is experimental. Review the [verification model](docs/VERIFICATION_MODEL.md) and [trust assumptions](docs/TRUST_MODEL.md) before applying it to production code.
