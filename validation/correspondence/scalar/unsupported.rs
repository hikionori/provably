#[provably::ensures(result == n)]
pub fn wrap(n: u8) -> u8 {
    n.wrapping_add(1)
}

#[provably::ensures(result <= x)]
pub fn two_masks(x: u8, y: u8) -> u8 {
    x & y
}

#[provably::ensures(result == x)]
pub fn float_identity(x: f32) -> f32 {
    x
}
