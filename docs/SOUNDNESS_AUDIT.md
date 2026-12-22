# Soundness evidence

The first review is frozen at [`c8b3c4c`](https://github.com/hikionori/provably/tree/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit).
Its parent implementation is `9091d60e028cd510697bdc1bfba784790955d727`.
The 22 audit commits add only `audit/`. The separate branch
`audit/independent-soundness-review` points at the same commit. Use the
hash for historical comparisons. Keep new measurements separate.

## What was tested

Investigators started with fresh conversations, wrote synthetic safe Rust
and compared execution with independently computed mathematical results
and state transitions. The coordinator participated in implementation,
rebuilt the pinned subject and replicated findings. All investigators
shared a model family and environment. No external audit took place.

| Primary corpus | Seed | Pairs | Rust comparisons | AnTT on valid bodies | AnTT on incorrect bodies |
| --- | --- | ---: | ---: | --- | --- |
| Unsigned bytes, 25 families | `20260815` | 1,000 | 131,072,000 | 960 Proven, 40 Unknown | 1,000 Disproven |
| Signed expressions, 81 admitted pairs per body | `0x315da7` | 1,024 | 165,888 | 1,024 Proven | 1,012 Disproven, 12 InternalError |

Z3 proved the 2,024 controls and disproved the 2,024 edits. Each wrong
body violated its unchanged specification on at least one input. All
4,036 disproof witnesses matched compiled Rust. Neither path proved an
observed wrong body. The same translator feeds both engines, so they can
miss the same obligation. A finite study gives no general soundness
theorem. See the [original findings](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/FINDINGS.md),
[15 inventories](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/evidence/scope.json)
and [trust model](TRUST_MODEL.md).

## Stabilization rerun

The [candidate](https://github.com/hikionori/provably/commit/4b960781e39bdceab087afae6de1365b1ca6f171)
was rebuilt in a separate clean tree. Later changes cover validation,
CI, documentation and isolation of installer build directories.
The verifier and Rust compiler adapter sources are unchanged from the
measured build. The two generated studies repeated
**131,237,888 compiled comparisons** on all 4,048 bodies, including
2,024 unchanged incorrect implementations. Of the observed returns,
16,691,685 violated their contracts. Each engine checked 40,083
obligations. No observed incorrect body received a proof.

| Build and backend | Proven | Disproven | Unknown | InternalError |
| --- | ---: | ---: | ---: | ---: |
| Original AnTT | 1,984 | 2,012 | 40 | 12 |
| Candidate AnTT | 2,024 | 2,024 | 0 | 0 |
| Original Z3 | 2,024 | 2,024 | 0 | 0 |
| Candidate Z3 | 2,024 | 2,024 | 0 | 0 |

All 4,036 historical witnesses and all 4,048 new ones matched the
independent execution tables. These counts include separate backend
observations of the same mutation. The [52 changed verdicts](../validation/results/changes.tsv)
consist of 40 true unsigned wraparound controls now proved by AnTT and
12 signed edits now disproved with compiled replay. All other verdicts
matched. The comparison checks identities, contracts, assumptions and
counts as well as totals. The [evidence record](../validation/results/audit.json)
retains the tool digests and study results.

### Why the original findings changed

* **S3, open true goals.** A branch inside arithmetic can conceal the
  linear facts needed on each side. The [normalizer](../cli/src/normalize.rs)
  folds constants, neutral operations and equivalent Boolean branches
  only after generating path, overflow and definedness obligations.
  Simplifying a mathematical product with zero cannot excuse an
  overflowing operand in Rust. The AnTT encoder can prove comparisons
  by exhaustive case analysis with at most seven splits. When the
  complete plan exceeds budget the original predicate remains. Signed
  product bounds are separate checked lemmas. The regressions cover
  casts through large widths, modular wrap, signed quotient and remainder
  reconstruction, and polynomial equalities.
* **S4, misleading internal errors.** An unsuccessful tactic search could
  report an inapplicable simplifier rewrite as its final diagnostic.
  [Pinned refusal handling](ANTT.md) recognizes that precise outcome.
  A long normalized ring mismatch can also truncate the diagnostic
  after the expected `SidesDiffer` prefix. A recognized refusal leaves
  an open obligation. It supplies neither proof nor disproof. Replay
  is necessary for a concrete failure. Unexpected diagnostics and
  checker failures still fail the run.

The [focused regression suite](../cli/tests/audit.rs) runs alongside
the [primary matrix](../validation/primary/README.md) and
[supplementary matrix](../validation/supplementary/README.md).
The [independent arithmetic review](../validation/review/proofs/README.md)
also records a true eight-test expression which still exceeds the split
budget. Backend agreement on the primary matrix does not imply equal
coverage elsewhere.

### Supplementary cases and reductions

All 13 supplementary studies and the separate blind replication passed.
We checked 734 disproof replays and compared 140 additional candidate
inputs to compiled outcomes in the state, paired-body and dispatch
checks. The [supplementary inventory](../validation/supplementary/README.md)
also covers Cargo selection, warm-cache edits, altered proof artifacts,
native x86-64 and emulated i686. These studies contain repeated subjects
and inputs. Their counts are kept separate.

| AnTT change | Observations | Interpretation |
| --- | ---: | --- |
| Unknown to Proven | 25 | Eleven arithmetic, five formulas, two frontend, four target-specific pointer and three blind controls |
| InternalError to Disproven | 4 | Compiled replay confirmed both scalar edits and blind subjects 3 and 4 |
| InternalError to Unknown | 5 | `point_array_wrong`, `store_wrong`, `keep_alt` and blind subjects 6 and 7. An independent driver observed violations. The CLI lacks the necessary replay support. |

No other supplementary verdict changed. A first comparison failed on
the changed human-readable Cargo diagnostics. The runner now derives
the expected guidance from the original clauses, verdicts and coverage
and checks the full transcript. The complete rerun passed. The frozen
controls and original negative programs were unchanged.

The primary runner also repeated the 12 isolated errors, 48 reduction
trials on 791,742 inputs, three separate examples and the six selected
reproduction subjects. In particular the wrong indexed store violated
its contract on 131,070 of 131,072 inputs. Both engines left this case
open with a candidate. The extra execution checks do not promote it to
a CLI disproof.

### Reproduce the comparison

Use the frozen worktree prepared below. In a separate checkout of this
branch, run the [primary instructions](../validation/primary/README.md)
and [supplementary instructions](../validation/supplementary/README.md)
against the same clean release build. To measure the exact implementation
used here, create a third detached worktree at `4b96078`, bootstrap and
build there, and pass its absolute path to both `--subject` options.
Use the runners in this branch for the latest evidence checks. The
experiments took 1,479 s and 1,015 s respectively with other jobs active.
Record the distinct output directories in `primary` and `supplementary`.

```sh
(cd "$primary" && sha256sum --quiet -c evidence.sha256)
python3 -IB validation/record.py --primary "$primary" \
    --supplementary "$supplementary" --out "$(mktemp -d)/evidence"
```

The collector checks the frozen inventory pins, matching build digests,
per-engine spans and ordered open conditions. The retained record is a
compact summary of a run. The receipt digest binds local raw output,
which can contain temporary paths and timestamps. Compare verdicts,
coverage, provenance and compiled observations across builds. Rebuild
the raw reports to inspect individual proofs or alternate valid witnesses.

### Independent checks on the translation

The [correspondence checks](../validation/correspondence/README.md)
compare compiled executions with independently written specifications
and interpreters for the selected traces. Of 402,564 inputs, 402,556
have traces and eight exercise unsupported or blocked programs. These
checks cover 301 goals including returns, calls, state and loop cuts.
The [proof review](../validation/review/proofs/README.md) separately
compares 112,201 raw and normalized propositions per engine on 4,460
Rust inputs. These populations overlap other exercises and are excluded
from the primary count.

Remaining S2 questions include faithful capture for other MIR shapes,
coverage of every branch at induction cuts, platform-specific behavior,
dependency identity and the [trusted components](TRUST_MODEL.md).
The trace itself comes from the implementation. An independent extractor
and a translation validator checking each compiler-to-formula step would
provide stronger evidence. No independent external audit has occurred.

## Reproduce the original baseline

Use a normal Git clone containing the base commit, x86-64 Linux, Python
3.12, rustup and the [build prerequisites](INSTALL.md). Run from the
repository root. The first checks need only Git and Python.

```bash
git fetch origin refs/heads/audit/independent-soundness-review
pin=c8b3c4c3c678ba3c37c8094f2a10512e81115521
test "$(git rev-parse FETCH_HEAD)" = "$pin" || exit 1
git worktree add --detach ../provably-baseline "$pin"
cd ../provably-baseline
git diff --exit-code 9091d60e028cd510697bdc1bfba784790955d727 HEAD -- . ':(exclude)audit/**'
python3 -I audit/check_pin.py --source-only
python3 -I audit/scorecard.py --check
bash scripts/bootstrap.sh
cargo build --workspace --locked --release
export PATH="$PWD/target/release:$PATH" CARGO_NET_OFFLINE=true
unset ANTT Z3 PROVABLY_DRIVER
python3 -I audit/smoke.py
```

The smoke exercise **expects the original defects**. On an existing
release build it took 19.9 seconds and the largest reported child peak
RSS was 132,992 KiB. The baseline ran with four CPU cores and a 16 GiB
memory limit. These are reference conditions, not measured minima.
The fresh release tree occupied about 1.5 GiB, excluding rustup and Cargo
caches. Budget additional space for those caches and temporary builds.
The two unsigned binary tables use 125 MiB together. The raw signed study
used about 9 MiB. Keep large regenerated data outside the worktree.

For the full matrices run the commands under
[unsigned regeneration and paired checks](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/evidence/README.md)
and [signed generation and independent parsing](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/algebra/README.md).
The latter saves all rows and exits 1 for 12 inconclusive outcomes at
the pin. Inspect the table and rerun those rows in isolation. The
[study index](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/README.md)
links each supplementary runner, including the extra i686 sysroot and
QEMU requirements. Binary hashes can differ across build paths. The
historical evidence includes tool inventories for both builds.
