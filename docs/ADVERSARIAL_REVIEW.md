# Internal adversarial correctness review

This is a project-internal review conducted during development, including a separate reviewer agent. It is not an external audit. Tests exercise real compilation and a solver unless a rejection must precede compilation. The review criterion is whether a wrong function or missing obligation can yield an unconditional successful exit.

| Risk or minimized example | Observation and corrective action | Regression location |
| --- | --- | --- |
| Two Rust functions with the same name | The baseline proved both when compiled separately. The adapter now compiles one whole standalone unit or the selected Cargo root. | cli/tests/corpus.rs |
| Unsatisfiable u8 requirement such as x == 256 | The original implication was vacuous. The entry domain now requires an explicit SAT answer. | cli/tests/corpus.rs |
| Forged success by supplying a saved proof for another statement | Recheck regenerates terms, validates every named theorem and compares dependencies. The CLI can also compare the compiler capture and exact regenerated problem. | cli/src/antt/tests.rs and cli/tests/artifacts.rs |
| Calling a failed helper or giving two different calls the same result | The scheduler blocks the first and assigns fresh, constrained values to the second. An abstract result inconsistent with the executable is not a replay. | cli/tests/corpus.rs and cli/tests/cargo.rs |
| Non-decreasing continue, wrong loop entry, break to a bad return or recursion with a false base | Check every back edge, progress and exit independently. A mutated invariant can yield an abstract countermodel without an actual input failure. | cli/tests/induction.rs and cli/tests/adversarial.rs |
| Clobbered mutable slot, open invariant across a call, unexpected active variant | Track reborrows by place, check invariants on calls and guard payloads by tags. | cli/tests/state.rs |
| Standalone raw cfg attributes, nested markers or invalid derive placement | Reject unprocessed attributes, validate marker sites and parse derive paths. Strip a single UTF-8 BOM before indexing byte spans. | cli/tests/soundness_review.rs |
| An ordinary documentation comment injected a false restriction into verification | Check compiler expansion origin in Cargo. Reserve the marker namespace and reject original marker docs in standalone mode. | cli/tests/soundness_review.rs |
| Macro substitution silently changed grouping | A macro fragment containing x + 1 in a multiplication lost its parentheses when printed. An incorrect function passed. Make invisible groups explicit in both procedure markers and invariant extraction. Test correct and incorrect functions in the same crate. | cli/tests/soundness_review.rs and driver/tests/capture.rs |
| Logical slice length silently restricted by a finite execution model | Quantify over the machine length domain and require a separate proof that each access lies within the modeled prefix. Test a loop that can leave the prefix. | cli/tests/soundness_review.rs |
| Signed minimum, remainder, mixed-width casts and 128-bit raw switch values | Exercise both extrema and signed bit patterns against compiled Rust. Represent 2^128 as an expression rather than host arithmetic. | cli/tests/wide.rs and cli/tests/corpus.rs |
| Out-of-range shift count whose low bits happen to be legal | Require a range check on the original integer, including negative and full-width counts. Compare every legal byte and 16-bit shift against Rust. | cli/tests/bits.rs and cli/src/execute/bits/tests.rs |
| An undefined quotient, missing payload or out-of-bounds observation in a specification | Emit separate domain goals. A partial requirement cannot justify itself. An existential witness cannot excuse an undefined different instance. | cli/tests/definedness.rs and cli/tests/quantifiers.rs |
| A nested pure definition changes while the outer source stays fixed | Store each checked definition in its caller's record and compare with the dependency report. Reject cyclic definitions and bound duplicated expansion. A failing debit prevents a settlement proof. | cli/tests/logical_calls.rs and integrations/tests/test_live.py |
| Two different libraries share a name or a previously verified helper changes | Require exact compiler linkage and a current verified dependency before reuse. Recheck the same selector for i686 and x86-64. | cli/tests/cargo.rs |
| A recursive reference type expands without bound during compiler extraction | Stop at unsupported reference fields. Verify that an independent annotated function in the same crate can still be checked. | cli/tests/generics.rs |
| A stale installed verifier survives a source change with an old modification time | Build the CLI and adapter with Cargo checksum freshness and verify staged bytes and a real proof before activation. Exercise backdated changes in a disposable installation. | scripts/install.sh and scripts/test-install.sh |
| A successful JSON row includes an unresolved goal | Reject that report in both the versioned schema and the agent bridge. Check real failed goal indices against the source span. | integrations/schema/test_reports.py, integrations/tests/test_bridge.py and cli/tests/spans.rs |

## Repeat the review

After installing the compiler components, i686 standard library and proof tools, run the following commands at the repository root.

```sh
cargo test --locked -p cargo-provably --test soundness_review --test adversarial --test wide -- --include-ignored
cargo test --locked -p cargo-provably --test corpus --test state --test induction -- --include-ignored
cargo test --locked -p cargo-provably --test artifacts --test cargo -- --include-ignored
cargo test --locked -p cargo-provably --test definedness --test logical_calls --test quantifiers --test bits --test generics -- --include-ignored
cargo test --locked --manifest-path driver/Cargo.toml -- --include-ignored
```

## Risks to revisit

* Check each newly admitted compiler operation in isolation and in combination with moves, path joins and early returns. Audit any special-case translation against the corresponding pinned standard library source.
* Test changes to features, cfg, tool versions, driver schema and transitive contracts with a warm cache. An attacker with write access as the invoking user is outside the cache threat model.
* Revisit statement encoding and native arithmetic at every AnTT upgrade. Both kernels consume definitions translated by the same toolchain.
* Extend coverage of hygienic identifiers, generated types, macros and generic instance resolution. A verified set of concrete instantiations cannot establish a theorem for every type or trait implementation.
