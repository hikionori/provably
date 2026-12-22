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

### Sharing a fresh session across ready functions

The scheduler can submit up to 48 independent functions in one project after their dependencies pass and each function's entry conditions are checked. It skips batching for export and `--against`. Each closed theorem keeps its own variable table and hypotheses. The encoder assigns consecutive names and records a pair of function index and local goal index for each declaration.

* An accepted project requires a whole-module recheck with `--show` for **every** declaration.
* A rejected project supplies only refusal locations. No declaration in it counts as verified. The verifier rebuilds all functions with no refusals in a fresh project and runs both kernel checks. Functions eligible for a polynomial retry get separate, fresh checks.
* On a tool error, timeout, malformed report or inconsistent retry the scheduler discards all batch results and runs isolated checks. No cache is reused between projects. Tests compare statement hashes across grouped and isolated checks and remove the second checker to ensure a partial failure cannot conceal its absence.

This uses one AnTT elaboration session for several closed declarations. A separate benchmark of 42 saved verification problems from the example corpus found identical hashes for all 158 statements when grouping one, eight or 42 problems per session. The median isolated `antt report` took 280 ms including 263 ms reported inside the tool. That small difference limits the benefit of replacing only the process boundary. The 126-case compiled-oracle test used seven fresh elaboration processes after grouping, down from 126. Wall time varied with concurrent work, at 45.7 seconds grouped and 78.5–92.2 seconds isolated. These development measurements are specific to this checkout and environment.

```sh
cargo test --locked -p cargo-provably --test corpus -- antt_agrees_with_compiled_oracle --include-ignored
cargo test --locked -p cargo-provably --bin cargo-provably -- antt:: --include-ignored
```

## What a check means

1. Generate a closed collection of declarations under controlled names with explicit imports. A fresh absolute `ANTT_CACHE_DIR` and private project isolate every run. Check the **directory**. A file check need not leave an artifact for the file itself.
2. `antt report --declared -j 1 src` runs the same project checker as `antt check` and emits JSON. Provably checks its verdict, declaration names and counts, module verification flags, absence of assumed items and absence of cache reuse. This checker uses the main kernel in `kernels/judge`. A tactic failure means the chosen search did not prove the goal. Candidate assignments can ignore hypotheses or assign inconsistent values to arithmetic subterms. They need independent validation before being presented as failures of Rust code.
3. `antt-core` reads whole `.oantt` files using the second kernel in `kernels/proved` by default. Status 0 requires every requested name to be present and all read items to pass, subject to the upstream limits for unused sealed bodies. A limit, rejection, missing file or malformed tool response is insufficient. No user axioms, holes, interface files or linked steps are required here.
4. The second check alone cannot establish that a file came from this source or that the generated proposition describes the program. Trust still includes contract extraction, compilation and translation, path and obligation coverage, the statement elaborator, file I/O and serialization, the kernel implementations, native arithmetic, allocators and the Rust toolchain. Both checks share components. A core recheck is not an external audit.

The CLI treats exhaustion of the time, stack, memory or step budget in either checker as `Unknown`. Exit status 3 from the elaborator can also mean an internal bug or a missing definition body. Provably reads the actual JSON verdict, and recognizes the emergency memory diagnostic when no report can be allocated. Unexpected restarts, partial files, unrecognized verdicts, malformed listings and undeclared modules block proof acceptance. These failures never produce candidate counterexamples.

The pinned `first_of` can select a simplifier diagnostic to explain why
all alternatives refused. A generated `simp hN` with no applicable
rewrite reports kind `RewriteNoOccurrence`, class `nothing-found`, code
`simp-no-instance` and tactic `simp`. Provably checks all four fields
and the generated goal before treating that particular outcome as an
open goal. It can then look for an independently replayable input. Other
rewrite errors, failed imports, invalid proof objects and kernel failures
remain errors. See [the audit](SOUNDNESS_AUDIT.md) for the equivalent
conditional contracts that exposed this distinction.

Consult [the core checker manual](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/core-checker.md) for the exact verdict. Upstream describes an unpublished Lean proof for translated rules of the second kernel, restricted to complete axiom-free inputs for its model result. It does not establish soundness of the surrounding program, generated statements or this verifier. See `docs/kernel/proved.md`. In particular, `docs/native-extensions.md` says the kernel does not compare a native operation's Rust result with the module's defining equations. The `nat` extension and its arbitrary-precision implementation are trusted.

## Known limitations

