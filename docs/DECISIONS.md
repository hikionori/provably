# Engineering decisions

Decisions recorded on 2026-12-22 apply to the experimental branch. Reconsider
them when compiler pins, language coverage or proof guarantees change.

| Decision | Evidence and consequences |
| --- | --- |
| Default to strict proof checking and expose fast and hybrid explicitly | A fast success trusts Z3. Hybrid screens goals for countermodels but still requires a fresh checked AnTT proof for every success. Screening adds work on true obligations. It can avoid proof attempts on false goals. The [workload comparison](BENCHMARKS.md) keeps these outcomes and costs separate. |
| Normalize mathematical formulas after generating safety conditions | Rewriting Rust before checking operand evaluation could erase a panic. The [trace study](../validation/correspondence/README.md) compares raw and normalized terms against independent models. The [audit](SOUNDNESS_AUDIT.md) preserves the original defects as negative and positive controls. |
| Isolate rustc_driver in a separate workspace | The pinned compiler exposes typed MIR, HIR attribute origins and resolved identities together. Compiling a function in isolation accepted duplicate definitions at the initial PR head. The [frontend review](FRONTEND.md) explains Charon's different nightly and the remaining costs of tracking compiler internals. |
| Keep two internal representations | Machine types and places belong to the program capture. Integer and Boolean formulas belong to the proof problem. Both engines use identical path and safety obligations. New crates can wait until a separate consumer or version boundary needs one. |
| Run AnTT out of process | The inspected session submission API leaves no independently recheckable module. A private project per proof attempt or independent batch supports both the declaration report and the core checker. Native checks for 126 corpus cases took seven project launches after batching. Partially refused modules are discarded. No full Rattle compiler is needed. See [AnTT](ANTT.md). |
| Use Z3 for feasibility and candidate search even with AnTT | A prover accepting an implication under contradictory assumptions made the original checker vacuous. Require positive entry satisfiability. Only explicit Z3 mode can accept a proof on SMT evidence alone. |
| Require concrete evidence before reporting Disproven | A modular result can be allowed by a weak summary and never produced by the compiled function. Replay requires an eligible scalar return and reconstructible inputs. Other failures retain their open obligations. |
| Verify dependencies in the current run | A cache key may stay unchanged when an implementation stops meeting its contract. Rebuild the graph, validate identities and require each dependency to pass before consulting a caller's cache. |
| Use value semantics for nonescaping loans | Rust checks lifetime and aliasing validity. The verifier follows stable places and fresh poststates. Returned loans require additional identity and region machinery. See [ownership](OWNERSHIP.md) for the comparison with Rattle, Creusot and Aeneas. |
| Prove loop induction and expose finite domains | A loop requires initiation, preservation and descent. Logical quantifiers expand exactly over declared finite ranges. A represented sequence prefix imposes an explicit access obligation and never silently restricts input lengths. |
| Specialize before verifying generics | Rust resolves static trait calls and associated types for observed instances. The verifier can check inherited contracts there. A parametric theorem needs a different abstraction. |
| Keep the review baseline outside the proof engine | Exact contracts, logical definitions and target selections can change while every current proof passes. A protected baseline makes those edits visible. Only an independent reviewer can authorize an intentional specification change. |
| Install a versioned local bundle | The tools have independent source trees, pins and licenses. Use checksum freshness on upgrades, compare the installed inventory and run a real proof before activation. Crates and public binaries remain unpublished. |

## Other Rust verification approaches

These comparisons use the linked project READMEs. We did not build these
tools or test interoperability with them.

| Project | Relevance to Provably | Next comparison |
| --- | --- | --- |
| [Verus](https://github.com/verus-lang/verus/blob/462108d3a767b9538586c705bf3e5b523518f6b8/README.md) | Solver-backed specifications for a Rust subset provide a useful point of comparison for contract automation. Provably keeps its static contracts in Rust attributes and exposes the proof backend on each result. | Compare the obligations for a checked withdrawal and an invariant-preserving update, including machine overflow. |
| [Flux](https://github.com/flux-rs/flux/blob/94a22733fc198adc88b5f84855c2846dea4874d6/README.md) | Refinement types offer a way to carry value constraints through function interfaces. Provably currently checks an explicit precondition at each call and instantiates the verified postcondition on a fresh result. | Compare how each interface communicates a nonzero divisor and how a violation is reported to the caller. |
| [Kani](https://github.com/model-checking/kani/blob/8ce0d94a9885348d4df3b84a1e7a0c5c44ba6995/README.md) | Bit-precise model checking could provide an independent comparison for the mathematical encoding of machine values. | Start with signed division, truncating casts and boundary shifts in the finite differential corpus. Record any bounds and replay disagreements against compiled Rust. |

These comparisons would test the translation. A result from another verifier
does not discharge an AnTT obligation or replace its independent core check.
