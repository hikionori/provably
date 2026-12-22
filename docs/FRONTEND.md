# Rust compiler integration

Provably verifies a selected compilation. The compiler adapter obtains typed
MIR after Rust's analysis, including macro expansion, name resolution, type and
borrow checking. On Linux x86-64, build the adapter from the checkout with

```sh
bash scripts/bootstrap-driver.sh
```

This installs the compiler components for `nightly-2026-08-15` and builds a
separate locked workspace. Normal Rust applications can depend on the marker
crate without those components. The CLI looks first at `PROVABLY_DRIVER`,
then beside the CLI executable, then in the original checkout at
`driver/target/release/provably-driver`. The CLI uses rustup to locate the
matching compiler libraries. Rebuild the adapter when updating a checkout.

## Decision and alternatives

* The previous implementation parsed a subset of `rustc --emit=mir` with
  regular expressions. This format explicitly warns that it is for human
  consumers and may change without notice. Compiling each function separately
  also changes name resolution. Keep those tests as a small regression oracle.
* [syn](https://docs.rs/syn/) is useful for contract syntax and standalone
  marker preparation. Treating a source expression like `a + b` as an integer
  operation without type and resolution evidence would miss overloaded calls.
* [Charon](https://github.com/AeneasVerif/charon/tree/ac765a197d9a88336cc8ffb5d79782616d236996)
  extracts whole crates into LLBC. It is a strong candidate for future work
  on generic instantiation, traits and richer borrows. The inspected
  [manifest](https://github.com/AeneasVerif/charon/blob/ac765a197d9a88336cc8ffb5d79782616d236996/charon/Cargo.toml)
  defines a stable-consumable library and a compiler-private driver.
  Its [toolchain](https://github.com/AeneasVerif/charon/blob/ac765a197d9a88336cc8ffb5d79782616d236996/rust-toolchain)
  uses nightly-2026-11-25. The upstream project describes its API as beta.
  The comparison is based on source review. We did not build Charon.
* The pinned compiler includes
  [rustc_public](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/compiler/rustc_public/src/lib.rs).
  Its stated goal is a versioned API for verification tools. The API remains
  unpublished and subject to breaking changes. We also need HIR information
  for helper attributes and binding identity.
* A small [rustc_driver](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/compiler/rustc_driver_impl/src/lib.rs)
  callback can obtain both HIR and typed MIR on the original proof toolchain.
  The approach couples only the adapter to compiler-private APIs. Exercising
  both direct compiler and Cargo invocations confirmed this on the pinned
  nightly. A future compiler update requires rerunning the translation tests
  and reviewing the compiler's MIR changes.

## Boundaries

The adapter runs on a standalone crate with markers prepared by the CLI or as
Cargo's workspace wrapper. Cargo check units record the fresh output directory
as a `PROVABLY_OUTPUT` environment dependency. This forces the next check
through rustc without changing the unit's artifact name or adding a cfg.
`PROVABLY_OUTPUT` and `PROVABLY_REPLAY_FUNCTION` are reserved for the adapter.
As with any Cargo wrapper, build scripts and macros must be trusted not to
change program behavior based on verifier-specific environment variables.
The adapter passes unrelated invocations
through, excludes host link units and checks effective overflow and MIR
optimization settings. It uses `TyCtxt::optimized_mir` at MIR optimization
level zero. Mandatory compiler transformations and dead code removal can still
occur. The proof concerns the resulting operational behavior. It makes no
claim about unselected features, unused macro branches, other build profiles
or all syntactic constructs in the source.

After compilation succeeds, the adapter creates a new file with the versioned
[exchange format](../cli/src/mir_data.rs). A pre-existing destination is an
error. It records the crate root, target tuple, target pointer width, definitions,
control flow, locations and any per-function lowering errors. Rustc's full target
specification must match its host specification for `host_target` to be true.
Matching pointer widths alone cannot establish this. Locations use one-based
lines and character columns with exclusive ends. The adapter uses expanded
doc markers and the `invariant` derive helper. In Cargo mode, the compiler's
expansion site must point to the corresponding external `provably_macros`
definition. A rustdoc comment cannot introduce a precondition. Renamed
imports work because the check uses the macro's definition name. Standalone
mode uses the CLI's own marker preparation. Invariants preserve the implicit
parentheses around interpolated expressions in declarative macros. Misplaced
function markers on types are rejected, including types with no callers.
A compiler definition name does not authenticate a dependency's contents.
Review specifications and use
trusted projects, macros, build scripts, toolchains and adapters.

* Local calls require a function definition in this crate. The adapter obtains
  the compiler's resolved identity, uses untrimmed paths, rejects duplicate
  display names and prefixes external calls with `::`. A panic is recognized
  by the compiler's language item identity. General trait and indirect dispatch
  is unsupported.
* Return storage is local 0. The next locals hold arguments. Debug names are
  optional and do not drive evaluation. Only unique, unprojected mappings
  with a single HIR binding are exported for local specifications. Ambiguous
  or stripped names cannot justify an invariant. Debug names alone do not
  establish that a local is initialized or in scope.
* Signed constants use signed decimal values. Integer switch cases use raw
  unsigned bit patterns at the discriminant's width. Thus the i8 value
  `-1` appears as `255` in a switch. The compiler supplies the machine width,
  including for cross compilation.
* The normal successor of a compiler arithmetic or bounds assertion carries
  the condition and expected bit. Verification must justify that edge.
  Unwinding is outside the supported model. Compiler storage bookkeeping for
  values is omitted under Rust's definite initialization and borrow checks.
  Other unknown operations result in explicit errors. The execution engine
  can reject more constructs than the adapter encodes.

## Tests

```sh
cargo fmt --manifest-path driver/Cargo.toml --check
cargo clippy --manifest-path driver/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path driver/Cargo.toml --locked
# Optional cross-target test. No 32-bit linker required.
rustup target add i686-unknown-linux-gnu --toolchain nightly-2026-08-15
cargo test --manifest-path driver/Cargo.toml --locked -- --include-ignored
```

The suite checks signatures, calls and shadowing, macro-expanded contracts,
signed boundaries, overflow and division edges, target-dependent constants,
and rejection of compiler errors, ambiguous settings and stale output files.
These test extraction. The CLI's separate tests check the actual verifier.

## Half-open and inclusive integer ranges

A `for` loop over `start..end` or `start..=end` in the pinned compiler
normally calls `IntoIterator::into_iter` and then repeatedly calls
`Iterator::next`. The adapter recognizes those methods and the concrete
range by compiler language items. It requires standard `Range<T>` or
`RangeInclusive<T>` of primitive integers, checks field names, order, item
and output types and verifies the actual `Option` variants. User iterators,
characters, reversed iterators and unbounded ranges are outside this model.

The following facts about the pinned Rust standard library are trusted.

* [IntoIterator for iterators](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/traits/collect.rs#L317-L325)
  returns the input unchanged.
* [Range::next](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/range.rs#L1180-L1187)
  calls the [specialized step](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/range.rs#L1097-L1109).
  If `start < end`, it returns `Some(start)` and advances the cursor by one.
  Otherwise it returns `None` with the cursor unchanged.
  [Primitive stepping](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/range.rs#L244-L271)
  is valid when that increment is in range.
* [RangeInclusive::new](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/ops/range.rs#L387-L398)
  sets the private `exhausted` flag to false. In this pinned implementation
  [RangeInclusive::next](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/range.rs#L1526-L1539)
  returns `None` without changing the iterator if `exhausted || start > end`.
  Otherwise it yields the old `start` and computes
  [the overflowing successor](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/iter/range.rs#L344-L355).
  When `start == MAX`, the new state is `(MIN, end, true)`. Every other
  nonempty step gives `(start + 1, end, false)`. Thus yielding the endpoint
  below `MAX` leaves `start > end` and the flag remains false. The adapter
  branches on the target type's maximum before any checked increment.

The [lowering](../driver/src/range.rs) emits ordinary comparison, branch,
aggregate and field assignments, plus a checked increment and explicit safety
assertion. It replaces a receiver borrow by direct field access only for a
contiguous chain of unnamed references with a single definition and use each,
ending at the directly owned range. Normal loop invariant and termination
requirements still apply. With a single unambiguous generated iterator, a
loop specification can refer to `iter.start` and `iter.end` at the header.
For inclusive ranges the logical cursor also exposes `iter.exhausted`. These
details describe the pinned implementation only. The public standard library
leaves the endpoints unspecified after exhaustion. The loop's item binding is
populated after the header.

[The inclusive sample](../samples/inclusive.rs) uses a conditional
termination measure and a 16-bit count. The range `0u8..=255` contains 256
values. A test narrows the count to `u8` and replays the overflow at 255.
Separate regression tests interpret each kind of emitted step and compare
it to compiled Rust for all 65,536 unsigned and 65,536 signed 8-bit pairs.
The inclusive comparison also checks emptiness and the second step. These
checks exercise the translation. The induction proofs still require invariant
initiation, preservation and descent for every reachable iteration.

## Sequence and enum operations

[Model recognition](../driver/src/model.rs) checks resolved method definitions,
receiver and output types. A shared slice of integers or booleans carries
logical length and elements. MIR reads of `(*slice)[i]` preserve the preceding
bounds assertion. The adapter lowers metadata reads to a length operation only
on supported shared slices. String length counts bytes. Corresponding
`Vec` and enum method models are separate operations in the exchange format.
A call on a user-defined type does not acquire a model by being named `len`.
A fallback operation that might run a destructor cannot use the pure
`unwrap_or` model. The set of callable methods and restrictions on supported
contracts are further limited by the executor.

## Concrete generic and trait dispatch

[The generic example](../samples/generics.rs) calls `larger` with `u8` and
`i16`, `first` with the array length 4, and a generic `advance` function
with a trait bound and associated type. [The interval example](../samples/intervals.rs)
checks two concrete layouts of a generic struct, including the invariant on its
endpoints, and a generic enum with signed discriminants. Check both with

```sh
cargo run --locked -p cargo-provably -- check samples/generics.rs
cargo run --locked -p cargo-provably -- check samples/intervals.rs
cargo test --locked -p cargo-provably --test generics -- --include-ignored
```

The results are scoped to the displayed instances. For example,
`larger::<u8>` establishes a theorem over all pairs of `u8` inputs under that
instance's preconditions. It confers no guarantee for `larger::<u16>`, for
all types implementing `Ord`, or for consumers outside this compilation.

### Instance discovery

1. Collect local functions and trait declarations from the active HIR.
   Start with ordinary bodies, including uncalled concrete trait overrides.
2. Collect direct local calls in their monomorphic MIR. Also inspect concrete
   function references in the compiler's type-checking tables, including
   references inside closures and callers outside the supported subset.
   Discovering a function through a pointer does not verify the indirect call.
   Use rustc's
   [instance resolution](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/compiler/rustc_middle/src/ty/instance.rs)
   to resolve the exact method definition or generic function and arguments.
   For a trait call the resolved implementation must refer back to the selected
   declaration. Reject compiler shims, virtual dispatch and trait defaults.
3. Queue each accepted instance once. Accept integers, booleans, unit and
   bounded combinations of them in tuples, arrays, local structs and enums,
   `Option` and `Result`. Require concrete `usize` const parameters. Record each const
   as a ghost bound to its known mathematical value. The ordinary ghost
   checks reject competing names. Erase lifetime arguments as rustc does in
   code generation. Instantiate and normalize MIR, including associated types,
   using the compiler's own representation. Repeat discovery for nested calls.
4. Check the concrete bodies independently. Emit an unsupported entry for an
   annotated template with no observed instance, unsupported arguments, or
   instances exceeding the limit of 256 per compilation. Conflicting function
   identities are an error. No report covers unknown type arguments in
   generic code without concrete uses, unselected features or other crates.

Each concrete type has its own field layout, discriminant representation and
invariant. Rustc normalizes associated field types under the concrete
substitution. A generic invariant requires a concrete occurrence at an
annotated function boundary, possibly inside another product or an active
enum variant. There it follows the ordinary entry and exit invariant rules.
Dropping a generic argument with a user destructor, modeling nested reference
fields, or importing a mutable owner's layout through a generic parameter
remains unsupported. The adapter stops at a reference field before following
its pointee. A recursive declaration such as `Node<T>` containing
`&Node<Option<T>>` therefore produces a finite unsupported field description.
Invariants refer to `self` and its fields. Const parameter
names are visible in function contracts only.

### Inherited obligations

Local abstract method declarations provide contracts to every local override.
An unimplemented annotated declaration remains unsupported. Each overriding
method must retain the inherited argument names, preconditions, postconditions,
frames and purity. Implementation postconditions add goals. Implementation
preconditions become entry proof goals under the inherited assumptions. They
cannot reduce the domain on which the body must succeed. For example, the
`u8` implementation of `Tick` checks that `self < 255` implies `self <= 254`.
Changing the latter to `self < 10` makes the proof fail and blocks the caller.

The adapter rejects trait-method assumptions, implementation ghosts that could
change inherited name resolution, and input type invariants that could
strengthen a precondition. Results name individual implementation methods.
A successful call through one implementation conveys no claim for other
implementations or an entire trait. Rechecking failed promises through a
different caller must still fail. The tests cover same-spelled inherent
methods, failed uncalled overrides, pure methods calling ordinary helpers,
and nested calls with different outcomes by specialization.

### Primitive operations

After instantiation, primitive operators can remain trait calls. Only rustc
language items with the expected method, operand types, result type and
resolved implementation in `core` receive a model. The assumptions are the
pinned compiler's
[primitive arithmetic](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/ops/arith.rs)
and [comparison](https://github.com/rust-lang/rust/blob/d453bdd8f092d099bc336f0bda4163f809ad18e0/library/core/src/cmp.rs)
implementations. The verifier generates its usual range and division safety
goals for addition, subtraction, multiplication, division and remainder.
The comparison model supports integer equality and ordering plus boolean
equality. User-defined overloads cannot receive these models.

Generic MIR may retain a drop after specialization. For a local place or
direct field of structural data the adapter can remove the drop only if rustc
reports that no destruction is required. A cleanup-only resume becomes an
unreachable obligation under the separate drop restrictions. The normal
call or assertion preceding unwinding must still be proved safe. This does
not model panic recovery, user destructors or arbitrary unwinding.
