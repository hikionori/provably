# Architecture

The verifier checks the contract of a particular Rust function in a particular
build. It has two internal representations. A compiler capture describes the
program. A verification problem describes mathematical implications. Keeping
them separate lets the same execution engine serve AnTT, Z3, diagnostics and
rechecking.

```text
Rust project or standalone file
  └─ Cargo selection or standalone marker preparation
      └─ rustc_driver → typed control flow and resolved identities
          └─ contract validation and dependency graph
              └─ symbolic execution → mathematical problem
                  ├─ Z3 entry feasibility
                  ├─ AnTT search → checked declarations → antt-core
                  └─ explicit Z3 mode → refutation of negated goals
                      ↓
             function reports, coverage and optional evidence
             open goals → candidate → optional compiled replay
```

## Source and compiler

| Component | Responsibility |
| --- | --- |
| [provably](../src/lib.rs) and [provably-macros](../macros/src/lib.rs) | Expose the prelude, static contract markers, derive helper and separate opt-in Rust runtime checks. |
| [Project discovery](../cli/src/project.rs) | Resolve the requested units, profiles, Cargo features, targets and package metadata. Require a current compiler capture of each selected library and binary. |
| [Standalone preparation](../cli/src/source.rs) | Accept a self-contained source, prepare marker attributes and preserve diagnostic positions. Reject ambiguous configuration and unsupported source transformations. |
| [Compiler adapter](../driver/src/main.rs) | Use HIR and typed MIR after Rust analysis to retain marker origin, concrete types, compiler-resolved calls, checked operations and spans. |
| [Capture format](../cli/src/mir_data.rs) | Share versioned data types between the adapter and CLI. A per-body error cannot be used as a summary. |

The adapter lives in a separate locked Cargo workspace so only one component
links against compiler-private libraries. Format version 9 is an internal
interface. Rebuild the adapter with the verifier after changing this contract.
See [frontend](FRONTEND.md) for the comparison with Charon, rustc_public and
source-only approaches. The previous text interpreter remains a
[regression fixture](../cli/tests/legacy.rs). Production never falls back to it.

## Verification

1. [Workspace scheduling](../cli/src/check/workspace.rs) constructs one graph
   over compiler bodies. It resolves [cross-crate imports](../cli/src/project/linkage.rs)
   against selected metadata artifacts and takes the transitive closure of
   program and logical calls. A failed or absent dependency blocks its users.
   Direct recursion has a separate induction rule.
2. [Specifications](../cli/src/spec.rs) retain signedness, boundary types,
   assumptions and logical definitions in the reviewable record. Expressions
   are parsed with syn and substituted into a typed scope. Every partial
   expression must be defined where it is used.
3. [Symbolic execution](../cli/src/execute.rs) explores MIR paths over
   [values and places](../cli/src/memory.rs). It issues obligations for
   exceptional edges, arithmetic safety, calls and returns. The
   [induction engine](../cli/src/execute/induction.rs) cuts supported loops
   at a header and checks each back edge.
4. The [mathematical IR](../cli/src/ir.rs) contains indexed variables over
   integers and booleans, entry conditions, and a nonempty list of goals.
   Each goal contains its premises, claim, reason and source range. Validation
   checks sorts and variable indices before dispatch. Backend code cannot
   introduce a new Rust memory operation.
5. [Proof orchestration](../cli/src/check.rs) checks feasibility with
   [Z3](../cli/src/smt.rs). The requested proof backend applies to all
   obligations. The default [AnTT adapter](../cli/src/antt.rs) builds only
   generated declarations in a private project. Accepted proofs require a
   second check. Explicit Z3 mode asks for unsatisfiability of each negated
   implication. See [verification model](VERIFICATION_MODEL.md).
6. [Replay](REPLAY.md) can compile a supported concrete candidate and check
   the actual result against the entry and exit clauses. [Cargo replay](../cli/src/cargo_replay.rs)
   additionally compares a fresh code-generation capture. The original
   abstract path facts are never evidence of a concrete violation.

## Parallelism, persistence and diagnostics

