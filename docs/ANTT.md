# AnTT integration notes

These notes apply to [Rattle revision 3237c149](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt) only. Paths below are relative to its `antt/` workspace. The upstream README calls this a research preview. Review the pin again before changing it.

## Building and embedding

Use `bash scripts/bootstrap.sh` at the Provably root. The two binaries are a stand-alone build of `antt` and `antt-core` with the upstream lockfile. Linux x86-64, rustup, the pinned nightly and a C compiler for mimalloc are the tested setup. Upstream estimates about 9 GiB of RAM. The release profile in **AnTT's own workspace root** enables overflow checks and retains debug assertions for `antt-appendvec`. Keep both settings and avoid environment or Cargo config overrides. Upstream warns that wrapping checker arithmetic can yield proofs of falsehood. Replacing the binaries or library mount with local builds makes their provenance and settings the operator's responsibility.

| Interface at this revision | Practical implication |
| --- | --- |
| `antt_elab::session::check_project` and `check_library` in `crates/antt-elab/src/session/checks.rs` | A future in-process worker could inspect declaration reports, axioms, cache write failures and modules loaded on trust. A host must control resolver inputs, process limits and session lifetime. |
| `antt_elab::build::Builder`, `session::entry::Entry::submit` | Name tables and explicit binder IDs avoid reparsing printed syntax. The entry documentation says a submitted module leaves **no checked-module artifact** in the cache. An independent recheck would require another export path. See `crates/antt-elab/examples/builder_fuzz.rs`. |
| `antt_elab::plugin::Plugin` | Allows host-provided syntax, modules and tactics. A host must track the inputs and dependency information of every expansion. This enlarges the source-to-statement trust boundary. |
| `antt-terms`, `antt-judge`, `antt-tactics` | The first contains session-specific arena handles and syntax. The second exposes `Door` and `Kernel` for finished terms. Native tactics in the third operate with elaboration and value contexts. A raw term ID has meaning only in its own session. |
| `antt check src` then `antt-core --allow-native-ext nat --show NAME CACHE` | A fresh directory yields whole-module files for a second check with no linked elaborator. The CLI isolates crashes and preserves a human-readable input. No full Rattle compiler is needed. |

The external process boundary also avoids imposing AnTT's workspace profiles on clients that depend on the marker crate. Direct embedding requires the host workspace to replicate those profiles.

## What a check means

1. Generate a closed collection of declarations under controlled names with explicit imports. A fresh absolute `ANTT_CACHE_DIR` and private project isolate every run. Check the **directory**. A file check need not leave an artifact for the file itself.
2. `antt check` uses the main kernel in `kernels/judge`. A tactic failure means the chosen search did not prove the goal. Candidate assignments can ignore hypotheses or assign inconsistent values to arithmetic subterms. They need independent validation before being presented as failures of Rust code.
3. `antt-core` reads whole `.oantt` files using the second kernel in `kernels/proved` by default. Status 0 requires every requested name to be present and all read items to pass, subject to the upstream limits for unused sealed bodies. A limit, rejection, missing file or malformed tool response is insufficient. No user axioms, holes, interface files or linked steps are required here.
4. The second check alone cannot establish that a file came from this source or that the generated proposition describes the program. Trust still includes contract extraction, compilation and translation, path and obligation coverage, the statement elaborator, file I/O and serialization, the kernel implementations, native arithmetic, allocators and the Rust toolchain. Both checks share components. A core recheck is not an external audit.

Consult [the core checker manual](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/core-checker.md) for the exact verdict. Upstream describes an unpublished Lean proof for translated rules of the second kernel, restricted to complete axiom-free inputs for its model result. It does not establish soundness of the surrounding program, generated statements or this verifier. See `docs/kernel/proved.md`. In particular, `docs/native-extensions.md` says the kernel does not compare a native operation's Rust result with the module's defining equations. The `nat` extension and its arbitrary-precision implementation are trusted.

## Known limitations

- [The upstream soundness record](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/soundness-record.md) and `docs/what-accepted-says.md` describe stale accepted results from retained caches and linked builds, incomplete discovery through deep paths or links, changes to implicitly elaborated axioms, and name or operator resolution mistakes. Several ledger entries concern older implementations. Never share a mutable cache between checks, load external interface files for final proofs, or change sources, mounts or outputs while a check is running.
- Native `ℕ` subtraction truncates at zero. Native `n / 0` returns zero and `n % 0` returns `n` (`crates/antt-native/modules/Nat.antt`). A Rust division needs a separate nonzero-divisor obligation. Machine arithmetic also needs bounds, including the signed minimum divided or remaindered by negative one.
- `omega` handles linear arithmetic, can normalize some products and can split on truncated subtraction. Products of two unknowns can remain independent atoms. `grind` can exploit order information about products and equalities. `first_of` can try other tactics such as `simp` when a tactic refuses. Resource bounds and incompleteness still apply. See `docs/primer-tactics.md`.
- At this revision `ring` and `linarith` are library proof functions, not built-in tactics. See `docs/primer.md` §6.3 and `lib/README.md` under the solver library. They require the relevant algebraic structures and reification. Importing a field solver does not justify interpreting truncated subtraction as a group operation.
