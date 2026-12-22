# Verification model

A result concerns one selected function, its observed type arguments, its
checked dependencies and one compiler configuration. The semantics below
describe the implemented fragment. A mechanized correctness proof of the
translation is still open. See the [trust model](TRUST_MODEL.md) for assumptions
that apply before interpreting any result.

## Levels and outcomes

| Level | Evidence and scope |
| --- | --- |
| L0 | Ordinary Rust compilation. Static attributes register metadata and insert no runtime checks. |
| L1 | Explicit `#[runtime_contracts]` checks supported scalar requirements and normal returns on executed calls using Rust operators and the build's overflow settings. |
| L2 | Static safety of modeled operations on every admitted execution. `#[verify]` requests a checked scalar or unit return domain without requiring a user postcondition. |
| L3 | Static safety and the stated functional postconditions at every normal return. |
| L4 | A verified functional contract with direct dependencies, or checked invariants or frames at the relevant boundaries. Each dependency has a separate verdict. |
| L5 | A selected AnTT subject has recheckable evidence and explicit metadata via `--export` or `--against`. The theorem is about generated formulas. |

L0 and L1 are build modes. They never grant a static success. Put the runtime
marker above all contracts in a separate configuration, as in the
[ledger tutorial](../examples/ledger/README.md). L1 supports a smaller
expression language and can panic during evaluation. Use static checks on
the original body in a separate build. The results of a successful static
check carry `level` L2, L3 or L4. An export or comparison additionally carries
`evidence_level` L5 on that subject. Ordinary AnTT runs also recheck proofs
but retain no user bundle. A safety-only function stays L2 even when it calls
a checked dependency. A type invariant on an input is a caller obligation.
Reading a shared reference, consuming a value or accepting a zero-length
array does not by itself establish an invariant at exit. The JSON field
`exit_invariant_goals` counts the actual exit checks on returned values
and mutable referents across all generated return paths, including any
definedness guards. A nonzero count contributes to L4 only on success.

