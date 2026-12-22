//! Shift counts can be inputs. Their safety conditions remain explicit.

#[provably::requires(0 <= k && k < 8)]
#[provably::ensures(implies(k == 0, result == (x % 2 == 1)))]
#[provably::ensures(implies(k == 7, result == (x >= 128)))]
pub fn test_bit(x: u8, k: i8) -> bool {
    ((x >> k) & 1) != 0
}

#[provably::requires(k < 8)]
#[provably::ensures(result <= x)]
#[provably::ensures(implies(k == 0, result == x))]
#[provably::ensures(implies(k == 7, result == x % 2))]
pub fn keep_low(x: u8, k: u8) -> u8 {
    (x << k) >> k
}

#[provably::ensures(result <= x)]
#[provably::ensures(implies(k < 0 || k >= 8, result == x))]
pub fn guarded(x: u8, k: i16) -> u8 {
    if k < 0 || k >= 8 { x } else { x >> k }
}

#[provably::requires(k < 8)]
#[provably::ensures(result % 2 == 1)]
pub fn low_mask(k: u32) -> u8 {
    u8::MAX >> k
}

#[provably::requires(k < 16)]
#[provably::ensures(0 < result && result <= 32768)]
#[provably::ensures(implies(k == 15, result == 32768))]
pub fn one_hot(k: u128) -> u16 {
    1u16 << k
}

#[provably::requires(0 <= k && k < 16)]
#[provably::ensures((result < 0) == (x < 0))]
pub fn preserve_sign(x: i16, k: i32) -> i16 {
    x >> k
}

#[provably::requires(k < 16)]
#[provably::ensures(k == 0 || result % 2 == 0)]
pub fn signed_scale(x: i16, k: u32) -> i16 {
    x << k
}
