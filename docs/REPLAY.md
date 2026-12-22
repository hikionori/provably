# Counterexample replay

When an obligation remains open, a model of the premises and negated
conclusion is a candidate. A modular call may admit a result that the real
callee never produces. An inductive invariant may describe states that no
input reaches. A tactic refusal alone establishes neither a concrete failure
nor a solver model.

## Reproduce a failure

Only use replay with trusted Rust code. The verifier builds and runs a native
program with the permissions of the current user. A Cargo build can also
execute macros and build scripts before any proof attempt.

```sh
cargo provably check samples/invalid.rs --backend z3 --no-replay --format json
cargo provably check samples/invalid.rs --backend z3 --format json
```

Both commands are expected to exit 1. The first reports open obligations
and candidate inputs. The second checks a compiled panic at `u64::MAX` and a
wrong withdrawal. A replayed panic or a normal return violating a defined
postcondition is `Disproven`. Inconclusive or unavailable replay leaves
`Unknown`. If replay is enabled and a candidate fails to reproduce, the
verifier continues through the other open goals in order. It obtains at
most four models per function, one per goal, and avoids replaying identical
inputs twice. A confirmed failure replaces the first candidate. Otherwise
the first candidate remains unconfirmed. The report flags any remaining
goals skipped because of this budget. Other inputs can still fail, including
another input to the very same path. With replay disabled, the first
candidate suffices for diagnostics.

## Structured inputs

Use the following as a standalone file named `quote.rs`.

```rust
#[requires(data[0].0 == 255 && data[1].1 && extra.0 == 0)]
#[ensures(result == data[0].0)]
pub fn quote(data: &[(u8, bool); 2], extra: (u8,)) -> u8 {
    extra.0
}
```

```sh
cargo provably check quote.rs --replay --format json
```

The counterexample is independent of the values in the unused fields.
The compiled function returns zero. Z3 can additionally establish 255 as
the unique value allowed by the postcondition for these inputs. Replacing
the return expression with `data[0].0` discharges the contract. The
[Cargo regression](../cli/tests/cargo.rs) checks this transition against
a freshly built library.

| Mode | Eligible inputs |
| --- | --- |
| Standalone default | Integer and Boolean parameters of a root free function. |
| Standalone with `--replay` | Also unit, fixed arrays and tuples of supported values and a top-level shared reference to any such input. |
| Cargo default | No compiled witness execution. |
| Cargo with `--replay` | The same input shapes as explicit standalone replay, in an eligible public free function. See the [library binding checks](CARGO.md#confirming-a-counterexample). |
| `--no-replay` | No witness execution, including for standalone files. |

A replay requires one primitive integer or Boolean result. Array dimensions
are limited to 256 elements, nested shapes to 16 edges and all arguments
together to 1,024 nodes. A shared borrow points at a concrete local value.
An array with no elements still has a checked element type. Mutable
references, references inside a product, user-defined layouts, arbitrary
collections, reference results and cross-target execution are unsupported.
The failure of a loop or recursion measure alone is never replay evidence
of a contract violation.

## Evidence

The verifier builds each input from the compiler's type layout and typed
model leaves. It checks the range, signedness and presence of every leaf,
constructs tuples and arrays and requires the symbolic input allocator to
consume exactly the same bindings. No solver text is inserted as an
arbitrary Rust expression. A harness compiled with overflow checks invokes
the function and catches panics. Cargo mode first checks the target,
visibility, linked archive and code-generation capture. The harness uses
the compiled implementation and the verifier evaluates the specification
against the concrete input and output.

`replay.arguments` uses strings for typed literals. The structural cases
use a single object key. For instance, `{"tuple":["0u8"]}` is a singleton
tuple, `{"tuple":[]}` is unit and `{"shared":{"array":["255u8","0u8"]}}`
is a shared borrow of two bytes. The `counterexample` map uses the original
leaf names, such as `data[0].0`. A single example can demonstrate a
failure. It cannot establish a universal property.

The optional `z3_unique_result` comes from separate solver queries. With the
inputs fixed, find a representable output satisfying all exit clauses, then
refute any different legal output. The query uses no facts from the failing
path. If the contract allows several outputs, has no permitted output, or
the query fails, the field is absent. These expectations always depend on
Z3, including in AnTT mode. See [guarded regression generation](INTEGRATIONS.md)
for turning a reviewed counterexample into a test.