- [The upstream soundness record](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/docs/soundness-record.md) and `docs/what-accepted-says.md` describe stale accepted results from retained caches and linked builds, incomplete discovery through deep paths or links, changes to implicitly elaborated axioms, and name or operator resolution mistakes. Several ledger entries concern older implementations. Never share a mutable cache between checks, load external interface files for final proofs, or change sources, mounts or outputs while a check is running.
- Native `ℕ` subtraction truncates at zero. Native `n / 0` returns zero and `n % 0` returns `n` (`crates/antt-native/modules/Nat.antt`). A Rust division needs a separate nonzero-divisor obligation. Machine arithmetic also needs bounds, including the signed minimum divided or remaindered by negative one.
- `omega` handles linear arithmetic, can normalize some products and can split on truncated subtraction. Products of two unknowns can remain independent atoms. `grind` can exploit order information about products and equalities. `first_of` can try other tactics such as `simp` when a tactic refuses. Resource bounds and incompleteness still apply. See `docs/primer-tactics.md`.
- At this revision `ring`, `linarith` and `nlinarith` are library proof functions. See `docs/primer.md` §6.3 and `lib/README.md` under the solver library. All three require an algebraic structure and reification. Provably uses `ring` on naturals and a checked rational order for the two inequality solvers.

## Encoding the verification conditions

Each goal has its own universally quantified inputs and hypotheses. All theorem names, variables and hypothesis names are generated from indexes. AnTT never executes user-authored Rust text.

* An unrestricted integer uses two naturals `x,n` with value `x − n`. Every integer has such a representation. When `0 ≤ x` is an explicit conjunct of this goal's facts, a single natural suffices and the lower bound stays in the statement. Conditions inside a disjunction or another goal do not count.
* Compare `a − b` and `c − d` by comparing `a + d` and `c + b`. Addition is componentwise. Negation swaps components. Multiplication distributes with like signs positive. Only the explicit `NatSub` operator truncates a difference at zero.
* Before division, normalize each pair to `(max(x − n, 0), max(n − x, 0))`. At most one component of a normalized pair is positive. Sum the two same-sign natural quotients for the positive component, and the opposite-sign quotients for the negative component. A divisor component of zero contributes zero. Take remainders of each normalized dividend component by the divisor magnitude. This gives Rust's rounding and remainder sign. Both operators are total in the logic. Rust's panic cases require separate verification conditions.
* Boolean inputs use zero for false and positive naturals for true. A predicate's distance is zero precisely when true. For non-strict order it is the truncated difference of the operands, for strict order that difference with one added to the left operand, and for equality the sum of both truncated differences. Distances add for conjunction and take the minimum for disjunction. Subtracting a distance from one with truncation gives a zero-or-one indicator for conditional expressions.
* Native search uses `first_of` with `omega` and `grind`. If an equality is in scope, the generated proof tries `simp` with that hypothesis first. A failed search can trigger one polynomial retry as described below. No partial bundle is certified. The final core recheck passes `--show` for **every** goal. No external solver result substitutes for a failed kernel check.
* Generation rejects expansion beyond 64 KiB per arithmetic term, 4 MiB per generated module, 1,024 variables or 4,096 obligations. The compiler adapter and symbolic executor also have independent bounds. A refusal at any bound cannot yield a proof.

### Exact finite selector splits

Nested array selections can produce products of arbitrary elements and Boolean indicators. For a conditional that compares index `i` with a literal, the encoder can instead use a finite split. It requires both `0 ≤ i` and `i < n` among this goal's top-level conjunctive premises, with a literal `1 ≤ n ≤ 16`. It can choose up to two different selectors per goal and generate at most 16 cases in total. Every other variable stays symbolic.

Under premises `F`, a claim `Q(i)` becomes **one** theorem with the original goal number. For `n = 3`, the theorem has this shape, where each `×` requires proofs of both sides.

```text
F → (0 ≤ i) × (i < 3)
    × (i ≡ 0 → Q(0))
    × (i ≡ 1 → Q(1))
    × (i ≡ 2 → Q(2))
```

For a second index `j`, the encoder requires its own explicit bounds `0 ≤ j` and `j < m`. When `n * m ≤ 16` it adds both of those bounds to the conclusion and enumerates the Cartesian product. Each case has the form `i ≡ r → j ≡ c → Q[r/i, c/j]`. This supports nested array writes with guards such as `i == r && j == c`. The encoder folds Boolean conjunctions and disjunctions when both arguments become literals. If the joint domain is too large, it splits only the first selector and leaves the second symbolic.

