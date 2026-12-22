# Engineering decisions

Decisions recorded on 2026-12-22 apply to the experimental branch. Reconsider
them when compiler pins, language coverage or proof guarantees change.

| Decision | Evidence and consequences |
| --- | --- |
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
