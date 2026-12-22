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
A refusal invalidates the partial module. Remaining functions must pass a new
check. Tool failures in batching can trigger individual checks of the same
kind. Export and comparison use individual proofs.

The [private cache](../cli/src/cache.rs) stores successful Z3 results only.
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
