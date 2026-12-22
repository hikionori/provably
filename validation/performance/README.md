# Compare CLI verification modes

This Linux x86-64 study measures the release CLI directly. Each workload runs
with `--mode strict`, `--mode fast` and `--mode hybrid`. A CLI that only
supports `--backend` fails preflight. All inputs are local. The verifier
compiles the fixtures and runs the standalone replay code, so use a trusted
checkout and toolchain.

## Run from the repository root

Use Python 3.11 or later with its standard library. Follow the
[installation guide](../../docs/INSTALL.md) to bootstrap the pinned tools and
populate Cargo's local dependency cache. Build and test before timing.

```sh
cargo build --release --workspace --locked --offline
target/release/cargo-provably doctor
python3 -I -B validation/performance/test_study.py -v

out="$(mktemp -d)"
CARGO_NET_OFFLINE=true python3 -I -B validation/performance/run.py \
    --runs 21 --out "$out/study"
python3 -I -B validation/performance/run.py --check "$out/study"
```

Use a new output directory. `--runs 1` exercises the complete matrix as a
smoke test. Add `--save-reports` to retain full CLI JSON in invocation order,
starting at `reports/0000.json`. Failures preserve the offending stdout and
stderr and stop the study. A failed run cannot produce a shorter series of
apparently successful measurements.

## Workloads and checks

| Case | Functions | Goals | Expected result per invocation |
| --- | ---: | ---: | --- |
| [single](../../samples/valid.rs) | 1 | 4 | Prove `withdraw`. Three other functions remain explicitly omitted. |
| [batch](../correspondence/scalar/originals.rs) | 14 | 88 | Prove all independent functions. Repeat with two verification workers. |
| [induction](../../samples/induction.rs) | 4 | 43 | Prove three loops and a recursive function. |
| [wrong](../../samples/invalid.rs) | 2 | 7 | Replay a panic at `u64::MAX` and a wrong return. |
| candidate | 2 | 7 | Same file with `--no-replay`. Require two unconfirmed models. |
| mixed | 6 | 22 | Concatenate the unmodified valid and invalid samples in temporary storage. Require four proofs and both replays. |
| [partial](../correspondence/scalar/partial.rs) | 2 | 7 | Require unconfirmed models at `d = 0` for undefined entry and exit expressions. |
| [unsupported](../correspondence/scalar/unsupported.rs) | 3 | 0 | Reject two unsupported functions and block an unverified call. |
| [ledger](../../examples/ledger) | 6 | 30 | Prove both Cargo libraries, including all edges from `settle` and `try_reserve`. Compare disabled, empty and repeated caches. |

[cases.py](cases.py) fixes the exact names, goal counts, dependencies,
status and evidence required from every row. The study compares specifications
and assumptions across modes and rounds, checks the reported compiler target
and function coverage, verifies exit codes and checks the concrete witnesses.
It rejects a solver proof presented as a kernel proof, any fast-mode AnTT call,
any strict or hybrid success without an AnTT core call and any unexpected
cache hit or miss. Each hybrid screen must account for every generated goal.
Several independent proofs can share one core call. The ledger needs at
least two core checks in each kernel mode because callers depend on proofs
from the first group.
Process counts are reported by the CLI, so these checks complement the
verifier's tests and cannot independently authenticate a certificate.

Every compiler target needs a recorded `rustc_startup` and `mir_extraction`
event with no `missing_driver_timing` events. The number of `vc_generation`
events must equal the goal count, including on a cache hit. The unsupported
controls emit no goals. A nonempty count can have a zero duration when the
total is below one microsecond.

## What a sample measures

- The harness launches `target/release/cargo-provably check` with
  `--format json --timings --coverage --timeout-ms 30000` and an explicit
  mode and job count. A single verification worker is used except for the
  second batch series. Standalone runs use `--no-cache`. Ledger runs select
  `--workspace --locked` on a private copy with its path dependency set to
  the checkout. Cargo runs offline with one build job and incremental
  compilation disabled. Both Cargo's target and intermediate build directories
  point into the temporary workspace.
- The first `compile` probe starts with an empty temporary Cargo target
  directory. Its elapsed time includes the first dependency build and the
  complete verification. Subsequent calls reuse compiled dependencies and
  still require a fresh compiler capture of the selected targets. Bootstrap,
  release compilation, probes, one warm-up per series and Python processing
  are excluded from the reported distributions.
