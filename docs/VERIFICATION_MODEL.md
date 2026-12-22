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

Arguments can themselves be other logical applications. Recursive logical definitions, calls from type invariants, and a definition that itself requires another logical definition are rejected. An ordinary recursive Rust implementation still follows the separate induction rule. Conditional formulas such as `if d == 0 { 0 } else { n / d }` validate both branch sorts and require definedness on the selected branch.
