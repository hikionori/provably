// -128 has no positive counterpart in i8.
#[provably::requires(value > -128)]
#[provably::ensures(result >= 0)]
#[provably::ensures(result == value || result == -value)]
pub fn magnitude(value: i8) -> i8 {
    if value < 0 { -value } else { value }
}

#[provably::requires(level + change >= -128 && level + change <= 127)]
#[provably::ensures(result == level + change)]
pub fn adjust(level: i8, change: i8) -> i8 {
    level + change
}

#[provably::requires(t > -128)]
#[provably::ensures(result + 1 == t)]
pub fn previous(t: i8) -> i8 {
    t - 1
}

#[provably::requires(start <= end && end - start <= 127)]
#[provably::ensures(result >= 0 && start + result == end)]
pub fn duration(start: i8, end: i8) -> i8 {
    end - start
}

#[provably::requires(offset > -128)]
#[provably::ensures(offset + result == 0)]
pub fn opposite(offset: i8) -> i8 {
    -offset
}

#[provably::requires(x >= -42 && x <= 42)]
#[provably::ensures(result == 3 * x)]
pub fn scale(x: i8) -> i8 {
    x * 3
}

#[provably::requires(divisor != 0)]
#[provably::requires(dividend != -128 || divisor != -1)]
#[provably::ensures(result == dividend / divisor)]
pub fn quotient(dividend: i8, divisor: i8) -> i8 {
    dividend / divisor
}

// Rust also panics on MIN % -1, even though the mathematical remainder is zero.
#[provably::requires(y != 0)]
#[provably::requires(x != -128 || y != -1)]
#[provably::ensures(result == x % y)]
pub fn residual(x: i8, y: i8) -> i8 {
    x % y
}

// Rounding is towards zero, including for negative odd integers.
#[provably::ensures((sample >= 0 && 2 * result <= sample && sample <= 2 * result + 1) || (sample < 0 && 2 * result >= sample && sample >= 2 * result - 1))]
pub fn half(sample: i8) -> i8 {
    sample / 2
}

#[provably::ensures((x < 0 && result == -1) || (x == 0 && result == 0) || (x > 0 && result == 1))]
pub fn direction(x: i8) -> i8 {
    match x {
        ..=-1 => -1,
        0 => 0,
        _ => 1,
    }
}