- On each measured ledger pair, `empty` uses a fresh private
  `XDG_CACHE_HOME` and `repeat` reuses it immediately. The `off` control
  passes `--no-cache`, alternating before and after the pair. Only fast mode can
  reuse successful solver checks. Strict and hybrid must regenerate evidence
  on both calls. The OS page cache and Cargo registry stay warm. This design
  measures verification-cache behavior on a running machine. Process startup,
  tool hashing, compiler activity, replay and report serialization remain
  inside the elapsed time.
- The separate `seed`, `hit` and `bypass` probes fill a private fast cache,
  repeat it and force a fresh check with `--no-cache`. Strict and hybrid
  then use the same directory. In the disposable copy, the `body` probe makes
  withdrawal return the balance and the `contract` probe restores the body
  while requiring a strict decrease. In each case a fresh candidate must block
  settlement and exactly four unrelated proofs must hit the cache. Restoring
  the original source must recover six hits. These probes never touch the
  user's cache or the example sources.
- One round has 36 invocations. Each case rotates the mode order every
  round and reverses direction after each group of three. Both batch job
  counts alternate which runs first. At 21 rounds each mode occupies each
  position seven times. There are 756 measured invocations, 36 warm-ups and
  nine probes. Keep the machine idle throughout the study.

## Read the output

| File | Contents |
| --- | --- |
| `environment.json` | Host, cgroup limits when available, compiler and tool versions, SHA-256 digests of the release executables, AnTT library, scripts and fixture inputs. The study rechecks the digests at the end. |
| `samples.tsv` | One invocation per line, in execution order. Named stages are probes. Stage 0 is warm-up. Positive stages are measured rounds. |
| `summary.tsv` | Wall and CPU microseconds and maximum resident memory in KiB, with medians and nearest-rank p95. Also includes maximum observed RSS, per-invocation coverage and tool counts. |
| `phases.tsv` | Separate medians and p95 for frontend, verification and each `timings_us` field, prefixed `us_`. Nested work and concurrent workers overlap. Adding the columns cannot recover wall time. |

Wall time uses Python's monotonic clock from process creation through
`wait4`. CPU time sums user and system time, including waited-for children.
Linux `ru_maxrss` gives the largest single-process peak per invocation.
Simultaneous workers can together consume more memory. The CLI's `counts`
fields use the prefix `n_` and are shown as a range if they vary. They cover
the operations instrumented by the verifier, excluding subprocesses hidden
inside tools. `models` includes both `confirmed` and unconfirmed `candidates`.
The labels `kernel` and `solver` preserve their separate assurance levels.
The three `screen_` columns count hybrid Z3 answers per negated goal. They
are zero in other modes. Each candidate or confirmation represents one
function even when several of its goals produced SAT.
The same function occurs in several series. Use the per-series denominators
when comparing coverage.

`--check` reconstructs the expected schedule and recomputes both summaries
from the saved samples without executing Rust. The nearest-rank p95 is the
20th sorted observation at 21 repetitions and the maximum below 20. Timing
variation, particularly in the tail, depends on host load. The workload uses
small reviewed fixtures and one two-library project. It gives no latency
guarantee for other projects, machines or installed bundles.

## Measure elaboration and export separately

```sh
out="$(mktemp -d)"
python3 -IB validation/performance/exports.py --runs 21 --out "$out/exports"
```

Each round exports fresh strict proofs for a withdrawal, an inductive loop
and a signed remainder. Round zero is a warm-up. The CLI measures the whole
AnTT project subprocess, independent `antt-core` recheck and serialization
of the binding, problem, source, checked modules and dependency index.
AnTT's directory-mode report lacks individual declaration clocks. In a
second empty project with the identical generated source, the script
runs `antt report src/Lib.antt`. It checks the fresh declaration list and
records summed elaboration and initial admission times for this file only.
Those times exclude imports. The second project is a timing instrument
and cannot supply evidence to the verifier. Keep these measurements
separate from the CLI duration.

## Count solver subprocesses independently

Use the [original build](../../docs/SOUNDNESS_AUDIT.md#reproduce-the-original-baseline)
and a fresh candidate build on this machine.

```sh
python3 -IB validation/performance/solver_calls.py --baseline ../provably-baseline
```

The script forwards each SMT input unchanged to the matching Z3 executable
and counts process launches, satisfiability queries and requested values.
Both builds run the same failed remainder example and must report a panic
for `i8::MIN % -1`. The comparison checks the specification, replay,
22 obligations and solver digest. It checks that the old witness probe
was exactly the prefix of the next model request. The extra subprocess
for the optional expected return remains in both versions, where no
screening result is available for that separate question. Do not use this
intercepted run for latency comparisons.
