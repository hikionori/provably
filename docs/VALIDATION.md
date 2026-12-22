# Verification corpus and adversarial review

The corpus tests the connection between the program and the generated theorem.
A theorem prover cannot tell whether the verifier encoded the intended Rust
program. The independent check here executes Rust with overflow checks and
tests the contracts on its concrete results. This is an internal engineering
review. No external audit has taken place.

## Reproduce

Use the pinned toolchain and build the compiler adapter as described in the
repository README. The solver test expects Z3 on PATH or at the path in
`Z3`. Use trusted inputs because the tests compile and execute programs.

```sh
cargo test --locked -p cargo-provably --test corpus
cargo test --locked -p cargo-provably --test corpus -- --include-ignored
cargo build --locked --release -p cargo-provably
python3 scripts/bench.py --backend z3
python3 scripts/bench.py --backend antt
```

The first test needs rustc, without any proof backend. The ignored tests
exercise the real CLI. The performance script requires an already-built
verifier. Both the measured and warm-up calls request fresh verification.
AnTT must be installed for its run.

To explore a group, run the verifier on a source file, for example
`cargo provably check samples/corpus/signed.rs --backend z3`.

## What the tests count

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
first panic or violation. The solver test also requires exactly one result for
each name. Every original must be proven and every mutant must have a model
that a second compilation reproduces. An unknown result with a candidate
remains unknown in the verifier. The test harness checks that witness
separately.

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

## Interpreting performance

The benchmark measures a single selected function in an already-built CLI.
It reports the raw microsecond samples, median and nearest-rank 95th
percentile, with the warm-up separately. Wall time includes process startup,
compiler work and reporting. Frontend and verification intervals come from
the CLI's timing instrumentation. The executable and input digests identify
the measured artifacts. Always report the host, tool versions and selected
backend alongside timings. No timing forms a correctness guarantee.
