use provably::prelude::*;

#[pure]
#[requires(n < u8::MAX)]
#[ensures(result == n + 1)]
pub fn next(n: u8) -> u8 {
    n + 1
}

#[pure]
#[ensures(result == (value >= 128))]
pub fn high(value: u8) -> bool {
    value > 127
}

#[requires(x < 254)]
#[ensures(result == crate::next(crate::next(x)))]
pub fn advance_two(x: u8) -> u8 {
    x + 2
}

#[ensures(result == if x == 255 { x } else { crate::next(x) })]
pub fn saturate(x: u8) -> u8 {
    if x < 255 { x + 1 } else { 255 }
}

#[requires(crate::high(x))]
#[ensures(result == x - 128)]
pub fn low_part(x: u8) -> u8 {
    x - 128
}
