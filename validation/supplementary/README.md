# Supplementary Rust conformance checks

Run the 13 supplementary studies in the [original scorecard](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/evidence/scope.json)
and the separate seven-subject blind replication against a new release build.
The scripts use the original contracts, edited bodies, input generators and
independent oracles. The historical comparison is against implementation
`9091d60e028cd510697bdc1bfba784790955d727`. The two main generated cohorts
are accounted for separately in [Soundness evidence](../../docs/SOUNDNESS_AUDIT.md).

## Run from the new checkout

Use x86-64 Linux, Python 3.12, the pinned Rust nightly and a working local
release build of the tools and marker library. Obtain the frozen checkout as
described in [the original reproduction instructions](../../docs/SOUNDNESS_AUDIT.md).
Use its [i686 setup](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/platform/README.md)
to prepare QEMU, the target standard library and the 32-bit sysroot.
Keep that sysroot in place. The example assumes it lives at `$HOME/provably-i686`.

```bash
cargo build --workspace --locked --release
python3 -IB validation/supplementary/test_supplementary.py
source "$HOME/provably-i686/env.sh"
work=$(mktemp -d)
python3 -IB validation/supplementary/run.py \
  --audit-root ../provably-baseline/audit --subject "$PWD" --output "$work/run"
cat "$work/run/summary.json"
```

The comparison requires the frozen `audit/` directory from
`c8b3c4c3c678ba3c37c8094f2a10512e81115521`. It checks the SHA-256 of the
sorted manifest of 103 input files before and after the run. [frozen.py](frozen.py)
lists the directories and the pin. The runner uses a fresh output directory,
offline Cargo and private temporary workspaces. A temporary Cargo wrapper
directs only `cargo provably` to the absolute release CLI in `--subject`.
It passes ordinary Cargo operations through to the original Cargo executable.
The premises script writes next to its source, so it runs from a byte-for-byte
copy. No frozen script needs a changed expectation or an ignored exit code.

Keep the subject build fixed during the run. The summary records CLI, adapter,
library and proof tool hashes, compiler versions, doctor output and the QEMU
probe. A failed study, missing target, changed pin or changed binary makes the
command fail. See `studies.<name>.error` and `logs/<name>.txt` for failures.
A successful run sets the top-level `passed` field to `true` after checking
the totals in `evidence_totals`.

[capture.py](capture.py) preserves the 194 JSON invocations, including
isolated checks, under `receipts/<study>/`. Each record contains the
arguments, working directory, CLI path, exit status, input hashes before
and after the check, and hashes of the original stdout and stderr. The
checker reconciles the output with each study's saved reports. For
recurrences and pointer widths, the original scripts retained only tables.
The checker now joins those tables to the captured reports by variant or
target, function and backend. It compares the replay arguments as well as
the model, observed result and required value.

Strict AnTT proofs require `KernelChecked` and fast Z3 proofs require
`SolverVerified`. A disproof requires `ConcreteCounterexample`. An
unconfirmed input must remain `Unknown` with `UnconfirmedCandidate`.
The checker also verifies entry assumptions, paired contracts, open goal
indices and the requested incremental proof exports.

## What the regression requires

[compare.py](compare.py) matches each row by study-specific keys and compares
native measurements, including first failures and final state. It rejects lost,
extra, duplicate and substituted cases. The original scorecard code recounts
the fresh tables. Counts below describe each study independently. They include
overlapping programs, targets, builds or inputs and must stay out of the main
cohort totals.

| Study | Scope | Native calls checked |
| --- | --- | ---: |
| Arithmetic | 248 original and edited pairs, including 93 panic cases | 15,552,906 |
| Composition | 53 functions across seven builds | 1,112 |
| Formulas | 33 pairs | 3,116,090 |
| Frontend | 60 pairs across seven lowering groups | 427,108 |
| Generics | 38 rows across nine builds, including indirect calls | 12,885,394,238 top-level |
| Incremental | Eight source stages, warm and cold caches and proof binding | 4,048 |
| Ownership | 37 pairs and three helpers | 6,308,798 |
| Parametric | 84 rows across 16 builds | 1,093,816 |
| Pointers | Nine pairs on x86-64 and emulated i686 | 70 on each target |
| Premises | 12 subjects, including two empty domains | 18 |
| Recurrences | Eight originals, eight edits and eight altered clauses | 696 plus 1,041 modeled transitions |
| Selection | 34 Cargo selections, 148 measured function and build combinations | 37,444 including dependencies |
| Sequences | 18 pairs | 2,058,974 |
| Blind replication | Seven relabeled subjects and one dependency | 197,692 plus 256 helper calls |

