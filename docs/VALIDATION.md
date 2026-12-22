# Verification corpus and adversarial review

The corpus tests the connection between the program and the generated theorem.
A theorem prover cannot tell whether the verifier encoded the intended Rust
program. The independent check here executes Rust with overflow checks and
tests the contracts on its concrete results. This is an internal engineering
review. No external audit has taken place.

For the stabilization results, start with the [frozen audit and repeat
instructions](SOUNDNESS_AUDIT.md), [translation checks](../validation/correspondence/README.md),
[current benchmarks](BENCHMARKS.md) and [real-project study](REAL_WORLD_EVALUATION.md).
The earlier timings on this page identify specific historical builds.

Run `python3 -IB validation/check_results.py` with Python 3.12 from
the repository root to check the committed evidence without a build.
It recounts the audit changes, recomputes the timing summaries, checks
the project cohort and compares the recorded SHA-256 digests of the CLI,
compiler adapter, Z3, AnTT and core checker across the four studies. It
can detect inconsistent saved data. It cannot authenticate an arbitrary
checkout or establish that a newer build passes. Use the linked runners
to obtain fresh measurements.

## Reproduce

Use the pinned toolchain and prepare the checkout tools as described in
[Contributing](../CONTRIBUTING.md). The solver test expects Z3 on PATH or at the path in
`Z3`. Use trusted inputs because the tests compile and execute programs.

```sh
cargo test --locked -p cargo-provably --test corpus
cargo test --locked -p cargo-provably --test corpus -- --include-ignored
cargo test --locked -p cargo-provably --test adversarial -- --include-ignored
cargo build --locked --release -p cargo-provably
python3 -I scripts/test-samples.py --binary "$PWD/target/release/cargo-provably"
python3 scripts/bench.py --backend z3 --runs 15
python3 scripts/bench.py --backend antt --runs 15
```

The first test needs rustc, without any proof backend. The ignored tests
exercise the real CLI. The performance script requires an already-built
verifier. Both the measured and warm-up calls request fresh verification.
AnTT must be installed for its run.

To explore a group, run the verifier on a source file, for example
`cargo provably check samples/corpus/signed.rs --backend z3`.

## What the tests count

The [sample runner](../scripts/test-samples.py) checks **every** Rust file
under `samples/` against a [reviewable list of functions](../samples/expected.json).
New files and changed instance names require a deliberate manifest edit.
Each run checks the complete selected names, coverage, status, backend,
absence of cached verdicts, signatures, assumptions, dependencies and
obligation counts. It compares both backend reports without requiring
identical solver witnesses. The two negative functions in
[invalid.rs](../samples/invalid.rs) must reproduce a panic and a wrong return
respectively. Keep their specifications unchanged when working on failures.

On the integrated branch, 35 files yielded **221 proved functions and two
replayed violations**, with 988 obligations per backend. These totals include
the 42 originals below, several concrete generic instances and the two
negative demonstrations. They exclude the generated mutations, ledger
workspace, test-only Rust sources and verifier unit tests. Function counts,
demonstration scenarios and independently checked input values measure
different things.

| Demonstrations | Functions | Questions exercised |
| --- | ---: | --- |
| [Unsigned](../samples/corpus/unsigned.rs) | 10 | Does the guard exclude overflow? Are both distance branches safe? What happens when consumption exceeds supply? |
| [Signed](../samples/corpus/signed.rs) | 10 | Do negative quotients round toward zero? Does MIN % -1 panic? Are both ends of the add and multiply ranges protected? |
| [Control flow](../samples/corpus/control.rs) | 10 | Does short-circuit evaluation guard division? Are signed switch cases, old parameter values, assertions and early returns distinguished? |
| [Conversions](../samples/corpus/conversions.rs) | 8 | Does widening happen before arithmetic? Are low bits, signedness, booleans and pointer-sized target types modeled correctly? |
| [Modular calls](../samples/corpus/calls.rs) | 4 | Is each argument substituted correctly, including the second call? Do branches prove the required preconditions? |

[The corpus test](../cli/tests/corpus.rs) generates two named faults for each
function. These include removed or imprecise guards, incorrect bodies,
boundary errors and overstrong claims. Only temporary test programs contain
the mutations. The 42 originals and 84 mutations are 126 distinct verification
cases, batched for speed. They are separate from adversarial rejection checks.
A test-harness count or the number of enumerated input tuples is a different
quantity.

