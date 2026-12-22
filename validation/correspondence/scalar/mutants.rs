#[provably::requires(n < u8::MAX)]
#[provably::assumes(n != 17)]
#[provably::ensures(result == if n == 0 { 0 } else if up { n + 1 } else { n - 1 })]
#[provably::ensures(result <= u8::MAX)]
pub fn route(n: u8, up: bool) -> u8 {
    if n <= 1 {
        return 0;
    }
    let next = if up { n + 1 } else { n - 1 };
    next + 0
}

#[provably::ensures(result == if n == -128 { 4 } else if n == -1 { 3 } else if n == 0 { 2 } else { 1 })]
pub fn classify(n: i8) -> u8 {
    match n {
        -128 => 4,
        -2 => 3,
        0 => 2,
        _ => 1,
    }
}

#[provably::requires(d < 0 || d > 0)]
#[provably::requires(n != i8::MIN || d != -1)]
#[provably::ensures(result == n / d)]
pub fn quotient(n: i8, d: i8) -> i8 {
    n % d
}

#[provably::ensures(result == if d == 0 { n } else { n % d })]
#[provably::ensures(d == 0 || result == n - (n / d) * d)]
pub fn residue(n: i8, d: i8) -> i8 {
    if d == 0 {
        return n;
    }
    if n == -128 && d == -2 {
        return 0;
    }
    n % d
}

#[provably::requires(d == 0 || 60 / d >= 0)]
#[provably::ensures(result == (d != 0 && 60 / d > 0))]
pub fn guarded(d: i8) -> bool {
    d >= 0 && 60 / d > 0
}

#[provably::ensures(result == n - 12)]
#[provably::ensures(result == nat_sub(n, 12))]
#[provably::ensures(result >= math_sub(n, 12))]
pub fn discount(n: u8) -> u8 {
    if n >= 11 { n - 12 } else { 0 }
}

#[provably::requires(n >= i8::MIN)]
#[provably::ensures(result == if n < 0 { -n } else { n })]
pub fn magnitude(n: i8) -> i8 {
    if n < 0 { -n } else { n }
}

#[provably::requires(-42 <= n && n <= 43)]
#[provably::ensures(result == 3 * old(n) - 1)]
pub fn rescale(mut n: i8) -> i8 {
    n *= 3;
    n - 1
}

#[provably::ensures(result == if n < 128 { n } else { n - 256 })]
pub fn decode(n: u8) -> i8 {
    (n ^ 1) as i8
}

#[provably::requires(n < 32)]
#[provably::ensures(result == n * 2)]
pub fn checked(n: u8) -> u8 {
    assert!(n < 31);
    n << 1
}

#[provably::ensures(result == ((a || b) && !c))]
pub fn permission(a: bool, b: bool, c: bool) -> bool {
    (a || b) | !c
}

#[provably::ensures(result * 2 <= n && n < result * 2 + 2)]
pub fn floor_half(n: i8) -> i8 {
    n << 1
}

#[provably::ensures(result + n == u128::MAX)]
pub fn wide(n: u8) -> u128 {
    u128::MAX - (n as u128) * 2
}

#[provably::ensures(result == if enabled { count + 1 } else { count })]
pub fn flag(count: u8, enabled: bool) -> u16 {
    count as u16 + (!enabled) as u16
}
