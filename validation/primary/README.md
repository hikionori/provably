# Repeat the two generated Rust studies

This runner compares a new release build with the [frozen audit](https://github.com/hikionori/provably/tree/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit)
of implementation `9091d60e028cd510697bdc1bfba784790955d727`. It keeps the
original generators, input domains, contracts, wrong implementations and
native oracles. The [supplementary studies](../supplementary/README.md)
have a separate runner and separate counts.

## Run

Use x86-64 Linux, Python 3.12, the pinned nightly toolchain and the local
tools from [installation](../../docs/INSTALL.md). Prepare the original
checkout following [the baseline instructions](../../docs/SOUNDNESS_AUDIT.md).
Use its `audit/` directory as the read-only input. Run these commands in the
new checkout, leaving its sources, revision and build fixed until completion.

```bash
cargo build --workspace --locked --release
python3 -IB validation/primary/test_primary.py -v
work=$(mktemp -d)
python3 -IB validation/primary/run.py \
  --audit-root ../provably-baseline/audit --subject "$PWD" \
  --output "$work/run" --workers 2
cat "$work/run/summary.json"
(cd "$work/run" && sha256sum --quiet -c evidence.sha256)
python3 -IB validation/primary/locations.py --pairs "$work/run/pairs" \
  --proofs "$work/run/proofs" --algebra "$work/run/algebra"
```

The output directory must be new. Keep it outside Git. The unsigned tables
alone occupy 125 MiB and the two annotated compilation profiles each need
another 125 MiB temporarily. A complete successful run returns zero and sets
`passed` to true. The command records partial progress and failures in
`summary.json`. Inspect `checks`, `logs/` and the retained raw reports when a
check fails.

## Acceptance criteria

The final read-only [location check](locations.py) reconciles both engines
with the original Z3 reports. Those reports cover every control and edit,
including cases where the original AnTT driver returned no useful location.
The script checks the generated body boundaries, expected clause text,
spans, basic blocks and ordered open goal indices. It pins all 4,048 result
locations and 2,697 open postconditions per backend. To regenerate the
digests, pass the three corresponding original raw directories and add
`--historical`. The compact baseline omits these raw reports. This checks
diagnostic attribution separately from the table lookup for each witness.
It does not infer a complete MIR path from a solver input.

| Original cohort | Distinct functions | Wrong bodies | Rust comparisons | Wrong returns |
| --- | ---: | ---: | ---: | ---: |
| Unsigned, seed `20260815` | 2,000 | 1,000 | 131,072,000 | 16,637,124 |
| Signed, seed `0x315da7` | 2,048 | 1,024 | 165,888 | 54,561 |
| Total | 4,048 | 2,024 | 131,237,888 | 16,691,685 |

Each backend must prove all 2,024 controls and disprove all 2,024 edits.
Exactly 40 AnTT `wrap_peak` controls must move from `Unknown` to `Proven`.
The 12 AnTT edits that returned `InternalError` must move to `Disproven`.
Every other verdict must stay unchanged. A positive result requires L3 and
the expected provenance, `KernelChecked` in strict AnTT mode or
`SolverVerified` in fast Z3 mode. Every disproof requires
`ConcreteCounterexample`, a valid input, a mismatching compiled return and
an exact match for the CLI replay arguments, result and specification value.
A different failing input is acceptable.

The adapter compares every function, including its postconditions, entry
conditions, dependencies, target, cache status, backend, code and obligation
count. It rejects missing, extra and duplicate selections and malformed
coverage. The signed and unsigned studies require 26,443 and 13,640
obligations respectively per backend. The old and new witnesses are checked
against the same regenerated tables. The two runs have 4,036 and 4,048
witnesses respectively.

* `primary.tsv` has 8,096 backend rows. `changes.tsv` contains the 52 changed
  verdicts. Witness columns use `x,y,required,returned` with 0 and 1 for
  Booleans. The historical unsigned witness values come from looking up
  the recorded arguments in the regenerated, hash-checked tables.
* `pairs/`, `proofs/` and `evidence/` retain the unsigned sources, tables,
  raw reports, annotated-source comparisons and frozen collector's join.
  `algebra/` and `algebra-results/` retain the signed equivalents. Both
  signed report sets also pass the original independent formula parser
  against all 165,888 compiled outputs.
* `isolated.tsv`, `reductions.tsv` and `reproductions.tsv` cover additional
  checks. They contribute no extra primary comparisons or variants.

## Additional controls

The original unsigned harness and report tests run first. The original
signed recheck runs on a copy of the 12 frozen issue files. All 24 isolated
checks must return confirmed disproofs. The adapter compiles the literal
one-line sources of all 48 exploratory trials and the three standalone
examples at both optimization profiles. A restricted Python evaluator reads
the specified condition, branch terms, offset and admitted domain from each
source. The trial tables must reproduce all 791,742 admitted calls, exact
failure counts and first witnesses, including both equivalent controls. The
plain and plus-zero examples must retain 255 failures each. The corrected
example must retain zero failures.

The six scalar and array subjects run individually on each backend with
the original selection flags. Three controls must prove and two scalar
edits must have confirmed replays. The wrong indexed store must remain
`Unknown` with `UnconfirmedCandidate` on each backend. A separate Rust
driver checks the returned states for all 131,072 admitted array inputs and
both reported candidates. These independent checks leave the CLI verdict
unchanged.

The historical `algebra/recheck.py` and `reproductions/run.py` compare
against the original defects. Each must return 1 with its specific
status-change message. The adapter checks every new raw row independently.
An unrelated nonzero exit fails the run.

## Reproduction details

[common.py](common.py) checks 56 frozen files before and after execution.
`audit.sha256` records their sorted names and hashes. The runner reuses
the historical tool-manifest checks and doctor probe against the new
subject. For unsigned verification it calls the original `run_batch` and
`join` with a separate inventory of the new build. This avoids requiring
the new sources to match the old implementation. An offline Cargo wrapper
dispatches only `cargo provably` to the absolute CLI under `--subject`.
It records command arguments, source and output hashes, stderr and exits
in `receipts/`. Other Cargo commands reach the original Cargo executable.

With two workers, unsigned checks run two files at a time with one job each.
The signed runner uses two jobs per batch. Use `--workers 1` for serial
execution. The unsigned study and scalar reproductions retain their 60 s
solver limits. The signed study, isolated rechecks and exploratory checks
use the CLI's 30 s default. Individual checks have an outer 900 s timeout,
with the original 240 s limit for scalar reproductions. The summary records
tool hashes, Linux cgroup limits when available, elapsed time and peak RSS.
Child peak RSS records the maximum for an individual child.

The per-function context pins in [compare.py](compare.py) come from the
original raw reports. To recompute a cohort's pin, take one backend's JSON
`results` across the full cohort, index each row's `metadata(row)` by its
unique function name, then call `common.fingerprint` on that dictionary.
The original AnTT and Z3 pins agree. This includes the per-function goal
counts omitted from the compact signed table.

The studies share compiler capture, translation and proof infrastructure.
The finite checks establish agreement for the tested inputs. They leave
other programs, omitted obligations and untested environments open.
