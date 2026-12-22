# Ownership and state transitions

The verification model supports a restricted set of Rust values and loans.
[Storage](../samples/storage.rs) demonstrates checked constructors, fields,
reborrowing, early returns and modular calls. [Telemetry](../samples/telemetry.rs)
covers tuples, enum matches, symbolic array writes and moves out of fields.
[Quotas](../samples/quotas.rs) demonstrates modular updates through a
borrow of an account chosen by a symbolic index. It also covers whole
account replacement and a two-dimensional array of tuples.
[Collection models](COLLECTIONS.md) describe the supported standard types.
See [implementation status](IMPLEMENTATION_STATUS.md) for project-wide limits.

## Decision

Use value semantics with named, nonescaping places for plain data. Ask Rust to
type-check and borrow-check the original program first. Treat its acceptance as
a prerequisite. Reject accesses whose behavior cannot be reduced to reads and
writes of known places. This lets the verifier prove properties of the *values*
before and after a call without claiming that it proves Rust's aliasing rules.

For example, the contract for a storage allocation can say that
`self.used == old(self.used) + n` and `self.capacity == old(self.capacity)`.
The latter is a frame condition. The body must prove it on every normal return.
A caller can only rely on a field remaining unchanged if the callee's checked
contract or checked frame says so.

### Why this approach

* [Rattle's separation logic](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/logic)
  describes which resources a computation owns. A
  [mutable reference](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/logic/ownership/src/References.antt)
  carries a ghost name and a current value. The lender obtains the last
  value through that name. This supports reasoning about effects, memory and
  sharing. Its adequacy proofs depend on Rattle's own MIR and machine semantics.
  Using AnTT to check arithmetic facts about Rust does not transfer those proofs.
* [Creusot](https://github.com/creusot-rs/creusot/blob/af05655677ba3c7b871349f0ecf5c2c45075df02/guide/src/representation_of_types/mutable_borrows.md)
  relates the current value to a prophecy for the final value. Ending a loan
  resolves the prophecy. This supports returned references and modular calls.
  Borrow identity and restrictions on observing prophetic values are essential.
  Creusot documents a contradiction possible with pairs of values alone.
  Its [type invariant rules](https://github.com/creusot-rs/creusot/blob/af05655677ba3c7b871349f0ecf5c2c45075df02/guide/src/type_invariants.md)
  also explain why unrestricted mutable access to part of a structure is subtle.
* [Aeneas](https://github.com/AeneasVerif/aeneas/tree/6aaefc2be07fd1dc53a4074c383c29b33ff369fb)
  interprets structured Rust with
  [loans and borrow identities](https://github.com/AeneasVerif/aeneas/blob/6aaefc2be07fd1dc53a4074c383c29b33ff369fb/src/llbc/Values.ml)
  and [translates](https://github.com/AeneasVerif/aeneas/blob/6aaefc2be07fd1dc53a4074c383c29b33ff369fb/src/Translate.ml)
  to pure functions. Backward functions describe how values flow back when
  regions end. For a restricted call with no escaping references, a single
  relation over entry and exit values suffices. Aeneas offers a direction for
  richer borrows, at the cost of modeling region endings and returned loans.

The implementation uses the same scalar proof backends for these value
relations as for ordinary arithmetic. It has no dependency on the ownership
mechanisms in the three comparison projects.

## Semantics and admission criteria

1. Each owned scalar or leaf field has a typed slot. The identity of a slot is
   a binding and projection path, independent of the displayed field name.
   Declaration order must never change Rust's evaluation order.
2. At entry, a shared reference supplies read-only values. Two shared references
   may alias. Considering independent values includes all aliasing cases when
   no interior mutation or identity observation is allowed. Never assume
   unequal values or addresses. Each exclusive reference supplies a distinct
   writable place, justified by valid safe Rust execution on plain data. Equal
   *contents* of two mutable references remain possible.
3. A local borrow of a statically known place denotes that same place.
   Writing through a reborrow updates the original slot. Reading a copied scalar
   yields a snapshot. The compiler must accept all uses after a move or borrow.
   Branch-dependent choices are tracked separately on each path. Array indices
   are captured when the loan is created. A move invalidates the source
   place. A partial move leaves disjoint fields intact and blocks reads of
   the entire object until the missing field is restored.
4. Snapshot input values before the first instruction. In postconditions,
   `old(...)` reads this snapshot. A mutable referent's current fields refer to
   the state at that return, including early returns. Check arithmetic safety
   on the path where the operation occurs, even if a later assignment restores
   the original value.
5. Treat type invariants as **caller obligations** at entry and **callee
   obligations** for constructed outputs and borrowed state returned to the
   caller. Temporary violation inside a function is permitted while the
   affected state remains unobservable outside that function. Require
   restoration at verified boundaries. A call checks the invariants for the
   values actually passed. A scalar field borrowed alone has no information
   about its parent, whose invariant is checked again when that parent
   crosses a boundary. An external Rust caller must establish all entry
   invariants. Deriving `Verify` does not enforce them at runtime.
6. Reject raw pointers, unsafe operations, interior mutability, unknown
   destructors, address observations, user-defined dereferencing or indexing,
   returning references and aggregates carrying loans. Do not assume that
   arbitrary code run by an implicit drop is pure. Validity is conditional on
   the input satisfying Rust's safety requirements, including any unsafe code
   in the surrounding program.

## What a call establishes

A postcondition observes the original argument binding. For a by-value
argument this is the entry value, even after reassignment. For a mutable
reference it is the current state of the original lender. Rebinding a local
name does not change the postcondition subject. A callee's mutable arguments
get fresh poststate values, constrained only by their types, checked
invariants, frames and postconditions. A caller that needs the original
capacity of a storage object can require an explicit
`#[frame(self.capacity)]` on the callee. The frame generates an equality
obligation equivalent to `self.capacity == old(self.capacity)`.

An invariant must type-check even on a payload that never occurs, such as
`None` returned from a function with result `Option<T>`. The verifier checks
each declaration against an independent scratch value. Only active payloads
contribute facts and goals in a proof. Tag guards use the compiler's logical
discriminants, including signed and 128-bit representations.

The verifier delegates lifetime evidence to the compiler's borrow checker.
There is no independent lifetime reconstruction or general heap, unwinding
or destructor model. Dropping a supported standard owner consumes a direct
local slot. Deallocation relies on the allocator assumptions in the
[collection models](COLLECTIONS.md). Borrowed collection and Box operations
also rely on those separately listed library semantics. Internal mutations are proved on
normal returns. No guarantee about unwinding through other code follows.

## Expansion criteria

Before widening the subset, test a valid implementation and a broken twin
for each new kind of access. Cases include two equal-valued but distinct
mutable arguments, possibly aliased shared arguments, writes through a
reborrow observed by the lender, branch-dependent writes, field swaps, early
returns, invariant violations, partial moves, implicit destructors and dynamic
reference selection. Compare small instances against compiled Rust. For
escaping loans, require a representation of identity and region endings and
an explicit rule for transferring obligations back to the lender.
