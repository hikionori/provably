# Verification latency and resource use

These are local measurements of the release CLI at
[4b96078](https://github.com/hikionori/provably/commit/4b960781e39bdceab087afae6de1365b1ca6f171).
They describe small standalone programs and one two-library Cargo project.
The [seven-library evaluation](REAL_WORLD_EVALUATION.md) measures a different
workload. Earlier results in [validation](VALIDATION.md) use older builds.

## Comparing the modes

[Samples](../validation/performance/results/samples.tsv) ·
[Per-series results](../validation/performance/results/summary.tsv) ·
[Phase distributions](../validation/performance/results/phases.tsv) ·
[Environment and hashes](../validation/performance/results/environment.json)

The [runner](../validation/performance/README.md) rotates the order of
`strict`, `fast` and `hybrid` across nine repetitions. Each mode occupies
each position three times. The 324 timed invocations exclude 36 warm-ups
and nine separate probes. All commands start a new CLI process. The Linux
x86-64 host used an AMD EPYC 9V74, a four-CPU quota, a 16 GiB memory limit,
Rust `nightly-2026-08-15`, Z3 4.15.4 and AnTT from Rattle
`3237c1496bb7566637d2bacf51c67d8c984d4e56`.
Other validation and build jobs shared the machine during the study.
Use the timings for order of magnitude. Small differences can reflect
contention. With nine observations the nearest-rank p95 is the maximum.

Each cell shows **median / p95 wall milliseconds** and **peak MiB**.
Memory is Linux `wait4` maximum RSS for the largest individual process
seen on a run. It does not sum concurrent tasks. Time includes compiler
capture, proof attempts, replay where requested, and output.

| Workload | Strict | Fast | Hybrid |
| --- | ---: | ---: | ---: |
| Single | 696.2 / 1480.7 · 70.1 | 89.7 / 160.4 · 70.0 | 791.4 / 1297.0 · 70.0 |
| Batch, one worker | 1327.7 / 2227.5 · 84.8 | 533.9 / 727.5 · 84.7 | 1715.8 / 2177.2 · 84.8 |
| Batch, two workers | 1339.3 / 3352.4 · 84.8 | 284.4 / 407.6 · 84.6 | 1765.3 / 2240.7 · 84.7 |
| Induction | 1049.4 / 1346.5 · 77.9 | 200.7 / 787.9 · 77.9 | 1026.8 / 2168.5 · 77.8 |
| Wrong | 1311.0 / 1926.6 · 100.8 | 686.6 / 911.0 · 102.4 | 817.2 / 1005.3 · 102.8 |
| Candidate | 565.1 / 941.4 · 70.8 | 231.7 / 2003.1 · 69.9 | 191.6 / 858.4 · 69.8 |
| Mixed | 2381.6 / 3290.3 · 102.1 | 927.0 / 1274.0 · 102.1 | 1374.7 / 2578.9 · 102.1 |
| Partial | 1537.9 / 4382.2 · 101.9 | 512.8 / 1316.0 · 102.4 | 624.7 / 1154.5 · 101.7 |
| Unsupported | 106.7 / 872.9 · 75.5 | 78.0 / 132.5 · 75.5 | 89.4 / 1377.7 · 75.4 |
| Ledger, disabled | 2170.7 / 2876.4 · 80.5 | 574.0 / 1189.2 · 80.6 | 2085.6 / 3495.0 · 80.4 |
| Ledger, empty | 2434.9 / 3638.6 · 80.4 | 690.9 / 1272.9 · 80.6 | 2124.8 / 3995.3 · 80.5 |
| Ledger, repeat | 2197.5 / 2893.0 · 80.5 | 551.2 / 809.3 · 80.3 | 2271.1 / 2907.2 · 80.5 |

### Coverage and assurance

The runner pins the expected functions, goals, assumptions, dependencies,
verdicts and proof provenance. Counts below are per invocation. Repeated
workloads and modes do not represent additional independent programs.

| Workload | Functions | Goals | Observed in each mode |
| --- | ---: | ---: | --- |
| Single | 1 | 4 | One proof. Three functions explicitly omitted by the selector. |
| Batch, one or two workers | 14 | 88 | 14 proofs |
| Induction | 4 | 43 | Four proofs for three loops and a recursive function |
| Wrong | 2 | 7 | Two compiled counterexamples, one panic and one wrong return |
| Candidate | 2 | 7 | The same edits with replay disabled, two unconfirmed models |
| Mixed | 6 | 22 | Four proofs and both compiled failures |
| Partial | 2 | 7 | Two open specifications with witnesses at a zero denominator |
| Unsupported | 3 | 0 | Two unsupported functions and a blocked caller |
| Ledger | 6 | 30 | Six proofs across the selected libraries |

Fast successes are `SolverVerified`. Strict and hybrid successes are
`KernelChecked` and require fresh AnTT evidence. A hybrid Z3 SAT answer
on a negated goal can prevent a futile proof attempt. UNSAT and inconclusive
screens never grant a proof. All modes require entry feasibility.
A model remains a candidate until replay confirms the violation. See the
[assurance rules](VERIFICATION_MODEL.md#modes-and-proof-provenance).

### Cargo, cache and scheduling

The fast compile probe took 9.36 s including 9.16 s of frontend work
and peaked at 275.8 MiB. With dependencies built, the fast median
fell to 691 ms on an empty proof cache and 551 ms on immediate reuse.
The repeat eliminated all six solver launches. Frontend work still took
491 ms at the median. The one-worker fast batch took 534 ms. Two workers
reduced that to 284 ms. The strict batch used one shared proof project
in both cases and showed no comparable improvement.

The first probe begins with an empty private Cargo build tree. The registry
and OS page cache remain available. The warm ledger trials retain the Cargo
build, with the proof cache disabled, newly empty or immediately reused.
Each repeated fast check reuses six successes. Both kernel modes ignore
the solver cache. The separate probes edit the withdrawal body and its
contract in turn. Each edit invalidates the affected proof and its caller,
leaving four independent cache hits. Restoring the source restores six.
All runs still capture compiler inputs and generate obligations.

## Where the time goes

| Median ms | Single strict | Batch strict | Wrong strict | Wrong hybrid | Ledger fast repeat |
| --- | ---: | ---: | ---: | ---: | ---: |
| `frontend` | 56.390 | 70.805 | 45.818 | 57.510 | 491.131 |
| `rustc_startup` | 0.576 | 0.578 | 0.580 | 0.681 | 1.207 |
| `analysis` | 5.078 | 8.934 | 3.836 | 3.364 | 9.626 |
| `mir_extraction` | 0.662 | 1.238 | 0.815 | 0.675 | 1.447 |
| `contract_extraction` | 0.049 | 0.849 | 0.048 | 0.061 | 0.366 |
| `ir_construction` | 0.025 | 0.725 | 0.083 | 0.093 | 0.186 |
| `symbolic_execution` | 0.056 | 2.687 | 0.112 | 0.180 | 0.536 |
| `vc_generation` | 0.006 | 0.204 | 0.005 | 0.010 | 0.059 |
| `normalization` | 0.007 | 0.173 | 0.012 | 0.011 | 0.046 |
| `z3` | 20.556 | 378.322 | 320.353 | 315.658 | 0.000 |
| `antt_encoding` | 0.064 | 1.085 | 0.081 | 0.000 | 0.000 |
| `antt` | 356.190 | 700.373 | 408.164 | 0.000 | 0.000 |
| `antt_core` | 168.252 | 256.115 | 0.000 | 0.000 | 0.000 |
| `replay` | 0.000 | 0.000 | 468.946 | 600.829 | 0.000 |
| `cache_lookup` | 0.000 | 0.000 | 0.000 | 0.000 | 0.392 |

Durations are inclusive. Work can overlap and subprocesses include
startup and I/O. Never add the medians to recover wall time. The driver
records time from its compiler entry to the configuration callback as
`rustc_startup`. Expansion, analysis, MIR extraction, serialization and
decoding have separate timers. The CLI records contract extraction,
initial symbolic IR construction, execution, condition emission and
normalization. A zero microsecond value can indicate a sub-microsecond
operation. The corresponding counts distinguish skipped phases.

### Proof export and admission

Median milliseconds per export and per separate file run.

| Function | Goals | CLI wall | Project | Core | Serialization | File elaboration | File admission |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `withdraw` | 4 | 723.585 | 439.733 | 163.866 | 1.470 | 5.747 | 1.976 |
| `twice` | 15 | 705.966 | 453.071 | 172.498 | 2.610 | 51.316 | 14.080 |
| `residue` | 22 | 968.528 | 599.030 | 205.915 | 3.322 | 51.962 | 14.102 |

[Export samples](../validation/performance/export-results/exports.tsv) ·
[Summary](../validation/performance/export-results/summary.tsv) ·
[Input hashes](../validation/performance/export-results/sha256.json)

Six measured rounds follow one warm-up. Project time covers the entire
AnTT project subprocess including initial checking. Core time is the
separate whole-module recheck. Serialization writes the binding, problem,
source, proof modules and index. The last two columns sum declaration
timers from `antt report src/Lib.antt` in a second empty project with
identical generated source, excluding imports. That separate measurement
cannot grant verification credit and is outside the CLI duration.

## Engineering decision

Keep **strict as the default**. The four-goal helper had a median of
696 ms in strict mode, 90 ms in fast mode and 791 ms in hybrid mode.
Even this small strict check exceeded a second in the tail. The AnTT
project and core subprocesses were much more expensive than normalizing
or emitting obligations.

Use **hybrid as an option for finding failures**. On the two wrong
functions it skipped AnTT and reduced the median from 1,311 to 817 ms.
For a mixture of good and bad bodies the median fell from 2,382 to
1,375 ms, with one AnTT project instead of two. Screening did not add
proofs or compiled counterexamples on this matrix. It increased the
one-worker valid batch median from 1,328 to 1,716 ms. A faster response
on some negative cases does not justify screening every proof by default.
Use **fast** when a solver-only answer is acceptable.

Keep fresh project isolation. A project can batch up to 48 independent,
ready functions. A rejected batch supplies no proof credit. Each accepted
declaration still requires core rechecking. Earlier [embedding experiments](ANTT.md)
found similar statement hashes across batch sizes and little time in
process startup relative to checking. A persistent worker needs a tested
reset protocol for caches, options, names and proof state. The inspected
session API does not export the required checked modules. Neither change
is justified by these measurements.

The [solver process comparison](../validation/performance/solver_calls.py)
intercepted both builds on a signed remainder failure. With unchanged
22 obligations and the same replayed panic at `i8::MIN % -1`, the
candidate took six Z3 processes and 30 satisfiability queries, down from
seven and 31. Both requested three values. An earlier model request had
repeated a prefix already checked as satisfiable. The new request still
has to return SAT. A distinct query for a unique expected return retains
its own probe. This experiment measures calls, not latency.

## Installation and first use

A separate offline install at `4090f31` took 639.09 s with fresh build
outputs, a preinstalled Rust toolchain and local dependency sources.
The largest reported child used 5,459,840 KiB. Doctor took 0.66 s and
the first verification in a new consumer took 6.66 s. The deliberately
broken version produced a failing replay in 6.59 s and the repaired
version passed in 1.35 s. These are single observations. Network setup,
human review and writing a specification are outside the measurements.
For the exact candidate rebuild see [implementation status](IMPLEMENTATION_STATUS.md#clean-candidate-checks).

## Reproduce

Follow the [prerequisites and workload definitions](../validation/performance/README.md).
Use a fresh output directory outside the tree. Run the following from the
repository root after the locked release build and doctor check.

```sh
out=$(mktemp -d)
export CARGO_NET_OFFLINE=true
python3 -IB validation/performance/run.py --runs 9 --out "$out/modes"
python3 -IB validation/performance/run.py --check "$out/modes"
python3 -IB validation/performance/exports.py --runs 6 --out "$out/export"
python3 -IB validation/performance/run.py --check validation/performance/results
```

For a less noisy latency comparison, use an otherwise idle host and
at least 21 rounds. Report a changed tool digest or failed workload
separately from the timing distribution.
