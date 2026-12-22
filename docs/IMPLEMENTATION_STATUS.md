# Implementation status and handoff

## Baseline at 2ab8076

PR #1 is a draft for feat/antt-verifier. The repository contained two marker macros, a command for a single file of homogeneous u8/u16/u32/u64 functions, a checked add/subtract and comparison interpreter over textual MIR, and a subprocess proof checker. No project verification, signed support, calls, concrete witness replay, aggregate reasoning, editor integration or versioned proof format was present.

On Linux x86-64 with four virtual CPU cores and nightly-2026-08-15, the locked debug build took 17.62 s. Formatting, Clippy with warnings denied, and debug and release tests passed (two ordinary tests, two gated by AnTT). Release test build took 42.85 s. The exhaustive test compares a hand-written implementation to Rust saturating subtraction, not the translator's predictions.

Known issues at baseline include compiling functions separately, trusting a regex translation of compiler output, checking only the final goal by name, not checking precondition consistency and reporting unconfirmed tactic diagnostics. The original experiment has no soundness certification.

## Work sequence

1. Replace the proof generator's string interface with typed expressions. Bind contract collection to the compiler's selected functions and reject empty selections.
2. Check input consistency, machine arithmetic, all path exits and dependencies. Exercise mutations, replay concrete failures and compare both backends.
3. Add Cargo target discovery, ownership and data models, proof export and structured integrations. Reconcile each experimental feature with the gates in ROADMAP.md.
4. Revisit loops, generic instantiation, collections, tool compatibility and reproducible benchmarks. Do not infer completeness from test count.

Open questions include how to preserve source identity across macro expansions, which standard library implementations can have validated summaries, and how to reduce repeated proof checking without trusting stale results.

The initial AnTT build took 6m22s. After linking completed, all four original tests passed with --include-ignored in 2.48s. Single release CLI measurements including rustc were 1.296s for the four valid samples (11 obligations) and 0.753s for the two invalid samples (exit 1). These are one-run baselines, not statistical estimates.

## First integrated checkpoint

The CLI now selects the compiler adapter by default. The text interpreter is isolated in cli/tests/legacy.rs. Signed and unsigned checked arithmetic through 64 bits, target-sized integers, casts, scalar match, direct modular calls, finite products and nonescaping loans feed typed formulas. Both AnTT and Z3 verified samples/valid.rs and samples/induction.rs. The latter demonstrates inferred and supplied loop invariants, decreases, a lowered integer range and direct recursion. Calls wait for all dependencies. Candidate inputs are distinguished from failures replayed against compiled standalone Rust.

Both real backends agreed with compiled Rust on the 42-function corpus and 84 mutants (39 panics and 45 wrong returns). The induction tests rejected changes to invariants, increments, descent and the range bound. Debug workspace tests and Clippy passed. On this host, 15 release runs of withdraw after warmup with caching disabled measured median proof times of 335 ms (AnTT with core) and 13 ms (Z3), with about 26 ms frontend time. Timing depends on concurrent load. This checkpoint still needs a full integrated release and ignored suite.

The remaining gates include generic and trait instantiation, richer collection models, validated proof workflows and stabilization. The current induction rule admits one natural loop with no opaque mutation, excludes nested loops and handles only direct self-recursion with a proved decreasing measure. Mathematical termination excludes stack and allocator exhaustion.
