# Roadmap and acceptance gates

Versions identify engineering goals. See [implementation status](IMPLEMENTATION_STATUS.md) for evidence. An exposed attribute, command or type alone does not satisfy a gate.

| Gate | Required evidence before completion |
| --- | --- |
| 0.1 Core | Typed program and predicate IR, checked arithmetic and casts, path coverage, feasibility, assertions, source diagnostics and replay tested against compiled Rust |
| 0.2 Calls | Resolution by compiler identity, fresh results, precondition and postcondition substitution, dependency invalidation and recursive SCC policy with failure propagation |
| 0.3 Cargo | No silently empty target selections, package/feature/module tests, reproducible tool provisioning, resource limits, parallel and incremental checking |
| 0.4 Data | Product and sum layouts, field mutations, constructors, methods, invariants at boundaries, snapshots, frames and Option/Result |
| 0.5 Ownership | Documented aliasing, reborrow, lifetime, partial move and destruction rules with counterexamples outside the admitted fragment |
| 0.6 Induction | Initiation, preservation, exit and termination obligations, collections, quantification, logical domains, explicit distinction from unrolling |
| 0.7 Abstraction | Generics, inherited specifications, pure functions and trait refinement proofs for every implementation |
| 0.8 Proofs | AnTT proof export and recheck, tactic selection, hints, lemmas, ghost state, explicit SMT provenance, assumption and dependency reports |
| 0.9 Workflow | Versioned JSON, SARIF, CI, editor and agent workflows, signed-off specification comparison, reviewed witness regressions |
| 1.0 Stability | Published semantics and compatibility policy, audited coverage, differential and mutation suites, reproducibility and release checklist |

Prioritize incorrect successes over broader acceptance. Every change needs a positive example, a failing mutation and rejection tests for unsupported neighbors. The branch remains experimental until each gate has specific evidence. Do not publish from this workstream.

## Evaluation order

Use [the current matrix](IMPLEMENTATION_STATUS.md) for the implemented subset
of each gate. First reproduce the [validation suite](VALIDATION.md), then
check the [adversarial regressions](ADVERSARIAL_REVIEW.md). Review a proposed
expansion against the [verification model](VERIFICATION_MODEL.md) and
[trusted components](TRUST_MODEL.md). A changed compiler or proof tool needs
fresh compatibility evidence even when all public attributes are unchanged.
The [release checklist](RELEASE_READINESS.md) tracks stabilization separately
from feature work. See [migration](MIGRATION.md) before reusing old artifacts
or reviewed contracts.