The kernel checks the bounds and every generated case. Provably still trusts the encoder to recognize the premises, enumerate **every** admitted index or pair once, perform capture-free substitution by variable ID and preserve the meaning of each specialized claim. The kernel does not prove this transformation. Tests mutate both endpoints of a one-dimensional range and each cell of a three-by-two grid. A range under a disjunction cannot enable the rule. No program loop is unrolled by this optimization.

For comparisons, the encoder can also split the conclusion without an
index bound. For instance, `x < if c { a } else { b }` becomes
`(C → x < a) × (¬C → x < b)`. Both implications share the original
premises and one goal ID. The kernel rechecks both proofs. A choice inside
the guard is split first. Every occurrence of that same conditional test
in a branch is replaced by its selected arm, including repeated residues
under a cast. The encoder is trusted to use exact structural equality,
emit complementary guards and preserve operand order.

A single budget of seven binary splits per comparison permits at most
eight leaves. If the plan will not fit, the whole comparison retains its
original indicator encoding. No path is discarded. The selector rule has
priority. Nested lookup trees consisting entirely of literals retain their
compact symbolic form without selector bounds. Regression tests check both operand positions, nested choices,
signed remainders, casts through 128 bits and the original 40 wraparound
pairs, including their source digests.

### Signed product safety

The natural components of an integer pair can be arbitrarily large even
when their difference fits in one byte. For a small quadratic or cubic
range check `lo ≤ p && p ≤ hi`, the encoder can normalize the two parts of
each linear factor before multiplication. The positive and negative parts
now have separate bounds. The encoder keeps both inequalities in a product
and preserves the original quantified variables and hypotheses.

[Range hints](../cli/src/antt/encoding/range.rs) use literal bounds already
present in the premises and checked host arithmetic on sums and differences.
For example two signed bytes have a difference in [−255, 255]. A local
`let` asks `omega` to prove the upper bound for each natural component,
then `grind` proves bounds for their products. Neither the estimates nor
the products enter the hypotheses. A bad hint cannot pass as an axiom.
All local definitions and the final result must pass independent core
rechecking. If hints cannot be synthesized within the term, numeric or
count budget, the ordinary translation remains available.

`TacticRefused` can also mean a malformed call or a kernel rejection.
Only a documented search miss, bound or unsupported tactic class counts
as an ordinary refusal for `NoProofFound` and `TacticRefused`. The pinned
ring decision procedure can display its mismatch as `SidesDiffer` directly
or after computing `Alike`. Large normal forms show only the beginning
of the computed type, as in the [nested loop regression](../cli/tests/audit/area_nested.rs).
In every form the generated proof must be
using ring and the diagnostic must reject its final unit witness. An
unexpected mismatch is still an error.

### Checked polynomial identities

The normal project has two modules. A retry requires **every** refusal to qualify for the same proof function. Mixed failures, tool errors and timeouts do not trigger a retry. A candidate polynomial may use variables, integer literals, addition, mathematical subtraction and multiplication. Its syntactic degree must exceed one. Cross-adding the two parts of signed integers turns subtraction into addition on the other side of a comparison. Truncated subtraction, division, remainder and conditionals are ineligible.

The retry changes only the imports and the refused proof bodies. The original statements, premises, goal numbers and successful proof bodies stay intact. `ring ⦃T = ℕ_setting⦄ (reify atoms) tt` checks a polynomial **equality** by reflection in the natural-number semiring. It cannot use hypotheses to justify an otherwise false identity. A mismatch between normalized polynomials counts as a refusal, which still requires separate counterexample validation. The retry gets a fresh directory and the same per-process timeout. Both kernels must accept the result. The checked import closure at this pin contains 64 modules including the generated program, all built afresh without user axioms. Its exact list is checked against [ring-modules.txt](../cli/src/antt/ring-modules.txt) plus `provably`.

The [binomial example](../samples/polynomial.rs) states an identity of mathematical integers over two `u64` inputs. No machine multiplication is executed. In a degree sweep, `omega` and `grind` closed the expansions through degree six and refused the seventh. Reflection closed degree seven. Loading and checking the larger library can take several seconds. The integration test also changes a coefficient from 21 to 20 and requires rejection.

```sh
cargo provably check samples/polynomial.rs --function binomial_seven
cargo test --locked -p cargo-provably --test antt_polynomial -- --include-ignored
```

### Checked polynomial inequalities

An inequality retry requires equal syntactic degrees of at least two on both sides and at most 16 premises after splitting conjunctions. Every premise must itself be a polynomial order comparison.

* For a quadratic inequality with a premise relating two nonconstant expressions, `nlinarith` can use products of facts. For example, `a ≤ b` and `x ≤ y` imply `a*y + b*x ≤ a*x + b*y` because `(b − a)(y − x) ≥ 0`.
* Otherwise, when either side would expand to more than 64 monomials before collection, `linarith` can reason linearly about polynomial terms. This heuristic targets a documented expansion limit in `omega`. Only the checked proof justifies acceptance.

