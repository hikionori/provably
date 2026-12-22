# Verify a reservation ledger

This small Cargo workspace shows how to adopt contracts in an existing application. The [payments library](payments/src/lib.rs) checks a withdrawal. The [account library](account/src/lib.rs) uses it to settle a reservation. Amounts are integer cents.

## 1. Run the Rust tests

From the repository root, [install the verifier](../../docs/INSTALL.md) or build the checkout and put its CLI on your PATH. The example uses path dependencies, so it does not need published crates.

```sh
manifest=examples/ledger/Cargo.toml
cargo test --locked --workspace --manifest-path "$manifest"
cargo test --locked --workspace --all-features --manifest-path "$manifest"
```

The second command enables `payments/runtime-checks`. Its extra test expects an overdraft to panic at the precondition. This is an executable check of one call. The feature is off when running the static verifier so that it sees the original body.

## 2. Prove the withdrawal

```sh
cargo provably check --manifest-path "$manifest" --locked --package payments --function withdraw
```

For all valid `u64` inputs, `amount <= balance` makes subtraction safe. The postconditions require that adding the amount back recovers the input and that the balance never increases. Both arithmetic safety and the postconditions are proof obligations.

## 3. Prove the state transitions

```sh
cargo provably check --manifest-path "$manifest" --locked --workspace --coverage
cargo provably check --manifest-path "$manifest" --locked --workspace --function Account::settle --format json
```

The first check covers six functions across both packages. `Account` must have `reserved <= balance` at entry and on return. `reserve` increases the reservation while `#[frame(self.balance)]` keeps the total fixed. `try_reserve` checks available funds before committing. Its postcondition specifies the new reservation for success and rejection.

The filtered check also verifies the exact imported implementation of `payments::withdraw`. The proof combines the account invariant and `amount <= self.reserved` to discharge the withdrawal precondition. The invariant may be temporarily open between the two assignments in `settle`. It must hold again on return. Checking only the account package cannot establish the external summary, so select both packages with `--workspace`.

## 4. Try a failed implementation and a guarded repair

```sh
python3 -I scripts/test-ledger.py
```

The script uses a temporary copy and the Z3 backend. It records the current specifications, changes the withdrawal to return the original balance, checks that the caller is blocked and replays the faulty function against the compiled Cargo library. The generated Rust test fails. The script then removes a postcondition. The weaker withdrawal now verifies locally, but the [contract guard](../../docs/INTEGRATIONS.md) detects the changed specification. Finally, restoring the original implementation and contract makes the regression and the complete guard pass.

This is a local demonstration of the mechanism. A real project needs a separately reviewed baseline, protected verification tools and CI rules that the implementer cannot replace. The guard intentionally checks the selected backend and Cargo configuration too.

## 5. Recheck the settlement proof and its target

Run these commands from the repository root. Choose an empty output path.
Both packages must be selected because settlement calls the other library.

```sh
manifest=examples/ledger/Cargo.toml
proof="$(mktemp -d)/settle"
cargo provably check --workspace --locked --manifest-path "$manifest" --function settle --export "$proof" --format json
cargo provably recheck "$proof"
cargo provably check --workspace --locked --manifest-path "$manifest" --function settle --against "$proof" --format json
```

The JSON lists `Account::settle` with semantic level L4 and evidence level
L5. The `payments` library's `withdraw` has a separate L3 report.
`recheck` validates the stored formulas. The last command recompiles,
revalidates the dependency and checks that these are still the formulas
for the selected program.

On an x86-64 Linux host with the i686 standard library installed, try a
different compiler target.

```sh
rustup target add i686-unknown-linux-gnu --toolchain nightly-2026-08-15
cargo provably check --workspace --locked --manifest-path "$manifest" --function settle --target i686-unknown-linux-gnu
cargo provably check --workspace --locked --manifest-path "$manifest" --function settle --target i686-unknown-linux-gnu --against "$proof"
```

The fresh 32-bit proof succeeds. The last command must exit 2 with a
binding mismatch. An accepted proof from the original 64-bit compilation
cannot stand in for a new check, even though this function uses fixed-width
amounts and both fresh checks succeed.

With the i686 standard library available, `python3 -I scripts/test-ledger.py --with-evidence`
checks the complete repair and target-binding sequence in a disposable workspace.
