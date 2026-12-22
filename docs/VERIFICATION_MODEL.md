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
