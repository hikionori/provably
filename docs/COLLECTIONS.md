# Collection contracts

Try the examples with a compatible compiler adapter, Z3 and AnTT installed.

```sh
cargo provably check samples/telemetry.rs --backend antt
cargo provably check samples/collections.rs --backend z3
cargo provably check samples/maps.rs --backend z3
cargo provably check samples/vector.rs --backend antt
cargo provably check samples/slices.rs --backend z3
cargo provably check samples/fallible.rs --backend z3
cargo provably check samples/owners.rs --backend antt
cargo provably check samples/logical.rs --backend antt
cargo provably check samples/ordering.rs --backend antt
cargo provably check samples/shrink.rs --backend z3
cargo provably check samples/quotas.rs --backend z3
```

## Fixed arrays

Arrays up to 256 elements are finite products. Aggregate layouts also have a
budget of 1,024 nodes and depth 32. Symbolic indices work for primitive
scalars, plain structs, tuples and nested arrays. Each index must lie in the
corresponding dimension, including in a contract. For example, the contract
`#[ensures(audit[i][zone].0 == units)]` generates separate checks for
`i` and `zone`. The executable body must also satisfy Rust's bounds checks.

In the [account quota example](../samples/quotas.rs), each account must keep
usage within its limit and suspended accounts must have zero usage. The
verifier checks the invariants of **every** account after `reserve` passes
`&mut accounts[slot]` to another verified function. The postconditions also
prove that other accounts keep their prior usage and limits.

A symbolic read selects each scalar leaf by a balanced tree of conditional
expressions. Writes update only the relevant fields. At physical position
`(r, c)` the new value of a selected field is
`if i == r && zone == c { new } else { old }`. Borrowing an element captures
the index expressions before later writes to the index variables. The
verifier checks the size cost of expanding the conditions across all
selected leaves before building the update. The aggregate expression limit
is 32,768 nodes. Dynamic selection of an array element that contains an
enum, partially moved value, loan or library owner remains unsupported.

