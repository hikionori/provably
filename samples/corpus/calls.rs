#[provably::requires(x < 255)]
#[provably::ensures(result == x + 1)]
pub fn step(x: u8) -> u8 {
    x + 1
}

// The first call's postcondition establishes the second call's precondition.
#[provably::requires(n <= 253)]
#[provably::ensures(result == n + 2)]
pub fn twice(n: u8) -> u8 {
    step(step(n))
}

// Separate results must be fresh even for two calls to the same function.
#[provably::requires(left < 255 && right < 255)]
#[provably::ensures(result == left + right + 2)]
pub fn grow_both(left: u8, right: u8) -> u16 {
    step(left) as u16 + step(right) as u16
}

#[provably::ensures((n == 255 && result == n) || result == n + 1)]
pub fn guarded_step(n: u8) -> u8 {
    if n < 255 { step(n) } else { n }
}
