# Which Rust can I verify?

Begin with one annotated function in a library that builds on
`nightly-2026-08-15`. Check its whole dependency chain under the features
your application uses. The table describes the experimental implementation.
It is a guide to choosing a proof subject. The final authority for a
specific program is the typed compiler capture and the complete report
from that invocation.

```bash
cargo provably check --lib --function withdraw --locked --coverage
cargo provably check --lib --function withdraw --locked --format json --trace
```

Use a unique module path if the short name is ambiguous. The first command
shows the selected functions and omissions. The second includes the typed
body, exit expressions, original obligations and normalized formulas. Both
default to strict kernel evidence. A caller outside the verified selection
remains responsible for satisfying the input contract.

## Program constructs

| Area | Supported cases | Examples and boundaries |
| --- | --- | --- |
| Numbers | `bool`, primitive signed and unsigned integers through 128 bits, target-width `usize` and `isize`. Checked arithmetic, comparisons, logical operators, casts, division and remainder. | [Signed and wide integers](../samples/wide.rs). Prove divisor, range and signed minimum checks. Floating point is unsupported. |
| Bit operations | Integer complement, constant masks, identical bitwise operands, constant shifts, variable shifts of 8-bit and 16-bit operands. | [Exact mask and shift rules](BITS.md). Variable counts need nonnegative, in-range proofs. |
| Control flow | Assignments, conditional branches, short-circuiting, early returns, supported MIR switches from matches and recognized assertion edges. | [Examples](../samples/valid.rs). The compiler may remove unreachable syntax. The selected MIR operations must have modeled behavior. |
| Data and state | Tuples, finite structs, enums, methods, field mutation, constructor results, `Option` and `Result`. | [Storage](../samples/storage.rs). Check invariants on active payloads. Recursive layouts and user destruction have no general model. |
| Loans and moves | Shared and exclusive input references, tracked local reborrows, fields, indexed places, copies, whole and partial moves. | [Ownership rules](OWNERSHIP.md). Places must stay identifiable. No reference results, arbitrary nested references, observable address identity or interior mutation. |
| Calls | Compiler-resolved direct calls to checked bodies, including eligible public interfaces in selected Cargo libraries. | [Ledger](../examples/ledger/README.md). The callee must pass independently. Every call checks the precondition and creates fresh return and mutable state values. |
| Loops and recursion | Recognized `while`, `loop`, integer ranges, `break`, `continue`, nested loops and direct decreasing recursion within the documented rules. | [Induction](INDUCTION.md). Inferred and user-supplied invariants must pass the same checks. General iterator adapters, mutual recursion and combining loops with recursion are unsupported. |
| Generics and traits | Concrete compiler-observed type and const arguments, static local trait calls, inherited contracts and associated types in supported instances. | [Examples](../samples/generics.rs). An implementation must justify additional requirements under the inherited domain. Unobserved instantiations and dynamic dispatch receive no theorem. |
| Collections | Fixed arrays through 256 elements subject to layout limits. Selected operations on slices, vectors, strings, boxes, Boolean-key maps and sets. | [Exact operations and bounds](COLLECTIONS.md). A dynamic sequence has its actual length and up to 16 represented elements. Arbitrary allocation, growth and custom hashing are outside the model. |

The model assumes safe, sequential Rust and the pinned standard library.
See [frontend details](FRONTEND.md) for methods, marker origins and compiler
restrictions, and [limits](LIMITATIONS.md) for cases needing another approach.

## Writing a contract

- `#[verify]` asks for modeled safety without a functional postcondition.
  Use `#[requires(...)]` and `#[ensures(...)]` to state the intended domain
  and result. `result` names the normal return value. Use `#[assumes(...)]`
  only for a visible restriction that callers can justify.
- Specifications use mathematical integers. Infix subtraction truncates at
  zero in an unsigned-only signature and is ordinary subtraction when the
  signature contains a signed value. Use `math_sub(a, b)` and `nat_sub(a, b)`
  for an explicit choice. The executable Rust expression must still avoid
  underflow or overflow.
- Establish definedness where an expression is evaluated. For example,
  `d != 0 && n / d > 1` guards the quotient. `0 * (n / d) == 0` still
  requires `d != 0`. See [partial expressions](VERIFICATION_MODEL.md#partial-expressions-in-contracts).
- Use `#[derive(Verify)]` and `#[invariant(...)]` for modeled types. The
  invariant must hold at a typed entry, when passing the typed value to a
  checked callee, and on returned values and mutable referents at exit.
  Intermediate writes may temporarily violate it. A loan of one scalar
  field does not imply its parent's invariant. Use `old(...)` to read entry
  state and `#[frame(...)]` to prove a location unchanged.
- `forall` and `exists` expand every element of a nonempty constant half-open
  range. Nested ranges admit at most 64 combinations per nesting path.
  Every instantiated expression needs a defined value. [Examples](../samples/quantifiers.rs)
  show finite quantifiers over arrays.
- `#[ghost(...)]` captures a scalar at entry. A `#[hint(...)]` must first be
  proved. Lemmas and pure functions are checked dependencies with explicit
  definitions or conclusions. See [proof helpers](../samples/proofs.rs)
  and [logical calls](VERIFICATION_MODEL.md#verified-logical-calls).

## How far the result extends

Cargo mode analyzes the selected library and binary check units in their
effective target and feature configuration. Use separate commands for each
configuration. With `--function`, coverage rows concern contributing targets.
Run `cargo provably check --workspace --locked --coverage` without a
function filter to inspect every selected target. The command requires
annotated work in each such target. Ordinary unannotated functions can remain
outside the proof. Standalone files have stricter marker and source rules.

Consult [Cargo selection](CARGO.md), [verification levels](VERIFICATION_MODEL.md),
[replay eligibility](REPLAY.md) and [trusted components](TRUST_MODEL.md)
before attaching a result to a review or release.
