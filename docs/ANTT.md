# AnTT integration notes

These notes apply to [Rattle revision 3237c149](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt) only. Paths below are relative to its `antt/` workspace. The upstream README calls this a research preview. Review the pin again before changing it.

## Building and embedding

Use `bash scripts/bootstrap.sh` at the Provably root. The bootstrap also builds the compiler adapter and installs a pinned Z3 binary with Python 3 and pip. It checks the SHA-256 of the downloaded Rattle archive, Z3 wheel and executable. Reuse requires the existing AnTT source to match a fresh extraction. The generated tool inventory can be checked with `(cd target/tools && sha256sum --check --strict provably-tools.sha256)`. This detects accidental changes and does not authenticate custom binaries.

The AnTT binaries are a stand-alone build of `antt` and `antt-core` with the upstream lockfile. Linux x86-64, rustup, the pinned nightly and a C compiler for mimalloc are the tested setup. Upstream estimates about 9 GiB of RAM. The release profile in **AnTT's own workspace root** enables overflow checks and retains debug assertions for `antt-appendvec`. Keep both settings and avoid environment or Cargo config overrides. Upstream warns that wrapping checker arithmetic can yield proofs of falsehood. Replacing the binaries or library mount with local builds makes their provenance and settings the operator's responsibility.

| Interface at this revision | Practical implication |
| --- | --- |
| `antt_elab::session::check_project` and `check_library` in `crates/antt-elab/src/session/checks.rs` | A future in-process worker could inspect declaration reports, axioms, cache write failures and modules loaded on trust. A host must control resolver inputs, process limits and session lifetime. |
| `antt_elab::build::Builder`, `session::entry::Entry::submit` | Name tables and explicit binder IDs avoid reparsing printed syntax. The entry documentation says a submitted module leaves **no checked-module artifact** in the cache. An independent recheck would require another export path. See `crates/antt-elab/examples/builder_fuzz.rs`. |
| `antt_elab::plugin::Plugin` | Allows host-provided syntax, modules and tactics. A host must track the inputs and dependency information of every expansion. This enlarges the source-to-statement trust boundary. |
| `antt-terms`, `antt-judge`, `antt-tactics` | The first contains session-specific arena handles and syntax. The second exposes `Door` and `Kernel` for finished terms. Native tactics in the third operate with elaboration and value contexts. A raw term ID has meaning only in its own session. |
| `antt report --declared src` then `antt-core --allow-native-ext nat --show NAME CACHE` | A fresh directory yields whole-module files for a second check with no linked elaborator. The CLI isolates crashes and preserves a human-readable input. No full Rattle compiler is needed. |

The external process boundary also avoids imposing AnTT's workspace profiles on clients that depend on the marker crate. Direct embedding requires the host workspace to replicate those profiles.

## What a check means

1. Generate a closed collection of declarations under controlled names with explicit imports. A fresh absolute `ANTT_CACHE_DIR` and private project isolate every run. Check the **directory**. A file check need not leave an artifact for the file itself.
2. `antt report --declared -j 1 src` runs the same project checker as `antt check` and emits JSON. Provably checks its verdict, declaration names and counts, module verification flags, absence of assumed items and absence of cache reuse. This checker uses the main kernel in `kernels/judge`. A tactic failure means the chosen search did not prove the goal. Candidate assignments can ignore hypotheses or assign inconsistent values to arithmetic subterms. They need independent validation before being presented as failures of Rust code.
3. `antt-core` reads whole `.oantt` files using the second kernel in `kernels/proved` by default. Status 0 requires every requested name to be present and all read items to pass, subject to the upstream limits for unused sealed bodies. A limit, rejection, missing file or malformed tool response is insufficient. No user axioms, holes, interface files or linked steps are required here.
4. The second check alone cannot establish that a file came from this source or that the generated proposition describes the program. Trust still includes contract extraction, compilation and translation, path and obligation coverage, the statement elaborator, file I/O and serialization, the kernel implementations, native arithmetic, allocators and the Rust toolchain. Both checks share components. A core recheck is not an external audit.

Consult [the core checker manual](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/core-checker.md) for the exact verdict. Upstream describes an unpublished Lean proof for translated rules of the second kernel, restricted to complete axiom-free inputs for its model result. It does not establish soundness of the surrounding program, generated statements or this verifier. See `docs/kernel/proved.md`. In particular, `docs/native-extensions.md` says the kernel does not compare a native operation's Rust result with the module's defining equations. The `nat` extension and its arbitrary-precision implementation are trusted.

