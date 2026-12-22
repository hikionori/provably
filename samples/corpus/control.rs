#[provably::ensures((count == 0 && result == 0) || result + 1 == count)]
pub fn take_one(count: u8) -> u8 {
    if count == 0 {
        return 0;
    }
    count - 1
}

#[provably::ensures((enabled && result == price) || (!enabled && result == 0))]
pub fn optional_fee(enabled: bool, price: u8) -> u8 {
    if enabled { price } else { 0 }
}

#[provably::ensures(result == (first != second))]
pub fn changed(first: bool, second: bool) -> bool {
    (first && !second) || (!first && second)
}

// Negative discriminants must be interpreted at their signed machine width.
#[provably::ensures((result == 0) == (tag == -128))]
#[provably::ensures((result == 1) == (tag == -1))]
#[provably::ensures((result == 2) == (tag == 0))]
#[provably::ensures(result <= 3)]
pub fn tag_index(tag: i8) -> u8 {
    match tag {
        -128 => 0,
        -1 => 1,
        0 => 2,
        _ => 3,
    }
}

#[provably::ensures(result == (code >= 48 && code <= 57))]
pub fn decimal_digit(code: u8) -> bool {
    match code {
        48..=57 => true,
        _ => false,
    }
}

// The order of the guards matters when the denominator is zero.
#[provably::ensures(result == (width == 0 || total < width))]
pub fn no_full_row(total: u8, width: u8) -> bool {
    width == 0 || total / width == 0
}

#[provably::requires(index < limit)]
#[provably::ensures(result + index + 1 == limit)]
pub fn after(index: u8, limit: u8) -> u8 {
    assert!(index < limit);
    limit - index - 1
}

#[provably::requires(n <= 254)]
#[provably::ensures(result >= 5 && result > n)]
#[provably::ensures(result == 5 || result == n + 1)]
pub fn min_capacity(n: u8) -> u8 {
    let mut next = n;
    next += 1;
    if next < 5 {
        next = 5;
    }
    next
}

// Contracts refer to the original argument, even after shadowing.
#[provably::requires(value <= 125)]
#[provably::ensures(result == 2 * value + 4)]
pub fn with_header(value: u8) -> u8 {
    let value = value + 2;
    value + value
}

#[provably::ensures(result >= -8 && result <= 8)]
#[provably::ensures((value < -8 && result == -8) || (value > 8 && result == 8) || result == value)]
pub fn clamp(value: i8) -> i8 {
    if value < -8 {
        return -8;
    }
    if value > 8 {
        return 8;
    }
    value
}
