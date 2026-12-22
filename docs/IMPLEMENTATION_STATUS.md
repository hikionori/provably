# Implementation status and continuation

Last local verification on 2026-12-22. Work is on `feat/antt-verifier` in
[PR #1](https://github.com/hikionori/provably/pull/1). No merge, public
release or registry publication is part of this work. The version in the Cargo
manifests is a development identifier. Each row below states the scope that
has evidence today. No row establishes complete support for Rust.

## Stabilization

The [audited baseline](SOUNDNESS_AUDIT.md) is pinned independently of
this branch. All 205 implementation files and the 15 study inventories
matched. The historical smoke test reproduced the original observations.
The [hosted check on 9091d60](https://github.com/hikionori/provably/actions/runs/51049231356)
passed. JSON traces now expose MIR, path and goal indices, mutable exit
slots and both raw and normalized problems. Replay confirmed the twelve
original simplifier misses on the implementation branch. Bounded splits
close the 40 wraparound controls. Each mutation still replays as wrong.
The [audit regressions](../cli/tests/audit.rs) also cover signed product
safety, quotient reconstruction, large casts and quantified conditions.
Range lemmas are kernel checked and recorded in the proof index.

Two [translation studies](../validation/correspondence/README.md) compare
402,564 compiled inputs to separate reference models. There are 402,556
inputs with traces and 301 distinct goals. Eight executions belong to
unsupported or blocked controls. Both engines reproduced the saved results.
The validators now check declarations, specification text, dependency names,
return locations, loop guards, call sites, model attribution and proof labels.
A concurrent
cache write failure reproduced on Linux. Serializing writers and cleanup
kept the original link-count check intact across 550 repeated test runs.
The [three modes](VERIFICATION_MODEL.md#modes-and-proof-provenance)
now report explicit provenance. The mode tests exercised a rejected
kernel, unknown screening, mixed batches and changed certificate bindings.
Doctor now checks a valid proof and a deliberately failing boundary.
The text report shows compiled outcomes and separates candidate inputs
from confirmed witnesses. `--verbose` prints the normalized obligations.
`--timings` adds operation counts and inclusive phase timings.

Fresh-context reviews of [proofs](../validation/review/proofs/README.md),
[assurance](../validation/review/modes/README.md),
[installation](../validation/review/installation/README.md) and
[audit evidence](../validation/review/evidence/README.md) identified issues
at trust boundaries. We corrected exit-invariant labels, stale editor
results, repeated selectors, replay after a spurious model and proof binding
across Cargo features. The build rejects per-package profile flags that
could disable checker overflow checks. The clean build passed all 24
assurance checks and independently reproduced three proof exports,
including checks against altered Rust bodies.

### Clean candidate checks

The measured implementation is
[`4b960781e39bdceab087afae6de1365b1ca6f171`](https://github.com/hikionori/provably/commit/4b960781e39bdceab087afae6de1365b1ca6f171).
The release build used a clean worktree, a preinstalled pinned Rust
toolchain and cached source dependencies. Bootstrap rebuilt the local
tools in 624.5 s. The workspace release build took another 77.8 s and
`doctor` took 0.73 s. The largest reported bootstrap process peaked at
5,464,464 KiB. These times exclude downloads.

| Local check | Observation |
| --- | --- |
| Workspace and separate driver | Formatting, strict Clippy, private-item docs with warnings denied and locked builds passed. Tests including ignored cases passed in debug and release, 271 workspace tests and 24 driver tests per profile. |
| [Primary audit rerun](SOUNDNESS_AUDIT.md#stabilization-rerun) | 8,096 verdicts on the original bodies, with 4,048 confirmed replays and zero Unknown or InternalError verdicts on the generated cohort. All 1,457 entries in the local evidence manifest passed SHA-256 verification. |
| [Supplementary checks](SOUNDNESS_AUDIT.md#supplementary-cases-and-reductions) | All 13 studies and the blind replication passed. AnTT closed 25 true controls. Nine prior internal errors now yield four compiled disproofs and five unconfirmed candidates. |
| [Translation](../validation/correspondence/README.md) and [proof review](../validation/review/proofs/README.md) | Both trace matrices reproduced. The separate 58-case expression review replayed 28 wrong programs on each engine. Six partial specifications stayed open and one extra true AnTT case remained open. |
| Examples and tutorial | Each backend checked 35 demonstration files and 988 obligations. Each proved 221 functions and confirmed two failures. The two-package ledger passed its coverage, repair, proof recheck and target mismatch tests. |
| Editor and agents | 49 Python bridge tests, three JSON schema tests, five extension tests and one LSP test passed. Repeated VSIX builds matched. The first headless smoke was blocked by the sandbox. A local isolated VS Code 1.151.1 run then passed the CLI and save checks. |
| [Project study](REAL_WORLD_EVALUATION.md) | Seven upstream projects, 154 definitions, 49 reaching the IR, 17 functional proofs using attributes without body edits. The optimized object comparison covered all 33 targeted functions with unused code retained. |
| [Performance](BENCHMARKS.md) | The mode study checked 369 invocations including 324 timed commands. The export study checked three proof sources over six measured rounds. The five recorded executable digests agree across studies. |

### Installer follow-up

An upgrade from a real `32f3698` bundle exposed a difference between
two builds of the same sources. Cargo inherited the consumer's
`CARGO_BUILD_BUILD_DIR` during the damaged-tool test. The second build
installed a distinct bundle, bypassing the test's planned collision
with a non-executable adapter. The selected bundle itself contained a
working adapter. The installer now clears both consumer output variables.
The [compiler probe](../validation/install/compiler.sh) verifies isolation
and overflow checks. The [upgrade test](../validation/install/upgrade.sh)
retains the damaged-tool control. Run `bash scripts/test-install.sh
--previous-bundle /absolute/path/to/previous/bundle` with a trusted prior
installation. Review the [PR log](https://github.com/hikionori/provably/pull/1)
for the upgrade and hosted check status on the proposed revision.

See [mode and phase measurements](BENCHMARKS.md), the
[current release gates](RELEASE_READINESS.md) and the
[reproduction commands](VALIDATION.md). Historical measurements below
remain attached to their own source revisions.

## Milestone matrix

| Gate | State | Implemented and exercised | Open work or restriction |
| --- | --- | --- | --- |
| v0.1 Core | Working restricted subset | Typed compiler capture and mathematical IR, contracts, path-sensitive execution, assertions, explicit assumptions, comparisons, branches, matches, early returns, checked signed and unsigned arithmetic through 128 bits, pointer widths, casts, feasibility, six statuses, spans and replay | Pinned compiler and limited operators. Nonconstant shifts require 8- or 16-bit operands. No general bitwise masks, floating point or arbitrary macros in standalone mode. Replay needs a scalar result. |
| v0.2 Calls | Working restricted subset | Compiler-resolved dependency graph, fresh results and mutable poststates, precondition checks, summary substitution, transitive failure blocking, conditional self-recursion and cache invalidation | No mutual recursion, arbitrary unverified libraries or dynamic dispatch. Cross-crate summaries require a matching selected library and an eligible public interface. |
| v0.3 Cargo | Working on tested host | Cargo subcommand, doctor, explain, clean, metadata and unit selection, packages, modules, libraries, binaries, features, cfg, target selection, limits, parallelism, private Z3 cache and versioned local installation | Linux x86-64 host tested, plus i686 capture. No published crates. Check each configuration separately. No general host support, shared proof cache or verification of every dependency on crates.io. |
| v0.4 State | Working restricted subset | Structs, tuples, enums, constructors, methods, typed fields, mutation, derived invariants on active payloads, snapshots, frames and Option/Result | Finite layouts. Invariants apply at specified boundaries. An external caller must supply valid inputs. Arbitrary heap and recursive data are outside the model. |
| v0.5 Ownership | Partial | Shared and exclusive loans, fixed places, field and indexed reborrows, moves, partial moves, disjoint updates, selected standard owner drops | Rust supplies lifetime and borrow evidence. No escaping or nested loans, identity observation, unsafe code, interior mutation, general destructors, unwinding or independent lifetime verification. |
| v0.6 Induction and collections | Partial | Natural, nested and sequential loops, integer ranges including inclusive ends, break and continue, inferred candidates, supplied invariants, descent, modular calls over stable lenders, direct recursion, finite quantifiers, guard-checked sequence observations, restricted arrays, slices, Vec, Box, String, Option, Result, Boolean-key maps and sets | No claim from bounded unrolling. No mutual recursion, recursion mixed with loops, arbitrary iterators, unbounded quantification, general allocation, arbitrary-key maps or unrestricted indexing into dynamic collections. |
| v0.7 Abstraction | Partial | Compiler-observed concrete type and const instances, bounds and associated types, static local trait implementations, inherited guarantees, proof obligations for extra requirements, pure logical calls and composition | No parametric theorem, trait objects, general defaults, arbitrary external traits or guarantee for unseen instantiations. |
| v0.8 Proofs | Working restricted subset | Strict AnTT search and core recheck, fast Z3, optional hybrid screening, normalization, simp, omega, grind, checked ring and inequality reflection, entry consistency, ghosts, hints, lemmas, proof export, formula recheck and fresh source comparison | Search is incomplete. No SMT proof reconstruction. The verified path uses upstream executables. Export covers one subject with separate dependency verification. |
| v0.9 Workflow | Working integrations, partial stabilization | Human, JSON v1 and SARIF, coverage, traces, evidence labels, GitHub workflow, local VSIX, stdio LSP and MCP, Codex and Claude skills, guarded specification comparisons, replay-derived tests and checked proof or invariant proposals | Experimental protocols and packaging. Guard integrity requires an independently protected baseline and verifier. No automatic approval of generated specifications. |
| v1.0 Reliability | **Open** | Semantic and trust documentation, compiler and backend pins, checked installer, executable examples, property, differential, mutation and adversarial suites, real-project studies, benchmarks and a migration guide | Needs compatibility commitments, external review of semantic correspondence, broader platform and project validation and the remaining [release gates](RELEASE_READINESS.md). |

## How to interpret a result

Check the function and concrete instance, the active target and features,
coverage omissions, backend, assumptions, required invariants, dependencies
and the reported level. An SMT result cannot serve as a kernel certificate.
A candidate alone never establishes a Rust failure. Runtime checking applies
only to calls actually executed. See [semantics](VERIFICATION_MODEL.md),
[trust](TRUST_MODEL.md), [compiler limits](FRONTEND.md),
[ownership](OWNERSHIP.md), [induction](INDUCTION.md), [collections](COLLECTIONS.md)
and [replay](REPLAY.md).

The [architecture](ARCHITECTURE.md) separates the pinned adapter, compiler
capture, verification problem and proof adapters. [Decisions](DECISIONS.md)
records the alternatives and rationale. In particular, unsupported aliasing
cannot be replaced by assumed independence. Loop calls with mutable
arguments invalidate all stable mutable input referents at each enclosing
induction cut. A dynamic sequence keeps its actual machine length. An access
requires separate proof of representation within the 16-element prefix.

## Historical development measurements

Before stabilization, the verification semantics at `4d36f6e` were used in the
[withdrawal measurements](VALIDATION.md#integrated-measurements-at-47500fa)
at `47500fa`. Commit `aeed57a` includes the strict rustdoc correction and
automated cross-target evidence check. The full matrix used the pinned nightly on Linux
x86-64, a four-CPU quota, the v9 compiler adapter, Z3 4.15.4 and AnTT
`3237c1496bb7566637d2bacf51c67d8c984d4e56`. All counts below are local.
Do not add the ordinary test counts to the inclusive test counts.

| Run | Result |
| --- | --- |
| Workspace build, rustfmt and Clippy with warnings denied | Passed. Both debug and release binaries built with lockfiles. |
| Workspace tests in debug and release | 102 passed in each profile, with 136 gated tests excluded. |
| Workspace tests including ignored cases | **238 passed in each profile**, zero failed or ignored. Includes real AnTT, antt-core and Z3 runs. |
| Separate adapter workspace | Formatting, Clippy and 24 tests per profile passed, including i686. |
| Clean source archive at `aeed57a` | Rebuilt the CLI and adapter with cached dependencies and preinstalled proof tools. Passed 238 debug workspace tests, 24 adapter tests, formatting, Clippy and strict rustdoc including private items. The guard accepted the locked contracts and the SARIF report recorded four proofs. The rebuilt pair also passed the ledger repair and cross-target evidence checks. |
| All standalone demonstrations | Both engines checked 35 files with 988 obligations each. Each reported 221 proved functions and two reproduced violations. |
| Compiled differential corpus | 42 originals and 84 mutations, including 39 panics and 45 incorrect returns. No known false successes in the corpus. |
| Ledger tutorial | Four ordinary Rust tests passed with all features. Both static backends proved 30 obligations across six functions and two packages. The repair exercise checks failure propagation, compiled replay and specification weakening. |
| Installer and tools | Offline staging and reinstall, refusal of collisions and tampering, external consumer, mutation and a real doctor proof passed. The clean Cargo home test reused an installed Rust nightly. |
| Integration tools | 42 Python bridge tests, 3 live JSON Schema tests and 4 Node tests passed. Two local VSIX builds matched. An earlier local VS Code smoke used the same extension before structured replay was added. |
| Target-bound evidence | Export, standalone core recheck and fresh comparison passed for ledger settlement. An independent i686 proof passed. Reusing the 64-bit bundle on i686 was blocked. |
| Uncached performance | With 21 checks per mode, installed withdrawal median wall times were 763 ms with AnTT and 243 ms with Z3. [Settlement across two packages](VALIDATION.md#settlement-across-two-packages) took 966 ms and 297 ms respectively. AnTT p95 exceeded one second in both Cargo benchmarks. See [raw samples](benchmarks). |

The [validation guide](VALIDATION.md) documents case counting, measured timings
and reproduction. The [Cargo measurements](CARGO.md#external-consumer-measurement)
separate consumer compilation from proof latency. The
[adversarial review](ADVERSARIAL_REVIEW.md) lists discovered wrong successes,
fixes and specific regression files. It was an internal engineering review.
No independent external audit has taken place.

## Hosted verification

GitHub Actions passed on [the baseline](https://github.com/hikionori/provably/actions/runs/51049231356),
[normalization](https://github.com/hikionori/provably/actions/runs/51074806174)
and [the three-mode checkpoint](https://github.com/hikionori/provably/actions/runs/51084349731).
Check [the live PR checks](https://github.com/hikionori/provably/pull/1/checks)
against the exact proposed commit. A prior run cannot establish that later
changes pass.

The initial workflow was canceled during AnTT installation and draft updates
skipped verification. Once PR #1 left draft, [the run at
`1977efc`](https://github.com/hikionori/provably/actions/runs/51033104317/job/157561913428)
passed installation and the proof smoke test. Two Cargo tests then failed
while capturing the `math-cli` binary. Both failures reproduced locally with
`CI=true` and separately with `CARGO_INCREMENTAL=0`.

The adapter now checks whether rustc prepared local HIR hashes before asking
for the crate hash. It records library imports independently. Both failing
tests passed locally with incremental compilation on and off. The additional
`non_incremental_binary_requires_its_checked_library` regression checks a
successful call, an unselected library and a broken dependency. The counts
above describe the earlier local matrix. See [PR checks](https://github.com/hikionori/provably/pull/1/checks)
for the current hosted result.

## Baseline at 2ab8076

The original experiment had two marker macros and a single-file checker for
homogeneous u8/u16/u32/u64 arithmetic. It compiled functions separately and
interpreted textual MIR with regular expressions. It could prove duplicate
definitions and impossible requirements such as a byte equal to 256. The old
implementation remains a test-only regression reference.

The locked debug build took 17.62 s. The release test build took 42.85 s.
The initial AnTT build took 6 min 22 s. All four original tests passed with
ignored tests enabled in 2.48 s. Single release CLI measurements including
rustc were 1.296 s for four valid samples with 11 obligations and 0.753 s for
two invalid samples. The original exhaustive check compared handwritten
saturating subtraction with Rust. The current [compiled oracle](../cli/tests/corpus.rs)
independently executes the checked functions and their mutations.

## Next work in order

1. Reproduce [validation](VALIDATION.md) in a clean hosted environment with
   no preinstalled toolchain. The local archive test reused dependencies.
   Review the [migration guide](MIGRATION.md) and protect the approved
   baseline and workflow independently before relying on the CI guard.
2. Compare the v9 capture against another extractor on a small reviewed corpus.
   Start with move paths, static trait resolution, generated cfg branches and
   range endpoints. The Charon comparison so far was a source review. Isolate
   the newer required nightly when running a head-to-head experiment.
3. Add an explicit region-ending and lender-identity representation to the
   compiler exchange before supporting returned loans. Start with a single
   projected field. Test rebinding, parent invariant restoration, overlapping
   index rejection and a failed callee. Keep current rejections until then.
4. Extend library coverage one operation at a time. Specify allocation and
   capacity obligations before adding growth, define iterator state before
   slice iteration and compare all small inputs to the pinned standard library.
   Investigate abstract sequence reasoning beyond the finite prefix.
5. Evaluate a parametric trait interface with explicit applicability and
   subtyping rules. Separate observed instances from universally quantified
   theorems in coverage and artifacts.
6. Revisit an in-process AnTT worker only if the embedding interface can emit
   the same recheckable evidence. Review native arithmetic and dependency
   checking at each upstream upgrade. Compare fresh results and cache hits.
7. Review the CLI, diagnostics schema, lock and artifact compatibility policy
   and run the [release checklist](RELEASE_READINESS.md). No item above
   implicitly authorizes a merge or publication.