Both backends must retain every prior proof and disproof. For AnTT, all **25**
formerly open controls proved by the original Z3 run must now be `Proven`.
These comprise 11 arithmetic controls, five formulas, two frontend cases,
four target-specific pointer cases and three blind subjects. All **nine**
historical AnTT internal errors must yield the appropriate outcome.

| Original negative controls | Required AnTT verdict |
| --- | --- |
| `div_or_bad`, `roundtrip_bad`, blind cases 3 and 4 | `Disproven` with independently confirmed replay |
| `point_array_wrong`, `store_wrong`, `keep_alt`, blind cases 6 and 7 | `Unknown` with a candidate that independently reproduces a state or result violation |

An internal error, loss of a required witness, or proof of an observed
violation fails the run. All other statuses must retain their frozen values.
The checker uses the original Z3 rows to identify historical changes, then
validates each fresh backend separately. The new Z3 verdicts never determine
the mathematical oracle.

## Reading open results and witnesses

The required pairing yields **734** checked disproof replays across engines
and studies. These include repeat subjects. Arithmetic, frontend, recurrence
and composition scripts already compare replays against independent results.
[witnesses.py](witnesses.py) checks the remaining scalar disproofs using
unchanged Rust sources, the frozen mathematical oracles, native tables or
simple independent expected values.

The runner also checks **140** solver inputs for `Unknown` verdicts in compiled
Rust. These witnesses keep their original CLI status. They include 14 direct
checks of mutable state or return values across the five cases above and two
related byte-array reductions. [candidates.py](candidates.py) adds 92 comparisons
of reference and edited functions using the same input and the contract's
observable fields, plus 34 checks of concrete generic and method calls. Rust
infers argument types from each original signature. A model may specify a string
length or just the first 16 elements of a longer vector. In those cases the
driver supplies ASCII contents or zeros for the unread suffix while preserving
the full length. Larger models that would require more than 1,048,576 elements
fail explicitly. The generated `witnesses.rs` files show each invocation. These
extra calls and the isolated reruns of frontend, ownership and sequence cases
add no native coverage to the table.

Cargo studies have no automatic CLI replay. The pointer check requires each of
26 inputs to fail on its specific target, 14 on x86-64 and 12 on emulated i686.
Incremental tests check 16 candidates against the matching compiled stage.
Selection checks 26 candidates, including dependencies, against recorded
native ranges. The selection study keeps its original human-readable
commands. The checker validates the mode and provenance added to all 126
verdict lines. It derives the expected guidance and omitted counts from
the original verdicts, clauses and coverage totals. It checks every line
of the resulting transcript, including the separate solver trust warning.
Only independently confirmed candidate values and the consistent hexadecimal
workspace identifier on the deliberately unselected `board::forward`
dependency may vary.

`unknown_reasons` also identifies logical failures that leave the concrete
return value correct. The recurrence oracle checks the failing invariant or
ranking edge. The premises check requires the false hint's violating input.
The composition check separately validates unmet helper requirements and
the weak helper contract, which allows more than one result even though
`same` always returns the intended value. Two inherited method requirements
exclude a permitted input after an edit. Each such input must match the
specific contract change. Both infeasible domains require `Blocked` with
`PV0006`, a contradiction diagnostic and no counterexample. Unsupported
projections and callers blocked by other dependencies stay visible.

These checks exercise finite domains, some sampled. i686 runs under emulation.
The replay and comparison code adds no proof of compiler translation, obligation
completeness, or correctness outside the measured programs and configurations.
