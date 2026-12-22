# Independent check of mathematical proofs and replay

I found no incorrectly accepted contract or mismatched replay. The
only backend disagreement was a valid comparison with eight nested tests.
AnTT left it open without a model. Z3 proved it. Changing just the final
branch made both backends reproduce the error at the last input.

This is a finite internal review of the changes from `9091d60` through
`f8a3b69`. I inspected the normalization pass, trace generation, AnTT
encoding, range lemmas, refusal handling, evidence and replay. I used a
private snapshot of the debug CLI while other CLI work was in progress.
The executable SHA-256 was
`f41969ba3e7c11dbd947390b87083a21bfa0e670d165b0da3647a93290e2f8d8`.
The tests use the documented `--backend` interface. The pinned compiler
was `nightly-2026-08-15`, with Z3 4.15.4 and AnTT at the project pin.

## Reproduce

From the repository root, with the pinned tools and current CLI built,
run the following. Python 3.10 or later suffices. The script uses only
the standard library, creates a temporary directory, compiles its own
safe Rust cases and runs checks sequentially with one worker and no cache.

```sh
export CARGO_NET_OFFLINE=true
export PROVABLY_ROOT="$PWD"
target/debug/cargo-provably doctor
python3 -I validation/review/proofs/run.py "$PWD/target/debug/cargo-provably"
```

To inspect the two fallback cases separately, run this from the same
directory. Replace the two case names to isolate other examples.

```sh
python3 -I - <<'PY'
from pathlib import Path
import runpy, subprocess, tempfile
cases = runpy.run_path("validation/review/proofs/run.py")["cases"]
with tempfile.TemporaryDirectory() as tmp:
    for name in ("fallback_ok", "fallback_bad"):
        file = Path(tmp) / (name + ".rs")
        file.write_text(cases[name].source)
        for backend in ("antt", "z3"):
            subprocess.run(["target/debug/cargo-provably", "check", str(file),
                            "--backend", backend, "--no-cache", "-j", "1"])
PY
```

## Results

| Backend | Functions | Proven | Disproven | Unknown | Replayed witnesses | Optional unique outputs checked |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| AnTT | 58 | 23 | 28 | 7 | 28 | 21 |
| Z3 | 58 | 24 | 28 | 6 | 28 | 21 |

Two additional controls produced `Blocked` for contradictory entry
conditions and `Unsupported` for an ill-typed operand in a dead branch.
Neither enters the counts above.

* I enumerated every assignment in each fixture's stated integer box and
  both Boolean values. A separate Rust harness ran 4,460 calls with
  overflow checks and caught panics. Each backend emitted the same 183
  goals and identical traces. The independent interpreter compared 112,201
  pairs of original and normalized entry predicates, facts and claims per
  backend, including facts on inactive paths. Every pair agreed.
* The totalized entry predicates held on 4,288 calls. Among them, 32
  panicked, 274 returned a wrong value, 42 had an undefined clause and
  3,940 satisfied the expected checks. Seven of the undefined cases were
  partial entry clauses. Their totalized value alone could have admitted
  them. Their separate guards failed. All six functions with undefined
  clauses stayed open on both backends.
* At each admitted assignment the failed goal set agreed with the
  independent expectations about whether a failure occurred. Active
  return expressions yielded exactly the compiled output on normal
  returns and no return on panics. Open goal indices, labels, spans,
  replay arguments, outcomes and any proposed unique result matched.
* I exported `nested0`, `constant0` and `mixed` separately. The stored
  problems matched their normalized traces. The dynamic choice used seven
  splits for each of four return paths. Its literal-table counterpart
  retained the compact indicator form. The product's recorded local
  lemmas matched the proof source. All three passed formula recheck and
  fresh source comparison. A changed Rust body at the same path blocked
  each source comparison.

## Specific checks

| Control | Observation |
| --- | --- |
| Signed and natural subtraction | Opposite differences divide to −1 when signed and nonzero. An unsigned-only signature truncates the first difference to zero for x < y. The natural and mathematical variants, changed quotient factors, changed dividends and negative remainder controls all behaved as specified. |
| Definedness | Zero multiplication, self-subtraction and identical conditional arms retained required divisor checks. The guarded variants passed. An early existential witness left a later undefined instance open. Arithmetic in a Rust body still had to execute safely. |
| Intervals and choices | A hole at 3, a gap near the i128 maximum and a change of variable all stayed observable. Mutating each leaf of a nested equality test failed. The last cell of a 4 by 4 selector grid remained reachable. |
| Limits | In isolation, `fallback_bad` returned 4 where the contract required −4. The eight-test `fallback_ok` exceeded the seven-split budget and remained open only on AnTT. |
| Signed products | In isolation, (3, −43) and (−8, −16) caused the unique low and high i8 product overflows. Squaring the difference at (6, −6) also panicked. Tightening the respective domains produced proofs. The i128 minimum times −1 panicked in the wide-product control. |
| Refusals | The false polynomial at (0, −1) returned −1 instead of 1. The partial entry predicate at (0, 0) had an unconfirmed model. Both results reproduced in isolation. |

## Trust and limitations

The executor emits guards before normalization. The arithmetic identities
rely on total logic, including quotient zero and remainder equal to the
dividend for divisor zero. Splitting relies on structural test equality,
complementary guards and coverage of the specialized conclusions. For a
signed pair representing p − n, the truncated differences in each order
preserve its value. Their bounds and the bounds on their products occur
as local proof obligations. The original lower and upper inequalities
remain in the declaration.

Refusal classification affects which failures get a retry or a candidate
witness. A refusal supplies no successful evidence. Success in AnTT
requires a fresh accepted project and core recheck. Replay re-evaluates
the entry and exit guards for the observed Rust result. The checks still
trust the Rust toolchain, extraction, specification interpretation, the
translation of formulas, the pinned proof kernels and native naturals.
Z3 supplies entry feasibility and candidate models in both modes.

The fixtures are scalar, deterministic and finite. The same pinned Rust
compiler builds the independent execution harness. The evaluator checks
trace semantics and return associations but does not reconstruct all MIR
edges or type-check AnTT independently. I did not test other targets,
mutable aggregates, dependency summaries, forged tool reports or tool
faults. These results cannot establish general translation soundness.
