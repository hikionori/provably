# Verification model

A verdict concerns the functions selected under one compiler configuration. It does not quantify over other features, targets, callers violating preconditions or versions of a dependency.

| Level | Meaning |
| --- | --- |
| L0 | Rust compilation. Ordinary marker attributes impose no dynamic checks. |
| L1 | Runtime enforcement on executed paths only, when specifically enabled and implemented. |
| L2 | For all admitted inputs, supported machine operations are safe along each reachable path. |
| L3 | L2 and all declared postconditions at every normal return. Preconditions restrict the input domain. |
| L4 | L3 with verified dependencies or enforced state invariants within a specified boundary. |
| L5 | Saved theorem artifacts checked by a second kernel with explicit assumptions. This adds evidence about formulas, not proof of the compiler or translator. |

These are assurance categories, not a claim that all levels are available. Enumeration, concrete replay and bounded exploration alone never count as induction.

A safety or postcondition goal with facts F and claim C means that every valuation satisfying F satisfies C. Branches partition path facts. A safety assertion must be proved before its success condition can justify later operations. Preconditions need a feasible valuation independent of path conditions. A tactic refusal establishes no counterexample. A model for a modular call may exploit an underspecified result, so report it as a candidate until confirmed.

Legacy contracts are comparisons over naturals with truncated subtraction. Body arithmetic must respect the machine range. An assumption about a call is justified only by a successful check of the callee and a call-site proof of its requirements.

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