The independent oracle compiles the same functions and their mutants with
`rustc -Coverflow-checks=yes -Cpanic=unwind`. It removes verification markers,
checks input guards and evaluates the postconditions with Rust booleans and
i128. The integers in these particular formulas fit in i128. One occurrence of
truncated unsigned subtraction in `leftover` uses an explicit zero floor. This
technique does not generalize to arbitrary mathematical contracts.

For each original the oracle enumerates all inputs of the declared types
(bool, u8, i8 and one u16), filters by the preconditions, requires a nonempty
domain and checks every admitted execution. For the mutants it stops at the
first panic or violation. The backend tests require exactly one result for
each name. Every original must be proven and every mutant must have both a
confirmed replay by the CLI and a witness that the independent test program
reproduces. Both real backend runs produced 42 proofs and 84 confirmed
violations, split into 39 panics and 45 incorrect returns.

The [property test](../cli/tests/corpus/properties.rs) generates a further
24 programs from a fixed seed. Each selects one of two sequences of three
signed operations. For every i8 input the test computes the outcome using
Rust's checked arithmetic, builds a bound on normal outputs, and checks
the static verdict. Any reported witness must lie in the computed set of
panicking inputs. The set of normal outputs can be empty.

## Review targets

* The initial PR head at `2ab8076` accepted two identically named functions
  by compiling them in isolation. It also accepted a u8 function with the
  impossible requirement `x == 256` and a false postcondition. Both returned
  success with the pinned AnTT backend. The regression suite rejects both.
* Ambiguous input names, unknown identifiers, ill-typed subexpressions that
  constant folding could erase, unsafe blocks, indirect calls, missing exits
  and cyclic promises must never yield a proof.
* A verified callee's postcondition may leave multiple outputs possible.
  Reusing the same symbolic result at two sites can turn an incorrect
  equality into a tautology. Choosing an arbitrary legal output can also
  fabricate a counterexample that no concrete call reproduces.
* A failing callee blocks its caller, even when the assumed postcondition
  would have been strong enough to prove the caller.

## Review of induction and state

[Adversarial tests](../cli/tests/adversarial.rs) also exercise these cases
against the real compiler adapter and solver.

* **Loops.** Initiation must hold on the zero-iteration path. Each path to a
  back edge, including `continue`, must restore the invariant and decrease
  the measure. A `break` or early return must establish its own postconditions.
  One mutation first overflows after 127 successful iterations. The test
  requires a concrete panic with input at least 128. Another mutation breaks
  out of a signed range too early.
* **Termination.** A chain of edges with integer measures satisfying
  `before >= 0 && after < before` must be finite. A final negative value
  cannot start another such edge. A nondecreasing edge or a bad invariant
  may describe an abstract state that no run visits. Neither proves that
  execution diverges. The tests require inconclusive results for stalled
  examples and a correct program with a faulty measure. The proofs assume
  sufficient time, stack and memory.
* **Recursion.** A decreasing recursive call must meet the callee's input
  requirements. Induction cannot justify an incorrect base case. A failed
  base case also blocks a nonrecursive caller. Mutual cycles do not qualify
  for the one-function rule.
* **State.** A new mutable poststate must replace the previous value even
  when the contract gives little information. Reassigning a reference local
  does not redirect a postcondition about its original argument. Changing an
  array index does not retarget a captured borrow. An invariant that is
  temporarily false between writes cannot support a call observing that state.

The tests require exact full-width witnesses for u64, i64, usize and isize
overflow and for i64 minimum divided by or reduced modulo -1. No result for
one supported target validates a different pointer width.

## Interpreting performance

The benchmark measures a single selected function in an already-built CLI.
It reports the raw microsecond samples, median and nearest-rank 95th
percentile, with the warm-up separately. Wall time includes process startup,
compiler work and reporting. Frontend and verification intervals come from
the CLI's timing instrumentation. The executable and input digests identify
the measured artifacts. Always report the host, tool versions and selected
backend alongside timings. No timing forms a correctness guarantee.

### Earlier development baseline

Measured on x86-64 Linux with four virtual cores, nightly-2026-08-15, Z3
4.15.4 and AnTT at `3237c1496bb7`. These single-function runs used one warm-up
and 15 measured checks each on `samples/valid.rs` selecting `withdraw`.
The release executable digest began `fbec99126e55`. Values in milliseconds
are median / p95. With a small sample the nearest-rank p95 is the maximum.

