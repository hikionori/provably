# Engineering decisions

## 2026-12-22

* Preserve the nightly pin and use a separate rustc_driver adapter for structured MIR. This keeps compiler churn outside the CLI. Charon offers useful structured output but currently requires a different nightly. A syn-only interpreter would have to reconstruct type inference, imports and overloads. Retain textual MIR only as a regression reference.
* Keep AnTT out of process. The pinned session builder does not emit artifacts for submitted modules. A private fresh project per problem retains the core recheck and avoids known stale-cache issues. Do not link the Rattle compiler.
* Make integer and boolean verification conditions independent of tactics. Keep Z3 explicit as a second proof engine and as a feasibility and witness tool. Never use a fallback to change a requested proof guarantee.
* Start with finite products and nonescaping loans, as described in [ownership](OWNERSHIP.md). Reject operations without a model.
* Keep the library, macros, CLI and compiler adapter small. Split further only where it clarifies a real dependency boundary.