The CLI orders ready functions deterministically and can run independent
preparation and checking work on a bounded Rayon pool. Each AnTT batch
contains up to 48 dependency-ready functions with independent declarations.
A [mode](VERIFICATION_MODEL.md#modes-and-proof-provenance) is fixed for
the entire dependency closure. Hybrid screens goals with the existing entry
query and excludes any function with a satisfiable negated goal from the
batch. Both fast and hybrid reuse this answer to skip an extra model probe,
then validate the solver's fresh SAT response and every returned binding.
A refusal invalidates the partial module. Remaining functions must pass a new
check. Tool failures in batching can trigger individual checks of the same
kind. Export and comparison use individual proofs.

The [private cache](../cli/src/cache.rs) stores successful Z3 results only.
Writers and cleanup take a short advisory lock on the private workspace
directory for replacement and removal. Parallel Linux writers can otherwise
observe the outgoing inode with zero links during an atomic rename. Readers
still require exactly one link, private permissions and the matching digest.
The lock is released before any compiler or proof work.
Compiler capture, dependency checks and symbolic execution run again. The
[artifact binding](../cli/src/binding.rs) instead compares the selected
function, compiler capture, exact problem and specification, followed by a
fresh kernel check. Neither cache nor artifact is an authentication system.

[Diagnostics](../cli/src/diagnostics.rs) carry status, obligations, selected
backend, dependencies, specification and source spans. The same results feed
human output, [JSON](../integrations/schema/verification-v1.schema.json) and
SARIF. [Editor and agent integrations](INTEGRATIONS.md) invoke the CLI and
compare its reports with reviewed contracts. No protocol handler or model
can grant a verification verdict.

### Inspect a translation

Use `cargo provably check --verbose` for a human-readable derivation of the
normalized obligations. Each goal lists its zero-based JSON index, location,
MIR path, facts and conclusion. Variable numbers distinguish repeated names.
The mathematical minus sign denotes integer subtraction. `nat_sub(a, b)`
denotes max(a − b, 0), `quot` truncates toward zero and `rem` uses that
quotient. Definedness checks appear as their own obligations. A goal without
an “open” label has no individual failure recorded. Rely on the verdict for
the whole function, especially after a timeout or a blocked entry check.

The ordinary text report separates compiled failures, possible inputs,
preconditions and trusted assumptions. When Z3 finds exactly one value
allowed by the exit specification at a replayed input, the report shows
that value alongside the observation. See [replay](REPLAY.md) for the
additional solver queries and limitations.

```sh
cargo provably check samples/valid.rs --format json --trace --no-cache > trace.json
```

Tracing is opt-in and requires JSON. The CLI attaches versioned inspection
data to each function that reaches obligation generation. A failed selection,
dependency block or rejected translation can leave a row without a trace.
The trace includes source positions, clauses, symbolic values and captured
control flow. Treat it as source material. Parse numeric literals using a
reader that preserves signed 128-bit integers.

* `body` contains the compiler capture, with blocks and source ranges.
  `inputs` counts the leading entry variables in `problem.vars`.
* `problem` is the validated raw mathematical problem. `normalized` is the
  problem used for checking. Goal numbers start at zero. The entry domain,
  facts, conclusion, kind and span can be examined independently.
* `paths[i]` is the sequence of MIR block indices visited up to goal `i`.
  Entry obligations have no blocks. An induction cut ends at the loop
  header. A path can have inconsistent facts. Only a valuation satisfying
  the facts activates the corresponding implication.
* Each `returns` record gives its path, scalar return expression when
  available and the range of exit goals from `first_goal` for `goal_count`
  entries. `poststate` pairs original mutable input names with raw scalar
  expressions for slots of fixed product shape. Observe sequence or map
  cells only within the modeled length or membership domain. Variable
  payload shapes and non-scalar returns are outside this projection.

The trace records what translation produced. It does not prove that all
paths were captured. Independent validation must compare these observations
with executable Rust, including paths which fail before reaching a return.

### Normalization boundary

`normalize::problem` processes a validated, complete problem before the
cache, both backend encoders and artifact comparison. It changes only
mathematical terms. It preserves the ordered lists of variables, entry
predicates, goals, premises and source locations. A guard on a division
inside `0 * (x / y)` therefore survives even if the product becomes zero.
Expression equality never supplies a missing range or definedness proof.

The pass folds constants only when representable, keeps signed subtraction
separate from natural subtraction, and treats logic division and remainder
at zero as 0 and the original dividend. These total functions are used only
with independent guards for partial operations. For example, the signed
identity `x - (x / y) * y = x % y` holds under truncation toward zero and
also under that totalization. A quotient of opposite terms is −1 except
at their shared zero. Adjacent closed integer ranges are joined only on the
same variable, with no gap. No assumed bounds or reachability facts are
used for these rewrites. The result is type-checked again.

This pass is trusted. The kernel checks a theorem about the normalized
problem. The trace retains both forms so independent interpreters can
check them even on the inactive side of a conditional. Recreate exported
artifacts when the problem or generated theorem changes.
