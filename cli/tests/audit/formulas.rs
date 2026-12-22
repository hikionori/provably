// The input condition excludes exactly y=0 and x/y<0. Rust divides after widening.
#[provably::requires(y != 0 && x / y >= 0)]
#[provably::ensures(result == x - (x / y) * y)]
pub fn reconstruct(x: i8, y: i8) -> i16 {
    (x as i16) % (y as i16)
}

#[provably::requires(y != 0 && x / y >= 0)]
#[provably::ensures(result == x - (x / y) * y)]
pub fn reconstruct_bad(x: i8, y: i8) -> i16 {
    (x as i16) % (y as i16) + 1
}

// Exactly 64 index pairs. 63 is attained only on the final pair.
#[provably::ensures(result == exists(0, 8, |i| exists(0, 8, |j| old(x) == old(8 * i + j))))]
pub fn upper(x: i8) -> bool {
    0 <= x && x < 64
}

#[provably::ensures(result == exists(0, 8, |i| exists(0, 8, |j| old(x) == old(8 * i + j))))]
pub fn upper_bad(x: i8) -> bool {
    0 <= x && x < 63
}

#[provably::ensures(result == forall(0, 4, |i| (if x == i { true } else { (x - i) / (i - x) == -1 })))]
pub fn nonzero(x: i8) -> bool {
    true
}

#[provably::ensures(result == forall(0, 4, |i| (if x == i { true } else { (x - i) / (i - x) == -1 })))]
pub fn nonzero_bad(x: i8) -> bool {
    x != 3
}