| Backend | Frontend | Verification | Wall |
| --- | ---: | ---: | ---: |
| Z3 | 26.29 / 31.65 | 13.04 / 16.24 | 41.29 / 46.61 |
| AnTT with feasibility and core recheck | 26.40 / 41.66 | 335.20 / 623.42 | 364.06 / 652.27 |

### Integrated measurements at 47500fa

These [raw reports](benchmarks) record release verifier digest
`fea89ca774e8a8` and, for the installed runs, bundle `ba65cddc2e45bd`.
The x86-64 Linux host had a shared four-CPU quota and 16 GiB of memory.
The compiler was nightly-2026-08-15, the solver was Z3 4.15.4 and AnTT
was pinned to `3237c1496bb7`. Each run selects `withdraw` and its four
obligations with the proof cache disabled. Each series has a separate
warm-up followed by 21 measured calls. Times are milliseconds, median / p95.
The p95 is the 20th sorted measurement. Each column is summarized separately.

| Invocation and raw data | Frontend | Verification | Wall | Calls under one second |
| --- | ---: | ---: | ---: | ---: |
| [Standalone Z3](benchmarks/standalone-z3.json) | 29.8 / 60.7 | 13.8 / 34.4 | 47.9 / 93.5 | 21 of 21 |
| [Standalone AnTT and core](benchmarks/standalone-antt.json) | 26.4 / 49.9 | 341.3 / 468.7 | 390.2 / 500.2 | 21 of 21 |
| [Installed Cargo Z3](benchmarks/installed-z3.json) | 223.9 / 621.5 | 16.4 / 35.6 | 242.9 / 649.3 | 21 of 21 |
| [Installed Cargo AnTT and core](benchmarks/installed-antt.json) | 341.1 / 612.7 | 377.4 / 806.4 | 763.4 / 1166.5 | 16 of 21 |

The standalone command used the release binary in the checkout. The
installed binary checked the independent library from [the installation
example](INSTALL.md#use-it-in-a-project). Both binaries had the same digest.
The first Cargo invocation used Z3 and took 3.81 seconds including dependency
compilation. The initial AnTT call reused compiled dependencies and took
0.76 seconds. Installation and these warm-ups are excluded from the table.
The sub-second goal holds at the median here. The installed AnTT path
exceeded one second five times. The next performance investigation should
profile Cargo discovery, bundle validation and proof startup separately.

To reproduce, create the external `account` library as documented, set
`installed` to the absolute path of the installed binary and `account` to
the absolute Cargo manifest path. Run from the checkout after bootstrapping.

```sh
for backend in z3 antt; do
    CARGO_NET_OFFLINE=true python3 -I scripts/bench.py --binary "$installed" \
        --manifest-path "$account" --function withdraw --backend "$backend" --runs 21
    CARGO_NET_OFFLINE=true python3 -I scripts/bench.py \
        --binary "$PWD/target/release/cargo-provably" --backend "$backend" --runs 21
done
```

Review lockfile and source hashes before comparing measurements. The
standalone source path in the raw data identifies the original checkout.
Local paths and compiler-generated metadata can vary.

### Settlement across two packages

The same installed bundle checked [the ledger](../examples/ledger/README.md)
with compiled dependencies available. Each sample proved four obligations
for `payments::withdraw` and six for `Account::settle`. These include the
call precondition, checked state updates and the account invariant. This
selection exercises two of the six functions in the workspace. Its Rust
sources and Cargo manifests are unchanged between `47500fa` and `aeed57a`.

Times are milliseconds, median / p95, after one warm-up and 21 measured
checks per backend. Each invocation required fresh proofs of both functions.

| Installed backend and raw data | Frontend | Verification | Wall | Calls under one second |
| --- | ---: | ---: | ---: | ---: |
| [Z3](benchmarks/ledger-z3.json) | 243.7 / 276.0 | 39.4 / 76.3 | 296.8 / 354.8 | 21 of 21 |
| [AnTT and core](benchmarks/ledger-antt.json) | 303.1 / 368.2 | 656.9 / 935.0 | 966.2 / 1261.5 | 13 of 21 |

Eight AnTT calls exceeded one second. The verification phase accounts for
most of the median latency here. The example changes the number of targets,
contracts and obligations together, so the difference from the withdrawal
benchmark cannot be attributed to dependency discovery alone.

```sh
for backend in z3 antt; do
    CARGO_NET_OFFLINE=true python3 -I scripts/bench.py --binary "$installed" \
        --manifest-path "$PWD/examples/ledger/Cargo.toml" --workspace \
        --function Account::settle --backend "$backend" --runs 21
done
```
