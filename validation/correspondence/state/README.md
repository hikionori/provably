# Calls, state and induction

This is a finite translation check for the annotated programs in
[cases.rs](cases.rs) and [rejected.rs](rejected.rs). It compares compiled
Rust, a hand-written reference, concrete execution of the extracted bodies,
the emitted mathematical expressions, and two uncached CLI verdicts. A
failing program is an expected test input. The study itself fails on a
discrepancy.

## Run

Use the repository root, Python 3.10 or newer, the pinned nightly, the
release workspace build, the compiler adapter, Z3 and AnTT from the
[repository setup](../../../README.md). The check needs no additional
packages or downloads. It compiles and executes local fixtures and lets the
CLI replay eligible scalar witnesses.

```sh
d=validation/correspondence/state
python3 -I -B "$d/test_state.py" -v
out="$(mktemp)"
python3 -I -B "$d/study.py" --output "$out"
cmp "$out" "$d/results.json"
```

The default runs both backends and requires identical traces. Use
`--backend z3` or `--backend antt` for one backend. Omitting `--output`
prints compact JSON. Each verifier invocation uses
`target/release/cargo-provably check FILE --trace --format json --backend BACKEND --no-cache`
with the local release directory first on PATH and Cargo offline. Both files
have expected exit code 2 because one includes a blocked dependency and the
other an unsupported loop. The runner checks each individual result.

## Evidence

[results.json](results.json) records 25 concrete function instances including
four generic specializations. Each backend reported 15 Proven, 2 Disproven,
6 Unknown, 1 Blocked and 1 Unsupported. The 23 instances reaching proof
produced 118 obligations on 62 distinct per-function block paths, including
prefixes for intermediate checks, and 28 return records. Normalization
changed a claim or fact in 95 obligations. Both representations agreed
with the reference on 1,115,240 assignments to live variables. The two
backends left the same 14 goals open. The report gives their zero-based
indices under `open`.

The runner executed 133,236 input tuples in compiled Rust, including inputs
excluded by the contracts. Of 133,228 admitted tuples, 29 produced a panic
or an incorrect observation. Each affected function has a concrete example
in the JSON, including the blocked and unsupported controls. Separately,
133,228 tuples had a body trace for independent MIR execution. This second
count excludes the four inputs each for `two` and `direct`, irrespective of
admission. The compiled observations and identical MIR bodies are shared
between backends. Counts do not double when the study runs both.

| Fixtures | Property and control |
| --- | --- |
| `permit`, `chain`, `bad_call`, `bad_result` | Two distinct call sites substitute the first result into the second guard and argument. One fault panics at the second call, the other returns the wrong value. Both require confirmed replay. |
| `replace`, `route`, `misroute`, `captured` | A selected lender is reborrowed across a call. The opposite choice breaks the frame or snapshot. The array loan keeps its original element after the index changes. |
| `flip`, `twice` | Two real flips restore the initial value. The callee promises only a snapshot. Enumerating the independent poststates exposes two open goals in the caller even though both concrete executions succeed. |
| `mark`, `bad_start`, `bad_step` | All initial flags and byte counts exercise zero to 255 iterations. The faults invalidate initiation and one of two preservation paths respectively. A later iteration can repair the final state. |
| `clear`, `flush`, `skip`, `direct` | All four sets over Boolean keys exercise a library clear through a verified helper. Skipping the call breaks preservation. The direct clear through a temporary loan must be rejected. |
| `lesser`, `byte`, `signed` | All 65,536 ordered pairs for each of u8 and i8 check concrete type substitution. The wrappers place 250 and −5 in opposite argument positions. |
| `end`, `one`, `two` | Returning the final element meets the first-element contract at length one and fails at length two. The latter instance blocks its caller. |

## How it checks

* [exercise.rs](exercise.rs) includes the original annotated files and links
  the release marker crate. Rustc uses overflow checks and panic unwinding.
  The harness reports the return value or panic and mutable scalar leaves.
  [reference.py](reference.py) independently specifies the inputs, intended
  effects, observed call sequence and promised postconditions.
* [mir.py](mir.py) executes the serialized bodies on concrete cells. It
  follows actual call targets, tracks lender identity even when values
  coincide, and checks state at each visited loop header. It records paths
  through calls, panic sites, exits and both edges back to a loop header.
  Each expected goal path must occur as a concrete path or prefix. Every
  recorded complete segment must be covered.
* [rules.py](rules.py) declares the expected obligations and their scopes
  independently of the trace. [tracecheck.py](tracecheck.py) checks the
  layout, roles, paths, source spans and exact return coverage. It binds
  actual call results, mutable poststates and final header values to the
  return expressions. It also evaluates every precondition, individual fact,
  claim, scalar result and mutable output with the independent
  [expression evaluator](../logic.py). Both proof representations must match
  the same expected meanings even on inactive branches.
* The live-variable product includes all machine values plus one integer
  immediately outside each machine bound. It includes arbitrary call results,
  poststates and loop-header values independently of reachability. Overwritten
  loop temporaries can occur only in their own isolated range facts. Those
  facts are checked separately over the full byte domain and both adjacent
  integers. The one infeasible panic path in `permit` is excluded by its
  precondition. Every other goal must have at least one active valuation.
* [study.py](study.py) and the shared [report checks](../reports.py) verify
  coverage, source declarations and clauses, dependencies, proof mode,
  assurance level, provenance and verdicts. For these fixtures the reported
  model must extend to a failure of the first open goal, including when
  two branches share a source span. Both confirmed replays must match the
  reference inputs, compiled observation and unique permitted Boolean
  output. A model for an abstract obligation
  can describe an unreachable loop state. For example, a skipped clear may
  have an abstract nonempty set at the cut even when the entry set was empty.
  The independent concrete witness uses a nonempty input.
  [test_state.py](test_state.py) retains 15 original fault tests, including
  a missing instance, dropped precondition, changed normalized fact,
  duplicated back edge, stale loan and incorrect verdict. Six further tests
  check evidence labels, printed contracts, source locations, goal labels,
  model attribution and replay values on copies of real reports.

## Limits

The interpreter covers only these constructs on the pinned 64-bit Linux
target. The rules intentionally pin block numbering, temporary layout and
goal order. Compiler or schema changes require review. Exhaustion covers
the declared finite domains and specified fringe checks. It gives no
general theorem over arbitrary integers, generic type parameters, external
calls, heap layouts or Rust programs. The harness observes public outputs
and mutable state. Intermediate calls and header values come from the
independent body interpreter and reference, without instrumenting the
compiled functions. Rustc, the host standard library and tools remain
trusted. This check stops at the serialized normalized problem and CLI
results. It does not independently decode backend proof artifacts.
