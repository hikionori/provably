use provably::prelude::*;

// Separate headers, each with a candidate invariant and measure inferred from its test.
#[ensures(result == 0)]
pub fn round_trip(n: u8) -> u8 {
    let mut i = 0;
    while i < n {
        i += 1;
    }
    while i > 0 {
        i -= 1;
    }
    i
}

// Header numbers follow source order. An inner iteration must preserve
// facts the outer induction needs, including the current outer index.
#[loop_invariant(at_loop(0, i <= n))]
#[loop_invariant(at_loop(0, total == 2 * i))]
#[decreases(at_loop(0, n - i))]
#[loop_invariant(at_loop(1, j <= 2))]
#[loop_invariant(at_loop(1, total == 2 * i + j))]
#[decreases(at_loop(1, 2 - j))]
#[ensures(result == 2 * n)]
pub fn nested(n: u8) -> u16 {
    let mut i = 0;
    let mut total = 0u16;
    while i < n {
        let mut j = 0;
        while j < 2 {
            total += 1;
            j += 1;
        }
        i += 1;
    }
    total
}

#[decreases(*n)]
#[ensures(*n == 0)]
pub fn drain(n: &mut u8) {
    while *n > 0 {
        *n -= 1;
    }
}

#[requires(n < u8::MAX)]
#[ensures(result == n + 1)]
pub fn step(n: u8) -> u8 {
    n + 1
}

#[ensures(result == n)]
pub fn count_to(n: u8) -> u8 {
    let mut i = 0;
    while i < n {
        i = step(i);
    }
    i
}

#[requires(*start <= end)]
#[loop_invariant(*start <= end)]
#[decreases(end - *start)]
#[ensures(*start == end)]
#[ensures(result + old(*start) == end)]
#[loop_invariant(steps + old(*start) == *start)]
pub fn advance(start: &mut u8, end: u8) -> u8 {
    let mut steps = 0;
    while *start < end {
        *start += 1;
        steps += 1;
    }
    steps
}
