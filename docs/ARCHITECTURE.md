# Architecture

At the original PR head, syn extracts strings, rustc emits text for a single stripped function, and a regex interpreter generates AnTT directly. See [decisions](DECISIONS.md) for why the replacement separates these responsibilities.

The target flow uses two representations.

1. The compiler adapter produces a typed control-flow graph, with machine types, locals, explicit places, operations, source spans and resolved calls. Only the adapter needs compiler-private dependencies. Rust accepts the input before any verification verdict.
2. Symbolic execution produces a backend-neutral problem. Variables are indexed integers or booleans. Every verification condition carries a source, path assumptions, a claim and its reason. Backend serializers cannot interpret Rust syntax or invent assumptions.

A registry orders functions by direct dependencies. Unknown targets, unsupported MIR, resource exhaustion and verification failures are distinct from success. Project discovery selects targets and must account for every selected target. The CLI presents the same results to human and structured consumers. Rechecking a saved mathematical problem cannot establish that a new checkout still lowers to that problem.

Keep the original textual path for regression testing while validating the structured adapter. No silent downgrade on adapter failure.