A successful exit requires nonempty coverage and `Proven` for every requested
result and transitive dependency. `Disproven` requires a reproduced violation.
`Unknown` includes inconclusive proof search, unconfirmed models and resource
limits. `Unsupported` identifies a construct or configuration outside the
implemented semantics. `Blocked` identifies unmet prerequisites such as an
unproved callee, contradictory inputs or an unavailable tool. `InternalError`
covers inconsistent tool responses and internal failures. See the
[diagnostic reference](INTEGRATIONS.md#read-the-verifier-report).

## Modes and proof provenance

Modes select how an obligation is discharged. Levels describe the
property checked. All modes verify the same selected Rust bodies,
contracts and transitive dependencies, generate the same obligations
and require feasible entry conditions.

| Invocation | Success evidence | Behavior |
| --- | --- | --- |
| `cargo provably --mode strict` | `KernelChecked` | Default. Z3 checks entry feasibility. Every success needs fresh AnTT elaboration and independent core rechecking. Z3 can look for inputs after a refusal. |
| `cargo provably --mode fast` | `SolverVerified` | Z3 checks satisfiability of entry and refutes each negated obligation. An identical successful Cargo query can use the private cache. This is solver-only assurance. |
| `cargo provably --mode hybrid` | `KernelChecked` | In the same Z3 process as feasibility, screen the negated goals. A satisfiable one prevents success and triggers witness discovery. Every potential success, including an inconclusive screen, goes through the full strict path. |

`--backend antt` and `--backend z3` are compatibility spellings for
strict and fast. Mixing the two selectors is a usage error. Only strict
and hybrid allow `--export` and `--against`. Both ignore the solver cache.
In hybrid mode the `backend` field names the required proof backend,
including on rows stopped before proof search. `screening` counts Z3
answers to the negated goals, excluding the separate feasibility answer.
Any satisfiable answer skips proof search for that function. No goal in
such a function acquires a kernel certificate. If entry feasibility is
unknown, all modes stop without a proof.

`provenance` identifies what evidence was obtained. Only a violation
reproduced by compiled execution receives `ConcreteCounterexample` and
`Disproven`. A solver model without successful replay receives
`UnconfirmedCandidate` and `Unknown`, including with `--no-replay`.
Inconclusive search without a model, unsupported semantics, blocked
dependencies and tool faults carry `Unknown`, `Unsupported`, `Blocked`
and `InternalError` respectively. A failed backend never selects a
weaker success path.

## Mathematical statement

For a function f with entry values x, let D(x) be the machine domains and
well-formedness conditions of supported values, I(x) the active input type
invariants, R(x) its requirements and A(x) its explicit assumptions. Define
P(x) = D(x) ∧ I(x) ∧ R(x) ∧ A(x). A proof requires all of the following.

1. Z3 must answer satisfiable for P. Unsatisfiable is PV0006 and unknown
   feasibility leaves the check open. Each partial input clause also has
   independent domain obligations described below.
2. Every generated goal (F, C) must satisfy ∀v. F(v) ⇒ C(v). Variables v
   include inputs, arbitrary loop states and fresh call results. The
   premises F contain only domain facts, path conditions, checked assumptions
   and previously justified claims. A later fact cannot prove an earlier
   assertion. The goal list must be nonempty and well-sorted.
3. Every path must reach a checked normal return, an impossible edge with a
   proof of falsity, or a justified induction boundary. A normal return must
   exist in the explored control flow. Every normal return must satisfy all
   postconditions, result and returned mutable-state invariants, and frames.
   The induction rules additionally require termination of covered cycles.

This theorem is relative to the admitted input domain. Outside callers must
establish P, including `#[assumes]`. The tool reports assumptions and saves
their separate categories. The implementation does not show that P describes
every input the application intended to allow.

### Transition rules

A symbolic state contains typed local slots, nonescaping referents, path
facts, a record of visited blocks and active loop measures. Entry values are
snapshotted. Assignment evaluates the operands in MIR order, generates any
required guards and writes the destination place. A checked operation with
safety condition G first issues (F, G), then continues under F ∧ G. A proof
of the entire function requires that initial goal too.

A switch on e takes each arm k under F ∧ e = k. Its default edge assumes
the conjunction of all corresponding disequalities. Signed patterns are
interpreted at their actual width. An assertion must establish its expected
Boolean value. Explicit panic and unreachable edges require F ⇒ false.
Two branches that reach the same block retain distinct path states. Work
limits cannot silently discard paths.

A call first evaluates arguments and records the old state. Its entry
clauses, including invariant and assumption checks, become obligations.
Once the dependency has verified, each call introduces a new result and
new values for mutable referents. Only their types, checked postconditions,
invariants and frames constrain them. Separate calls cannot accidentally
share a result. A direct self-call must justify its induction hypothesis
by a strict decrease. Mutual cycles are blocked. [Loop induction](INDUCTION.md)
proves initiation and preservation after replacing possibly modified places
with arbitrary typed values. Each repeating edge must decrease a measure
from a nonnegative value. There is no bounded unrolling verdict.

## Machine and specification arithmetic

Body values include bool, i8 through i128 and u8 through u128, plus isize
and usize at the selected target's pointer width. Unsigned w-bit values
lie in [0, 2^w − 1] and signed ones in [−2^(w−1), 2^(w−1) − 1].
Addition, subtraction, multiplication and signed negation must have
representable results. Integer division truncates toward zero. Remainder
is x − trunc(x/y)y. Division and remainder by zero and signed MIN with
divisor −1 are forbidden. A cast into a machine interval starting at L
uses L + ((x − L) mod 2^w), with a nonnegative modulus result. Boolean
casts use zero and one. See [bit operations](BITS.md) for the constant
mask and checked shift rules. Floating point, arbitrary bitwise operands
and unmodeled wrapping methods have no implicit arithmetic interpretation.

Specification operators use mathematical integers and booleans. Use
unsuffixed literals and machine constants such as `u64::MAX`. Addition
and multiplication have no machine overflow. For compatibility with the
original examples, infix subtraction truncates at zero in signatures
containing only unsigned or non-integer data. It is ordinary signed
subtraction if any reachable signature field is signed. Invariants use
their declaring type's arithmetic mode. `math_sub(a,b)` always denotes
a − b and `nat_sub(a,b)` denotes max(a − b, 0). Prefer these explicit
forms when mixing types or evolving a signature.

## Values, contracts and state

* Inputs are named, `result` is reserved and logical names must resolve
  unambiguously. A postcondition sees entry values for by-value arguments
  and the exit state of the original lender for mutable inputs. `old(e)`
  reads the function entry snapshot. `#[frame(self.capacity)]` proves
  equality with the old value on every exit.
* Check type invariants recursively for active variants at entry, when
  passing those typed values to another verified function, and on results
  and returned mutable state. Internal violations are allowed between those
  boundaries. A borrow of a scalar field does not carry its parent invariant.
  [Ownership](OWNERSHIP.md) specifies moves, reborrows and drop restrictions.
* A `#[ghost(name = expression)]` is an immutable scalar entry snapshot.
  A `#[hint(predicate)]` becomes a proof goal before any subsequent use.
  A `#[lemma]` is a pure unit-returning function with an explicit conclusion.
  Invoking it is an ordinary verified call. Pure functions cannot accept
  mutable references and may only call other verified pure functions.
* [Collection models](COLLECTIONS.md) distinguish a real length from its
  represented prefix. Fixed arrays have finite layouts. Dynamic sequence
  observations require proof of all necessary representation bounds.
  A missing bound leaves an obligation open.
* [Concrete generic instances](FRONTEND.md) are distinct proof subjects.
  An implementation must prove inherited conclusions from the trait's
  domain. Extra implementation requirements are themselves proof goals.
  No result ranges over arbitrary type parameters or future implementations.

## Partial expressions in contracts

A mathematical quotient or remainder requires a nonzero divisor. The verifier also requires a successful variant for `Option::unwrap()` and `Result::unwrap()`. Each use produces a separate definedness obligation. A condition on the right of `&&`, `||` or `implies` is required only when evaluated. Both operands still have to type-check. Method arguments and all instances of finite quantifiers are checked eagerly.

An input clause cannot justify its own definedness. Guards on preconditions, assumptions, input invariants and entry ghosts may use type ranges and other independently total input clauses. Put independent facts such as `#[requires(d != 0)]` in separate clauses, or use a short-circuit guard such as `#[requires(d != 0 && n / d > 1)]`. If a partial predicate actually holds only because the backend has a default value for a missing payload or zero divisor, the extra guard prevents a proof. Undefined postconditions do not establish a replayed violation.

The same rule applies to hints, active enum payloads, call boundaries, induction invariants and measures. The backend operations are total internally so the prover can reason about dead paths. Rust arithmetic generates independent overflow and panic obligations, including the minimum signed integer divided by or reduced modulo minus one. See [definedness examples](../samples/definedness.rs).

## Verified logical calls

Use an explicit path such as `crate::next(x)` inside a contract to reference a verified scalar function. See [the executable examples](../samples/pure.rs). The name after `crate::` must match a local compiler definition. Imports, overloads, method dispatch and external logical definitions are outside this rule.

The referenced function must be `#[pure]` and have an equality postcondition defining `result` by a scalar expression over its inputs. A boolean predicate can use `#[ensures(result == (x >= 128))]`. The dependency graph verifies the complete function and its ordinary callees. Its assumptions, preconditions and machine ranges become obligations at each logical application. Its defining expression is evaluated under its own parameter names and signedness. A failed proof blocks users of that definition. The JSON specification includes the complete logical definition and its signature so a baseline can detect changes.

Arguments and definitions can themselves use verified functions. In the
[fee example](../samples/charges.rs), the settlement contract references a
reserve predicate that depends on two applications of a debit rule. Each
level gets fresh local parameter bindings and independently checked domain
conditions. The report embeds the complete specifications of the referenced
definitions. Changing the debit rule changes the record reviewed for settlement.

Logical references must be acyclic. A path can have up to four definition
edges and the expanded contract can contain up to 32 referenced definitions,
counting shared definitions once per occurrence in the tree. Evaluation
has a separate work and depth limit to contain repeated substitution.
Calls from type invariants are unsupported. Ordinary recursive Rust
implementations follow the separate [induction rule](INDUCTION.md).
Conditional formulas such as `if d == 0 { 0 } else { n / d }` validate both
branch sorts and require definedness on the selected branch.

## Finite quantifiers

`forall(lo, hi, |i| P)` means the conjunction of P for each integer in the
half-open range. `exists` takes the disjunction. Each bound must reduce to an
integer literal during expansion. The range must be nonempty. A nested body
can use all enclosing indices, including inside `old(...)`. Choose distinct
index names. An index cannot shadow a ghost, `result` or another active
index. The product of range sizes along a nesting path may not exceed 64.
Exceeding that limit rejects the clause. No tail is discarded.

The [quantifier examples](../samples/quantifiers.rs) use both universal
and existential clauses. For example, a maximum of a pair must be an actual
element that dominates both values.

```rust
#[ensures(exists(0, 2, |i| result == pair[i] && forall(0, 2, |j| pair[j] <= pair[i])))]
```

Every expanded instance must be well-defined. An existential witness at
index zero cannot make a later out-of-bounds read valid. Guard partial
operations with ordinary short-circuit expressions. The input values are
still symbolic over their entire machine domain. This syntax offers no
quantification over an unbounded sequence or arbitrary mathematical integers.
