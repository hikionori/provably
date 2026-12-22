# Does the theorem describe this execution?

Both backends receive the same verification conditions. Agreement alone
cannot detect a dropped path or a contract applied to the wrong argument.
Two fresh-context investigations built the checks here independently of the
Rust translator. These are finite tests by project agents. No third party
has certified the implementation.

| Study | Compiled inputs | Independent reference | Checked goals | Original fault controls |
| --- | ---: | --- | ---: | ---: |
| [Scalars](scalar/README.md) | 269,328 | Source contract parser, branch instrumentation and concrete MIR interpreter | 183 | 15 |
| [State](state/README.md) | 133,236 | Explicit transition and obligation rules with a separate cell-based MIR interpreter | 118 | 15 |

The studies share each native observation across both backends. They count
402,564 fixture/input pairs once each. Of those, 402,556 also have a MIR
trace. The remaining eight exercise the blocked and unsupported state
controls. A compiled input may fall outside the declared precondition.
A reached return can still violate a postcondition. The state validator
separately examines 1,115,240 logical assignments to live variables per
backend, including independent callee results and loop cut points.

The only shared expression implementation here is [logic.py](logic.py),
a Python interpreter for the published JSON terms. It uses arbitrary
precision arithmetic. It supplies neither expected program behavior nor
expected source specifications. The references predict these separately.
Fault tests perturb copies of the emitted data. They check that the
validators detect missing obligations, altered bindings, stale state,
incorrect formulae and inconsistent evidence.

Both studies also use [reports.py](reports.py) to check target coverage,
source declarations, printed clauses, assumptions, dependencies, proof
mode, diagnostic code, provenance and assurance level. Additional tests
exercise these fields and the attribution of replayed inputs and results.
These tests leave the original fault counts above unchanged. Source checks
are specific to the one-line declarations and attributes in these fixtures.
They bind each declaration to its location, check exit, loop and call
sites against source text and require all goals to stay within the
function. Other operation spans still come from the captured MIR.

## Reproduce

Use Linux x86-64 with the [pinned tools](../../docs/INSTALL.md) and Python
3.11 or newer. The following commands use the release executable in this
checkout to avoid picking a previously installed Cargo subcommand.

```sh
cargo build --locked --workspace --release
python3 -IB validation/correspondence/scalar/test_reference.py
python3 -IB validation/correspondence/state/test_state.py
python3 -IB validation/correspondence/scalar/run.py --check-results
out="$(mktemp)"
python3 -IB validation/correspondence/state/study.py --output "$out"
cmp "$out" validation/correspondence/state/results.json
```

## Toward translation validation

The [trace](../../docs/ARCHITECTURE.md#inspect-a-translation) makes
disagreements local to a function, block sequence and indexed obligation.
It is emitted by the translator under test. An unrecorded Rust operation
can be absent from both the formula and the trace. The source probes,
external transition rules, compiled harnesses and exact inventories reduce
this blind spot for these fixtures. They do not establish a simulation
theorem, validate compiler optimizations or cover every machine width.

A stronger per-compilation validator would independently enumerate the
reachable edges of the captured MIR, check expression and memory refinements
at each step and require a covering proof for each branch, panic, call and
induction cut. Its proof object would bind the ordered compiler capture,
target, raw obligations, normalization steps and final backend statements.
It would reject unmatched edges even if the remaining theorems all checked.
Rust compilation, contract interpretation and the trustworthiness of that
validator would still require a separate argument. See the current
[trust model](../../docs/TRUST_MODEL.md).
