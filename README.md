# Provably

Check arithmetic contracts on standalone Rust functions with [AnTT](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt).

```rust
#[provably::requires(amount <= balance)]
#[provably::ensures(result + amount == balance)]
#[provably::ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}
```

Provably checks the subtraction for underflow and both postconditions. Removing the precondition leaves the subtraction unsafe when the amount exceeds the balance.

## Try it from a checkout

This experimental version targets x86-64 Linux. Install rustup, a C toolchain, curl and tar. Allow several minutes and about 9 GiB of memory for the initial AnTT build. The script downloads a pinned Rattle archive and builds only the AnTT tools. If these are already built, skip the script and set ANTT to their workspace directory.

```sh
bash scripts/bootstrap.sh
export ANTT="$PWD/target/tools/antt"
cargo build --workspace --locked
export PATH="$PWD/target/debug:$PATH"
cargo provably samples/valid.rs
cargo provably samples/invalid.rs   # expected to exit 1
```

The first run should print the following.

```text
PROVED withdraw · 3 obligations
PROVED saturating · 3 obligations
PROVED increment · 2 obligations
PROVED cap · 3 obligations
```

For a persistent CLI use `cargo install --locked --path cli`. Keep ANTT set. The optional `provably` crate at the repository root supplies the two attribute macros for ordinary Rust builds via a local path dependency. These markers add no runtime checks. Only an explicit verifier invocation checks contracts.

## Scope and interpretation

- Pass one UTF-8 file containing only free functions. Give each function at least one parameter and one fully qualified `#[provably::ensures(...)]`. Use one unsigned type per function (u8, u16, u32 or u64). Reserve `result` for the return value.
- Use parameters, integer literals, local bindings, addition, subtraction, ordered comparisons, if/else and returns. Calls, loops, pointers, traits, macros in function bodies and mixed widths are outside the supported subset. Some equivalent Rust expressions can produce unsupported MIR.
- Each contract is one comparison using `==`, `<`, `<=`, `>` or `>=`. Contract terms use mathematical naturals, unsuffixed literals up to u64::MAX, unbounded addition and subtraction truncated at zero. Function bodies use checked machine arithmetic. The verifier proves safety separately.
- Preconditions are assumptions. Callers and satisfiability of preconditions are unchecked. Contradictory assumptions can make a proof vacuous.
- Exit 0 means all generated obligations passed both checks. Exit 1 means a tactic could not prove a goal. Candidate witnesses in its diagnostic may need independent confirmation. Exit 2 indicates unsupported input or a tool error.

## Implementation and limits

The CLI parses each function with syn, removes its marker attributes and compiles it in isolation with pinned rustc, edition 2024 and overflow checks enabled. A symbolic executor follows both successors of comparisons, tracks local values and creates goals at overflow assertions and returns. Each function has a fresh temporary AnTT project and cache. The CLI runs omega through antt check and rechecks accepted artifacts with antt-core using the native naturals extension.

The source extraction, unstable textual MIR translation, compiler and AnTT are trusted. The checks cover the generated formulas under the given assumptions. They do not certify a binary or validate a whole Cargo project. Use trusted inputs only. The executor limits paths to 512 block visits per function. This is a research prototype and has no security audit.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# With ANTT set, also run actual proof checks and mutations
cargo test --workspace --locked -- --include-ignored
```

The suite includes an exhaustive comparison of saturating subtraction against Rust for all 65,536 u8 pairs, unsupported input checks and mutations of branch results, preconditions and postconditions.

Apache-2.0. AnTT is an external dependency with its own notices. This project is independent of Anthropic.
