#[provably::ensures(result == x * x - y * y)]
pub fn squares(x: i8, y: i8) -> i32 {
    let a = x as i32;
    let b = y as i32;
    (a + b) * (a - b)
}

#[provably::ensures(result == x * x - y * y)]
pub fn squares_bad(x: i8, y: i8) -> i32 {
    let a = x as i32;
    let b = y as i32;
    (a + b) * (b - a)
}

#[provably::ensures(result == x*x*x - 3*x*x*y + 3*x*y*y - y*y*y)]
pub fn cube(x: i8, y: i8) -> i32 {
    let d = x as i32 - y as i32;
    d * d * d
}

#[provably::ensures(result == x*x*x - 3*x*x*y + 3*x*y*y - y*y*y)]
pub fn cube_bad(x: i8, y: i8) -> i32 {
    let d = x as i32 - y as i32;
    d * d * (d + 1)
}

// The unbounded products here exceed 2^128. Rust only executes the identity.
#[provably::ensures(result == (x + u128::MAX) * (u128::MAX + 1) - ((x + u128::MAX) * u128::MAX + u128::MAX))]
pub fn wide(x: u8) -> u8 {
    x
}

#[provably::ensures(result == (x + u128::MAX) * (u128::MAX + 1) - ((x + u128::MAX) * u128::MAX + u128::MAX))]
pub fn wide_bad(x: u8) -> u8 {
    if x == 255 { 0 } else { x }
}

// The formal divisor is -1 and the dividend can be negative, zero, or positive.
#[provably::ensures(result == (x * x - y * y) / (-1))]
pub fn negated(x: i8, y: i8) -> i32 {
    let a = x as i32;
    let b = y as i32;
    b * b - a * a
}

#[provably::ensures(result == (x * x - y * y) / (-1))]
pub fn negated_bad(x: i8, y: i8) -> i32 {
    let a = x as i32;
    let b = y as i32;
    a * a - b * b
}
