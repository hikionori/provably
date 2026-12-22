# How to interpret the limits of a proof

A green result concerns the generated obligations for specific compiler
bodies, configurations and input contracts. Before relying on it, review
the signature, every restriction on the input domain, the dependencies,
the evidence type and the excluded functions. The [support guide](SUPPORTED_RUST.md)
lists useful starting points. The [trust model](TRUST_MODEL.md) describes
the assumptions that could affect even a successful check.

## Common surprises

| Situation | Consequence | What to do |
| --- | --- | --- |
| A project builds without running Provably | Static annotations have no runtime enforcement. | Add an explicit verification step in CI. Test obligations at boundaries with unverified callers. |
| Only a function was selected | The report covers its dependencies and contributing targets. Other functions may still be incorrect. | Read `--coverage`. Run workspace checks on each required feature set and target. |
| Every allowed input is excluded | Unsatisfiable entry requirements block verification with PV0006. A very narrow satisfiable domain can still omit intended use cases. | Check boundary examples against the specification itself. Keep an independently reviewed contract baseline. |
| A subtraction is negative | An unsigned-only specification truncates infix subtraction at zero. Executable Rust subtraction still needs an underflow proof. | Use `math_sub` or `nat_sub` to make the logical operation explicit. |
| A field temporarily violates an invariant | The owner invariant applies at typed boundaries. A reference to a single scalar has no knowledge of the parent. | Check the enclosing owner at entry, calls and exit. Use frames to constrain unrelated updates. |
| A call changes a value under a loop | The induction cut may forget facts about every mutable input. A weak summary can admit states that Rust never reaches. | Prove a sufficient invariant and callee postcondition. Confirm any failure independently. |
| A vector has length 17 | Only the first 16 elements are represented. Length 17 and index 16 alone cannot establish a panic. | State the actual intended range of observation or use a supported full fixed array. Keep requirements faithful to the API. |
| A mathematically true contract remains `Unknown` | Search is incomplete. For example the [eight-test control](../validation/review/proofs/README.md) exceeds the seven-split AnTT strategy. | Inspect `--verbose`, simplify the implementation or add a proved lemma. A fast proof carries solver assurance only. |
| A model lacks a compiled reproduction | The cause may be a proof guard, a loose summary, an unreachable inductive state or unsupported replay. | Keep it `Unknown`. Check [eligibility and limits](REPLAY.md). Replay tries at most four models from distinct open goals. |
| A saved proof rechecks after editing the Rust code | `recheck` covers the stored mathematical problem. | Run `check … --against DIR` on the selected source and keep the toolchain, command and dependency reports with the evidence. |

## Scope and platform

- The tested installation host is Linux x86-64. The audit exercises selected
  i686 cases using an emulated process and a separate sysroot. Host replay
  does not validate arbitrary cross-compiled binaries. The toolchain and
  compiler adapter are pinned. There is no compatibility promise for a new
  nightly, tool version, proof format or older editor client.
- Compiler capture uses a specific Cargo configuration and MIR after
  mandatory compiler transformations. Macros, build scripts, target cfg,
  feature unification and build profiles can change what runs. Test suites,
  examples, unselected targets and third-party crates outside the selection
  do not automatically receive proofs.
- Only recognized safe operations have verification rules. No general
  theorem covers unsafe code, concurrency, unwinding, custom destructors,
  allocation failure, resource exhaustion or side effects outside the model.
  Termination arguments assume enough stack and memory.
- Rust supplies borrow checking. The supported nonescaping loans have stable
  places. There is no general model of address identity, escaping aliases,
  nested references or interior mutation. Standard library operations use
  the specific summaries in [collections](COLLECTIONS.md).
- Generic proofs apply to observed concrete instances. Finite quantifiers,
  represented sequence elements and bounded test oracles have explicit
  domains. The induction rule for accepted loops checks entry, preservation
  and descent for arbitrary admitted iterations.
- The installer, solver cache and artifact manifests assume a trusted user
  account and stable inputs. They provide integrity checks against accidental
  changes. They do not authenticate an untrusted checkout, workflow or tool.

## Residual soundness risk

Both backends consume the same term translation. A missing safety edge,
misidentified declaration, mistranslated loan or incomplete set of goals can
affect both. Even strict proofs depend on Z3 for entry feasibility and the
pinned AnTT implementation for kernel checking and native arithmetic. The
two AnTT checks share code. [Known upstream qualifications](ANTT.md)
include cache behavior, trusted primitives and the need for overflow checks.

[Finite translation validation](../validation/correspondence/README.md)
tests the relation between execution and the generated obligations on
selected programs. [The audit](SOUNDNESS_AUDIT.md) also tests generated
correct and deliberately wrong bodies. Neither establishes the correctness
of the translator in general. No independent external audit has occurred.
See [release gates](RELEASE_READINESS.md) and [reporting a suspected false
proof](../SECURITY.md).
