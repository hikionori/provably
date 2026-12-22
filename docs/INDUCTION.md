# Inductive verification

See the [single-loop and recursion examples](../samples/induction.rs) and [nested and mutable examples](../samples/loops.rs). Proofs quantify over arbitrary loop-header states. No loop count is chosen as a substitute for induction.

## Identify a loop

The verifier computes the reachable MIR graph. A depth-first walk finds back edges. For every distinct header, close the back-edge sources under predecessors until reaching that header. Reject a path to entry bypassing the header, overlapping non-nested regions and more than 32 distinct headers. Separate and nested natural loops are supported. The execution step budget bounds symbolic exploration of the resulting paths.

With one loop, use `#[loop_invariant(i <= n)]` and `#[decreases(n - i)]`. With several loops, use `#[loop_invariant(at_loop(0, i <= n))]` and `#[decreases(at_loop(0, n - i))]`. Indices start at zero in order of the compiler's header source locations, breaking ties by MIR block number. An inner loop has its own index. An unknown index or a clause without an index in a multi-loop function is an error. Keep separate headers on separate source lines.

An omitted measure may be inferred from a simple strict comparison. For `i < n`, try the mathematical difference `math_sub(n, i)` and, in the absence of explicit invariant clauses, the fact `i <= n`. Neither receives special trust. A failed candidate leaves a proof obligation open.

## Check each header

1. Prove all invariant clauses and their definedness on every initial edge into the loop. Validate the measure's domain. An empty invariant list means true.
2. Replace every possibly written local with a fresh typed value. A field write invalidates the whole root. A write through a stable mutable input invalidates its entire pointee. Only a direct, unrebound input loan is admitted. Branches cannot preserve a fact about a modified value by leaving an assignment out of the syntactic write set.
3. Assume the invariant and its definedness for these arbitrary values. Retain facts about the original inputs and unchanged locations. Save the new measure. An inner cut retains its enclosing measure.
4. Check the header test, arithmetic, assertions and calls on each path. A call returning to the loop must have a successfully verified scalar or unit interface and no mutable input. Track its destination as a write. Treat exits and breaks as normal paths into subsequent code.
5. On each back edge, prove all invariants again. Require the saved integer measure to be nonnegative and the new one to be strictly smaller. A continue takes this same check. The proof of nonnegativity is required on iterations that repeat, so no infinite sequence of repeating steps is possible.
6. Stop a branch only at a justified back edge, normal return or a separately checked impossible edge. Reject any unaccounted cycle, unsupported destruction or resource exhaustion.

Loop clauses refer to the current unambiguous MIR locals. `old(argument)` refers to the entry to the function. A local first declared in the loop has no entry value. `for` loops have an additional [compiler model](FRONTEND.md) for their iterator state.

## Recursion

A directly recursive call may use its own postcondition as an induction hypothesis after proving the call preconditions and a strict decrease from a nonnegative entry measure. Every branch and base case must meet the function's contract. A cycle involving several functions or a body mixing self-recursion and loops is blocked or unsupported. Termination in this mathematical model gives no bound on native stack use, allocation or elapsed time.