## Known limitations

- [The upstream soundness record](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/soundness-record.md) and `docs/what-accepted-says.md` describe stale accepted results from retained caches and linked builds, incomplete discovery through deep paths or links, changes to implicitly elaborated axioms, and name or operator resolution mistakes. Several ledger entries concern older implementations. Never share a mutable cache between checks, load external interface files for final proofs, or change sources, mounts or outputs while a check is running.
- Native `ℕ` subtraction truncates at zero. Native `n / 0` returns zero and `n % 0` returns `n` (`crates/antt-native/modules/Nat.antt`). A Rust division needs a separate nonzero-divisor obligation. Machine arithmetic also needs bounds, including the signed minimum divided or remaindered by negative one.
- `omega` handles linear arithmetic, can normalize some products and can split on truncated subtraction. Products of two unknowns can remain independent atoms. `grind` can exploit order information about products and equalities. `first_of` can try other tactics such as `simp` when a tactic refuses. Resource bounds and incompleteness still apply. See `docs/primer-tactics.md`.
- At this revision `ring` and `linarith` are library proof functions, not built-in tactics. See `docs/primer.md` §6.3 and `lib/README.md` under the solver library. They require the relevant algebraic structures and reification. Importing a field solver does not justify interpreting truncated subtraction as a group operation.

## Encoding the verification conditions

Each goal has its own universally quantified inputs and hypotheses. All theorem names, variables and hypothesis names are generated from indexes. AnTT never executes user-authored Rust text.

* An unrestricted integer uses two naturals `x,n` with value `x − n`. Every integer has such a representation. When `0 ≤ x` is an explicit conjunct of this goal's facts, a single natural suffices and the lower bound stays in the statement. Conditions inside a disjunction or another goal do not count.
* Compare `a − b` and `c − d` by comparing `a + d` and `c + b`. Addition is componentwise. Negation swaps components. Multiplication distributes with like signs positive. Only the explicit `NatSub` operator truncates a difference at zero.
* Before division, normalize each pair to `(max(x − n, 0), max(n − x, 0))`. At most one component of a normalized pair is positive. Sum the two same-sign natural quotients for the positive component, and the opposite-sign quotients for the negative component. A divisor component of zero contributes zero. Take remainders of each normalized dividend component by the divisor magnitude. This gives Rust's rounding and remainder sign. Both operators are total in the logic. Rust's panic cases require separate verification conditions.
* Boolean inputs use zero for false and positive naturals for true. A predicate's distance is zero precisely when true. For non-strict order it is the truncated difference of the operands, for strict order that difference with one added to the left operand, and for equality the sum of both truncated differences. Distances add for conjunction and take the minimum for disjunction. Subtracting a distance from one with truncation gives a zero-or-one indicator for conditional expressions.
* Each statement uses `first_of` with `omega` and `grind`. If an equality is in scope, the generated proof tries `simp` with that hypothesis first. When any tactic refuses, no partial bundle is certified. The final core recheck passes `--show` for **every** goal. No external solver result substitutes for a failed kernel check.
* Generation rejects expansion beyond 64 KiB per arithmetic term, 4 MiB per generated module, 1,024 variables or 4,096 obligations. The compiler adapter and symbolic executor also have independent bounds. A refusal at any bound cannot yield a proof.

## Stored proofs

An export is for a single verification problem. Use an empty or new directory. `problem.json` is the input including typed variables, assumptions, goals and spans. `Lib.antt` is the readable translation. `core/` contains whole, checked `.oantt` modules. `manifest.json` records the compatible pin, native extension, goal count and checksums. The bundle does not include incremental records.

`cargo provably recheck DIR` verifies integrity, regenerates the AnTT source from the stored conditions, runs a fresh check, rechecks both sets of whole modules using the proved kernel and compares the resulting lists of statements and their dependencies. This deliberately requires the installed AnTT tools and library. A checksum alone is insufficient because an unrelated theorem could have the same name. Rechecking proves the **stored implications**. It neither establishes satisfiability of assumptions nor verifies a current Rust program against those implications. Rerun the project verification for that. Treat bundles as trusted inputs and keep them immutable during a run.

To inspect a theorem manually, for example the first one, use the following after setting `ANTT` to the absolute path of the pinned build.

```sh
"$ANTT/target/release/antt-core" --kernel proved --allow-native-ext nat \
  --show provably.goal0 DIR/core
```
