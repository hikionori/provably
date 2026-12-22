# Machine integer bit operations

The compiler frontend supplies the operand type, signedness and target pointer width. Provably lowers supported integer bit operations in Rust function bodies to mathematical arithmetic. AnTT and Z3 receive the same obligations. These operations introduce no extra solver, trust switch or unchecked assumption. See [the examples](../samples/bits.rs).

```rust
#[provably::ensures(result == if x < 128 { x + 128 } else { x - 128 })]
pub fn toggle(x: u8) -> u8 {
    x ^ 128
}

#[provably::ensures(result * 2 <= x && x < (result + 1) * 2)]
pub fn arithmetic(x: i8) -> i8 {
    x >> 1u64
}
```

Contract integers are mathematical. Express bit properties through arithmetic, comparisons and conditionals. For example, `-7i8 >> 1` is `-4`, while Rust integer division `-7i8 / 2` is `-3`.

## Supported inputs

- All built-in signed and unsigned integer widths through 128 bits, plus `usize` and `isize` at the selected target's width.
- Integer complement `!x`.
- `&`, `|` and `^` with an integer mask on either side. A literal value in the symbolic state counts as a constant, including a negated signed literal, an inverted literal and full-width masks. The same operation with identical symbolic operands uses the identity for that operator.
- `<<` and `>>` with a constant shift count. The count may have a different integer type from the shifted operand. Each path must prove that the count is nonnegative and strictly less than the operand width.

Two distinct symbolic mask operands and symbolic shift counts are unsupported. An equality precondition alone does not turn an input into a literal. Methods such as `wrapping_shl` require a separate model. Large arithmetic expansions can reach expression or proof resource limits, in which case the check cannot claim success.

## Arithmetic translation

Write `w` for the bit width and `L` for the minimum value of the type, either zero or `−2^(w−1)`. The conversion back to that machine interval is `L + ((x − L) mod 2^w)` with a nonnegative remainder. Because Rust remainder follows the sign of its dividend, the encoder adds the modulus when the remainder is negative. These formulas use unbounded intermediates.

- Unsigned complement is `MAX − x`. Signed complement is `−1 − x`.
- For `x & mask`, subtract `L` from `x` so all division uses a nonnegative dividend. For each contiguous run of set bits starting at bit `b` of length `k`, retain `((floor((x − L) / 2^b) mod 2^k) * 2^b)`. Sum the retained runs. For signed values the translation has toggled the sign bit. Add `L` back exactly when the mask retained that bit.
- For an operand `x`, mask value `m` and intersection `a = x & m`, the union is `x + m − a` and the exclusive union is `x + m − 2*a`. Both identities apply bit by bit even with the negative weight of the sign bit.
- Left shift by `k` multiplies by `2^k` and converts back to the original interval. Discarding high bits is allowed. Unsigned lowering can first keep only the low `w − k` bits.
- Right shift by `k` computes `floor((x − L) / 2^k) + L / 2^k`. For every valid count, the power of two divides the bias exactly. This gives the signed arithmetic shift even for negative odd values.

The translation is part of Provably's trusted Rust semantics. The proof checker validates its arithmetic consequences. It does not prove the translation itself. Differential tests compare every byte and mask in both signed and unsigned interpretations, every legal byte shift, and every 16-bit signed input narrowed to either byte type. End-to-end tests check both backends and replay incorrect results and invalid-count panics against compiled Rust.

```sh
cargo test --locked -p cargo-provably --bin cargo-provably -- execute::bits::
cargo test --locked -p cargo-provably --test bits -- --include-ignored
```