The generated [order construction](../cli/src/antt/order.antt.inc) supplies `solver.Linarith` with the ordered rational ring. It defines strict order by negating reverse non-strict order and uses the pinned rational laws, including decidability and stability. AnTT checks the construction in each selected proof body, including the proof that zero is strictly below one. Its solver proves the original natural-number comparison by casting into that ring. No rational arithmetic or approximation is performed in Rust.

The generated project mounts `solver_examples.Rational` for its definition of `ℚ_ring`. The upstream examples project permits a law of excluded middle axiom. **Provably does not grant that permission.** This particular dependency closure requires no such axiom. The checker verifies the same native-extension and zero-axiom policy on every module, including 46 [additional modules](../cli/src/antt/order-modules.txt), for a total of 110. Both examples in [polynomial_order.rs](../samples/polynomial_order.rs) were refused by the normal tactics. Allow time for the full dependency check on a busy machine.

```sh
cargo provably check samples/polynomial_order.rs --timeout-ms 90000
```

## Stored proofs

Cargo exports use binding version 2. The target triple and effective Cargo
feature list of the selected unit must match even on a non-incremental binary
without a crate hash. Re-export any older Cargo bundle from the reviewed
source before using `--against`. Standalone bindings retain version 1.
Neither format records the complete build environment or authenticates
the checkout. Dependencies receive their own fresh checks.

An export is for a single verification problem. Use an empty or new directory. `problem.json` is the input including typed variables, assumptions, goals and spans. `Lib.antt` is the readable translation. `core/` contains whole, checked `.oantt` modules. `manifest.json` records the compatible pin, native extension, goal count, checksums and, when reflection was used, the selected `ring_goals`, `linarith_goals` or `nlinarith_goals` indices. The CLI adds `binding.json` for comparisons with a new compiler capture. The bundle does not include incremental records.

`proof-dependencies.json` indexes the evidence. Each goal entry has the original position in `problem.json`. Entries for premises and claims are SHA-256 digests of their compact serde JSON expressions. Compare them only with the same variable table, identified by `variables_sha256`. Equal digests identify repeated formulas. They do not establish why the translator was entitled to add a premise. The index lists content hashes of the transitive definitions in each **statement**, the kernel's counts of dependencies including the **body**, and the number of items using native code. The full proof body remains in the checked module. Every verification parses one complete dependency paragraph per theorem and rejects missing, duplicate or out-of-order statements, conflicting digests and misplaced summaries. The recheck rebuilds the index from the stored problem and the checker output. The caller must separately track and verify Rust dependencies.

The current index format `provably-proof-index-2` records the generated `strategy` for each goal. A reflected proof names its checked library function. Where present, `checked_lemmas` records local bound proofs that precede tactic selection. A native search records the ordered `first_of` candidates, including the generated equality premise name for `simp` when used. Its `winner` is `null` because neither the project report nor the core listing identifies the successful alternative. Re-export development bundles with an older index from their source. The verifier requires an exact match to the current index format.

`cargo provably recheck DIR` regenerates the AnTT source and tactic choices from the stored conditions, runs a fresh check, verifies integrity, rechecks both sets of whole modules using the proved kernel and compares the resulting lists of statements and their dependencies. This deliberately requires the installed AnTT tools and library. A checksum alone is insufficient because an unrelated theorem could have the same name. Rechecking proves the **stored implications**. It neither establishes satisfiability of assumptions nor verifies a current Rust program against those implications. Rerun the project verification with `--against DIR` for that. This compares the decoded problem to the compiler's current problem, then sends the current in-memory problem to the proof checker. Treat bundles as trusted inputs and keep them immutable during a run.

### Reproduce and inspect an export

From a bootstrapped checkout, run this example to recheck `withdraw` and inspect its first theorem. The temporary directory keeps repeated runs separate.

```sh
cargo build --locked --workspace
export ANTT="$PWD/target/tools/antt"
export PATH="$PWD/target/debug:$PATH"
proof_dir=$(mktemp -d)
cargo provably check samples/valid.rs --function withdraw --export "$proof_dir"
cargo provably recheck "$proof_dir"
cargo provably check samples/valid.rs --function withdraw --against "$proof_dir"
cat "$proof_dir/Lib.antt"
"$ANTT/target/release/antt-core" --kernel proved --allow-native-ext nat \
  --show provably.goal0 "$proof_dir/core"
```