`forall(0, 4, |i| ...)` and `exists(0, 4, |i| ...)` expand over the half-open
range from zero through three. The bounds must reduce to integer constants
with a nonempty range. Use distinct index names in nested quantifiers. The
product of the range sizes along each nesting path may be at most 64.
The check covers every index in each stated finite range.
See [Finite quantifiers](VERIFICATION_MODEL.md#finite-quantifiers).

## Slices, vectors and text

A shared slice of booleans or primitive integers has a symbolic length and
a prefix of 16 symbolic values. The same model applies to shared
`Vec<T, Global>`. Length ranges over all possible Rust lengths from zero to
`isize::MAX / size_of::<T>()` on the compilation target. It can exceed 16.
Each executable element read has two independent obligations.

1. The index is less than the actual length.
2. The index is less than 16, so the selected value exists in the model.

Failure of the second obligation describes a verification limit. A model
showing index 16 and length 17 does not establish a Rust panic. Use an
explicit precondition when the operation is intended only for the prefix.
No result on that restricted domain establishes correctness for larger indices.

In a contract, `data.get(i).is_some()` and `data.get(i).is_none()` observe
membership at a mathematical integer index. Negative indices are absent.
`data[i]` and `data.get(i).unwrap()` require proof that the index is
nonnegative, in bounds and below 16. The total observation
`data.get(i).unwrap_or(default)` returns the default when the index is absent.
An index of 20 is therefore allowed when the sequence has length 20 or
less. If index 20 might be present, the verifier cannot establish the
obligation to stay within the represented prefix.
`&str` and `&String` expose `len()` in UTF-8 bytes and `is_empty()`. Character
count, slicing and byte reads on text remain unsupported.

### Logical sequence operations

The [logical examples](../samples/logical.rs) use these observations in
contracts. They introduce no executable methods or runtime dispatch.

| Expression | Meaning |
|---|---|
| `a.contains(x)` | At least one element equals the scalar `x` |
| `a.is_sorted()` | Adjacent integer elements are nondecreasing |
| `a.is_strictly_sorted()` | Each integer element is strictly less than the next |
| `a.all_equal()` | All integer or boolean elements are equal |
| `a.sum()` | Mathematical integer sum over all elements, with zero for the empty sequence |
| `a.ext_eq(b)` | Equal lengths and equal scalar elements at every index |

Each observation above requires complete information about the sequence.
For each slice or vector the verifier emits a separate obligation that
its length is at most 16. Arrays are represented in full. Equality can
compare sequences with matching element types across different collection
forms, such as a slice and an array. Only integers support summation and
ordering. Arithmetic in the body must still be safe for the Rust result type.

### Prefixes and contiguous ranges

For longer inputs, specify just the part the function observes. For
example, `data.prefix_eq(old(data), i)` checks that a write leaves every
element before index `i` unchanged. A prefix comparison requires its count
to be nonnegative and within both represented ranges. Either sequence can
be longer than 16.

The [packet examples](../samples/ordering.rs) compare two bounds following
a header byte. The payload past index 2 may have any length.

```rust
#[requires(packet.len() >= 3)]
#[ensures(result == packet.range_is_sorted(1, 3))]
pub fn valid_bounds(packet: &[i8]) -> bool {
    packet[1] <= packet[2]
}
```

| Expression | Meaning on indices `lo..hi` |
|---|---|
| `a.range_is_sorted(lo, hi)` | Nondecreasing integer elements |
| `a.range_is_strictly_sorted(lo, hi)` | Strictly increasing integer elements |
| `a.range_all_equal(lo, hi)` | All integer or boolean elements agree |
| `a.range_contains(lo, hi, x)` | Some element equals `x` |

The endpoints are mathematical integers. Each use must establish
`0 <= lo`, `lo <= hi` and `hi <= a.len()`. Slices and vectors also require
`hi <= 16`, even for an empty range. For example, `a.range_all_equal(14, 16)`
can be verified on a 1,024-element vector, while `a.range_all_equal(15, 17)`
would require observing an unrepresented element. The verifier checks the
entire requested range. The total length retains its full Rust domain.

The lower endpoint is included and the upper endpoint is excluded.
Only adjacent pairs with both indices in the range contribute to ordering
or equality. This excludes padding beyond the current length, including
cells removed by `Vec::truncate`. Empty and singleton sequences satisfy
all three order and equality predicates. Membership is false on the empty
sequence. These rules apply to both whole sequences and subranges.

### Mutable slices and vectors

For `&mut [T]` or `&mut Vec<T>`, a checked mutable index creates an exclusive loan of the
selected scalar. It captures the index at borrow time, just like a fixed
array loan. Each write through it updates the lender without changing the
length. Check [the vector examples](../samples/vector.rs) for a replacement
function that returns the previous value, proves exactly which modeled cells
can change and enables a caller to preserve another cell.

The [slice examples](../samples/slices.rs) also cover assignment, compound
assignment with checked overflow and reborrowing. The compiler adapter
recognizes a pair of adjacent instructions used by the pinned compiler to
read slice length. The first must produce a compiler-only
`FakeForPtrMetadata` temporary with a direct mutable slice source. The next
must consume it to obtain the length. The temporary must have exactly one
definition and one use. The adapter replaces this pair with the slice length
observation, preserving the compiler's bounds assertion. A handwritten
`&raw const` or `&raw mut` fails this check. Each access also verifies its
own length and prefix guards.

At a modular call the verifier gives the collection a fresh poststate. If the
caller depends on unchanged length or contents, include corresponding
postconditions in the callee's contract. A frame over the first 16 elements
says nothing about later elements. Growing a vector, changing capacity or
inspecting its allocation remain unsupported.

### Nonallocating updates

[These examples](../samples/shrink.rs) use the following operations on
standard collections. The compiler adapter emits an explicit assignment
through the mutable receiver for each state change. The verifier captures
the return value before the update and consumes the actual loan. A loop
containing such a write is currently rejected, like any loop that writes
through a loan.

| Operation | Poststate and guard |
|---|---|
| `Vec::clear` and `String::clear` | Length zero for any valid initial length |
| `Vec::truncate(n)` | Length becomes the minimum of the former length and `n`. Surviving elements retain their values |
| `Vec::pop()` | Requires a proof that the previous length is at most 16. Returns `None` on empty input. Otherwise returns the former last element and reduces the length by one |
| `HashMap::clear` and `HashSet::clear` | No keys remain present |
| `HashMap::remove(&k)` | Returns the previous optional value and removes only `k` |
| `HashSet::remove(&k)` | Returns whether `k` was present and removes only `k` |

The guard on `pop` is a limit of the element model. Empty input is safe.
For example, after `xs.truncate(16)`, the call `xs.pop()` is provable even
when the original sequence was much longer. Neither clearing nor
truncating exposes old values past the resulting length. Text truncation
at arbitrary positions still requires a UTF-8 boundary model and is
unsupported. The verifier relies on standard library behavior for these
operations, including the absence of custom element destructors, hashing
callbacks or allocator side effects on other modeled state.

## Option, Result and borrowed Box

Pattern matching uses the compiler discriminant and only the corresponding
payload. Supported total observations include `is_some()`, `is_none()`,
`is_ok()`, `is_err()` and `unwrap_or(default)` for a scalar successful value
in a type with no destructor. The default is an ordinary evaluated argument.

A call to `unwrap()` in code or a specification requires a proof of `is_some()` or `is_ok()` on
every path that reaches it. Both success and error payloads must be primitive
integers or booleans. [These functions](../samples/fallible.rs) use a
precondition or an early return to establish the guard. An absent value is
a panic path, even if a postcondition could hold for some fallback.

For `&Box<T, Global>` or `&mut Box<T, Global>` where `T` is an integer or bool,
write `**x` in contracts and `*x.as_ref()` or `*x.as_mut()` in the executable
body. The corresponding explicit `Deref` and `DerefMut` calls are supported.
A mutable loan denotes the original contained value and can be reborrowed.
The syntax `**x` in executable code currently produces raw pointer operations
outside the supported MIR.

### Moving and dropping standard owners

A top-level argument or return value may own a `Box<T>`, `Vec<T>` or
`String` with the standard global allocator. Elements of boxes and vectors
must be primitive integers or booleans. In a postcondition `*input` denotes
the entry contents of a by-value box and `*result` denotes the returned box.
[These examples](../samples/owners.rs) exercise ownership transfer, an
explicit `drop`, compiler-generated drops and conditional moves.

An ordinary move transfers the symbolic value and invalidates the source.
A supported drop, including `std::mem::drop`, invalidates an initialized
owner in a direct local slot. The borrow checker must have already ruled out
any later observation through a loan. Branches use the compiler's actual
drop flags. Projected drops, embedded owners, custom destructors, explicit
allocation, custom allocator types and boxes containing other owners remain
unsupported. A standard owner can be returned without being destroyed.

Deallocation is trusted to obey Rust's allocator contract. The model assumes
a valid allocation, no unwinding and no effects on any other live modeled
value. It tracks neither allocator state nor resource availability and
excludes guarantees about process abort. A cleanup-only resume edge is
unreachable under the checked panic guards and these assumptions. A normal
control-flow edge reaching it would create an impossible-path obligation.

## Maps and sets with boolean keys

`&HashMap<bool, V>`, for a primitive integer or boolean value type, and
`&HashSet<bool>` use the two exact membership bits for false and true.
A map also has two symbolic payloads, observed only when present. All four
domains, both keys and every possible payload are represented. Length is the
sum of the membership indicators. The verifier can check `len()`,
`is_empty()`, `contains_key(&k)`, `contains(&k)` and `map[&k]` on the
corresponding collection. An index operation must prove the key is present.

Use logical, unborrowed keys in contracts. For example,
`prices.get(premium).unwrap_or(default)` denotes the price when the entry
exists and the fallback otherwise. The executable body can use an explicit
`contains_key` branch before indexing. A contract can also observe
`get(key).is_some()` or `get(key).is_none()`. The expressions `prices[key]`
and `prices.get(key).unwrap()` require key membership.

The logical operation `a.ext_eq(b)` compares two sets by membership or two
maps by membership and equality of all **present** values of the same type.
`a.same_keys(b)` permits comparing maps of different value types. A map also
supports `contains_value(x)` and, for integer values, the mathematical
`sum_values()`. Empty maps have sum zero, regardless of their symbolic
padding. The set relations `is_subset`, `is_superset` and `is_disjoint`
quantify over both boolean keys. No size assumption is needed.

The model requires the standard library definitions, default random state
and global allocator, resolved by the compiler. Custom hashers could panic
or have side effects. They are unsupported, as are insertion, nonboolean
keys, iteration order and capacity. Mutable references support the removal
and clearing operations above. No assumption about collision freedom
is used.

## Trust boundary

Library models rely on the documented sequential behavior of the exact
standard library operations selected by the compiler adapter, including
index checks and valid input layouts. The verifier does not symbolically
execute standard library internals. Rust must accept the original borrows.
The proof concerns contract observations, machine arithmetic and modeled
panics. It gives no guarantee about memory consumption, allocation failure
or external code. A backend proof rechecks the translated obligations
under these assumptions. See [ownership](OWNERSHIP.md) and the
[trust model](TRUST_MODEL.md).
