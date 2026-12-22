# Scalar translation correspondence

This study tests whether concrete executions of small, annotated Rust functions have the expected safety and contract obligations. It compares whole execution tables with the public CLI's trace, before and after mathematical normalization. The checker uses the Python standard library, two native executions per input and no production expression evaluator.

## Reproduce

Use Python 3.11 or later and the repository's pinned nightly on Linux x86-64. First follow the [build instructions](../../../README.md) to install the compiler adapter, Z3 and AnTT. Run from the repository root with trusted tools and fixtures. These commands execute Rust, including the CLI's counterexample replay.

```sh
cargo build --workspace --release --locked --offline
python3 -I -B validation/correspondence/scalar/test_reference.py
python3 -I -B validation/correspondence/scalar/run.py --check-results
```

The unit tests need only Python. The study prepends `target/release` to PATH, reads the compiler pin from `rust-toolchain.toml`, sets Cargo offline and uses a temporary directory for native executables. Run without flags to check both backends without comparing the saved tables. Use `--backend z3` or `--backend antt` for a single backend. Use `--write-results` to regenerate both tables deliberately.

Inspect one of the most demanding cases directly with the release CLI on PATH.

```sh
export PATH="$PWD/target/release:$PATH"
cargo provably check validation/correspondence/scalar/originals.rs \
  --function residue --trace --format json --backend antt --no-cache
cargo provably check validation/correspondence/scalar/mutants.rs \
  --function residue --trace --format json --backend z3 --no-cache
```

The second command should exit 1. The mutation changes the exceptional divisor from −1 to −2. At `(-128, -1)`, the checked Rust remainder panics even though the mathematical remainder is zero.

## Observed results

[Function totals](summary.tsv) and [source locations for each obligation](obligations.tsv) count each fixture once. Both backends must emit the same trace, have the expected status, and report precisely the goals for which a typed input satisfies all facts and falsifies the claim. For replayed failures, the independent table must confirm the selected model, panic or exact return value. A different valid witness may be selected on another run.

| Suite | Typed input tuples | Admitted | Obligations | Active at least once | Both backend results |
| --- | ---: | ---: | ---: | ---: | --- |
| [Originals](originals.rs) | 134,408 | 133,691 | 88 | 87 | 14 Proven |
| [Single-line mutations](mutants.rs) | 134,408 | 133,693 | 88 | 88 | 14 Disproven |
| [Partial contracts](partial.rs) | 512 | 25 | 7 | 7 | 2 Unknown |
| [Rejection controls](unsupported.rs) | — | — | 0 | 0 | 2 Unsupported, 1 Blocked |

* All **55 normal return paths** were reached under their contracts. The one inactive obligation is the panic edge in the original `checked`. Its entry condition requires `n < 32` and the assertion checks that same bound. The mutant tightens the assertion and panics at 31.
* The 269,328 source/input pairs include 1,306 panics outside the admitted domain. Admitted mutations cause six panics and 65,699 wrong returns. The two undefined contracts each have one failed definedness obligation at `d = 0`. Neither produces a confirmed Rust violation.
* Across 267,016 observed branch decisions and 1,590,164 active input/goal pairs, the study found no mismatches. Normalization changed 407 of the 1,041 precondition, fact and claim occurrences. The signed remainder identity in `residue` previously produced an AnTT simplifier error in both fixtures. With the normalized identity both the proof and the panic replay succeed.
* The rejection controls check an unavailable wrapping method, two unconstrained masks and floating point. They must stop before proof. No execution or formula correspondence is claimed for these rejections.

## How the checks work

1. [Native execution](native.py) compiles the annotated fixture against the release marker library with overflow checks and panic unwinding. A second copy logs source line numbers and branch operands for the fixture's `if`, `match`, short circuits and `assert!`. Both copies must return the same value or both panic on every tuple. Input enumeration spans every `bool`, `i8` and `u8` value in each signature, including all 65,536 pairs for each two-byte function.
2. [The contract interpreter](spec.py) reads the fixture text separately. It checks types, applies the signature's signedness rule, keeps by-value arguments at entry values and computes mathematical quotients using exact fractions. Skipped expressions impose no divisor requirement. A partial entry clause cannot justify its own guard. The two partial examples separate undefined entry and exit expressions from ordinary postcondition failures.
3. [The MIR interpreter](mir.py) executes the captured instructions with machine casts, signed switch bits, wrapped arithmetic plus flags, assertions and explicit panic edges. Its concrete result and sequence of branch observations must match native Rust, including on excluded inputs. A separate graph walk visits every acyclic successor and inventories checks at block prefixes, preserving different paths through a join. The compiler's zero-divisor assertion covers the divisor check. Signed division also needs the overflow assertion and an operation guard.
4. [The comparison](compare.py) pairs that inventory with every reported path, location, goal kind and return range. For each input it checks the entry predicates and reconstructs which goals must activate from the execution and contracts. Each active claim must agree with the expected check or postcondition. A failed guard suppresses later proof obligations. Each admitted normal exit must give the exact symbolic return value. One additional IR probe just outside each end of each integer input range tests exclusion.
5. [The IR interpreter](../logic.py) type-checks the serialized expressions and uses arbitrary-precision integers. Total logical division by zero gives zero and the corresponding remainder is the dividend. Definedness is checked separately. Every raw predicate and its normalized counterpart are compared on every typed tuple, even on inactive paths. Repeated expression pairs are evaluated once per tuple. The study requires actual rewrites in `route`, `wide` and `residue`.
6. [Fifteen negative controls](controls.py) alter in-memory trace copies and require rejection for the expected reason. Examples include removing an entire early exit, removing the unreachable panic goal, masking an underflow, changing a branch operand while preserving the returned value, and changing only the normalized claim of an inactive goal.

The [report checks](../reports.py) also bind each verdict to its source, entry clauses, dependencies and proof mode. For each replay, the study checks the model labels and literals, the first open goal and its location, the observed outcome and the CLI's `z3_unique_result`. It enumerates Boolean, byte and `u16` returns against the parsed postconditions. For `wide`, the equality fixes the only possible result to `u128::MAX - n`. The panic inputs in `magnitude` and `rescale` have no satisfying `i8` result, so the field must be absent. The CLI allows the field to be omitted if a solver query is inconclusive. This study requires a definite answer for the fixtures with a unique result.

The `suite` column identifies the Rust file. Goal numbers and block numbers are zero-based. `source_line` is the annotation or operation line, and `mir_span` uses one-based line.column pairs. A slash-separated path ends at the goal's block. `entry` denotes a guard preceding the body. `active_inputs` counts tuples satisfying every fact, and `false_inputs` counts the subset failing the claim. The summary counts each occurrence of a repeated predicate, including copies of facts at later goals.

## Limits

The source parser and logging pass accept the specific formatting and syntax of these fixtures. The checker assumes acyclic scalar bodies with distinct switch targets, copyable values, no arbitrary calls, and at most one variable divisor per partial clause. The only aggregate it needs is a checked arithmetic pair. Wider intermediates and returns are exercised with small input types. General wide input domains, aliases, calls, induction, compiler correctness, backend code generation and other target configurations are outside this study. Both native runs and the captured MIR share the pinned compiler. Finite agreement leaves other programs and correlated compiler errors open.
