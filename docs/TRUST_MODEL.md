# Trust model

A successful result is conditional on the input satisfying the function's
reported assumptions, including applicable type invariants. It concerns one
compiler capture and its admitted execution model. An incorrect translator
can connect a valid theorem to the wrong Rust behavior. The project has had
an [internal correctness review](ADVERSARIAL_REVIEW.md). It has no independent
external audit or theorem establishing correspondence to machine code.

## What a user must trust

| Boundary | Why it matters |
| --- | --- |
| Source, specification and selection | A weak postcondition can be true of an incorrect product. A function filter, a Cargo feature or a target triple limits the claim. Review the selected and omitted functions and every explicit assumption. |
| Compilation | Trust Cargo resolution, build scripts, macros, rustc's type and borrow checks, MIR transformations, effective flags, target data layout and the adapter's extraction and identity checks. A success does not cover a separately built release or another target. |
| Operational semantics | Trust the rules for places, aliases, arithmetic, panic edges, moves, induction, call substitution, reachability and identification of standard library operations. [Collection summaries](COLLECTIONS.md) and [range iterators](FRONTEND.md) use the pinned library's specified behavior. Their implementation bodies are outside the proofs. |
| Mathematical translation | Trust contract parsing, variable binding, definedness and range obligations, obligation coverage, [normalization](ARCHITECTURE.md#normalization-boundary), integer encoding and backend serialization, including the finite selector and polynomial translations. Neither engine can detect an omitted Rust obligation. |
| Feasibility and witnesses | Every new check uses Z3 for entry consistency. A successful SMT answer is trusted for that query. Replayed results also depend on the compiler, harness, captured values, execution environment and the postcondition evaluator. |
| Tool environment | Keep the working tree, dependency graph, compiler, proof tools, libraries and relevant environment immutable during a check. Checksums and installation manifests catch accidental drift. They provide no protection from a party able to replace the tools, metadata or account. |

The model assumes well-formed inputs from safe Rust, valid exclusive loans,
sequential execution and sufficient time, memory and stack for the program.
Allocator failure, user destructors, panic recovery, concurrent mutations and
unsafe behavior are outside the admitted fragment. Review external callers,
which are responsible for preconditions and invariant validity at entry.
`#[assumes]` is visible in the report and restricts the theorem. A verified
caller must prove it just like an ordinary requirement. No additional user
axiom is inserted into AnTT.

## Proof paths

**AnTT.** A fresh private project and cache are created for each proof
attempt. The main checker must report precisely the requested declarations.
The verifier checks module and dependency information and asks `antt-core`
to recheck the complete accepted artifacts and every requested theorem. A
partially refused module grants no successes. Both kernels share supporting
infrastructure. Trust includes elaboration, definition and import resolution,
the parser and object representation, native naturals, arithmetic routines,
the core checker and the interfaces between these components.

The pinned research preview records issues involving stale caches, linked
builds, implicit axioms and discovery. Preserve the upstream release overflow
checks and required debug assertions. Wrapping arithmetic in the checker
can invalidate the result. No external solver answer replaces a failed AnTT
proof. See [AnTT evidence and limitations](ANTT.md), including what the
second kernel checks and its limits on native operations and sealed bodies.

**Z3.** Fast mode (`--mode fast` or `--backend z3`) additionally trusts the SMT solver to refute
each negated goal. It does not produce a core-checked proof. Successful Z3
entries can be reused only after fresh compilation, dependency validation and
regeneration of the identical problem under the same executable digests.
The cache assumes a trusted account. Use `--no-cache` for independent checks.
The [Cargo guide](CARGO.md#incremental-z3-checks) gives its location and scope.

**Hybrid.** A satisfiable negated obligation suppresses the AnTT attempt
for that function and enables candidate search. A spurious answer can
prevent success. Neither an unsatisfiable nor an inconclusive screen can
grant a proof. Every hybrid success follows the full AnTT path. The
reported `backend` identifies the requested proof engine. Check
`provenance` for the evidence actually obtained, including on failures.
An optional required return value on a replay is inferred by Z3 in
every mode.

**Stored evidence.** `recheck DIR` rechecks the saved mathematical bundle.
It does not verify the current Rust checkout or re-establish the feasibility
of its reported inputs. Use `check ... --against DIR` to compile the selected
subject again, check its dependencies and domain, compare the regenerated
problem and binding, and recheck the proof. Files are unsigned. L5 identifies
that subject's recheckable evidence. Dependency reports remain separate. Archive the source revision, feature selection, targets, commands,
tool pins and complete report alongside any exported evidence.

## Safe operation and review

Cargo executes build scripts and procedural macros. A standalone check may
execute compiled Rust by default when investigating a counterexample. Use
`--no-replay` to disable this step. Cargo replay requires `--replay` and an
eligible host library. Neither switch makes Cargo a sandbox. Use disposable
isolated environments without credentials for untrusted projects.

A review guard compares full specification records, including logical
definitions and Cargo configuration. Protect both the approved baseline and
the workflow that reads it. A contributor able to replace the baseline and
verifier together can bypass a local comparison. AI suggestions are ordinary
candidate edits and receive the same checks. Runtime tests, finite enumeration
and performance measurements provide additional evidence and never promote
a static or kernel verdict.
