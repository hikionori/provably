#[requires(x < u128::MAX)]
#[ensures(result == x+1)]
pub fn inc(x: u128) -> u128 {
    x + 1
}
#[requires(x > i128::MIN)]
#[ensures(result == -x)]
pub fn invert(x: i128) -> i128 {
    -x
}
#[ensures(result == (x == -1 || x == i128::MIN))]
pub fn signed_tag(x: i128) -> bool {
    match x {
        i128::MIN | -1 => true,
        _ => false,
    }
}
#[ensures(result == (x == u128::MAX))]
pub fn unsigned_tag(x: u128) -> bool {
    match x {
        u128::MAX => true,
        _ => false,
    }
}
#[ensures(result == u128::MAX)]
pub fn biggest() -> u128 {
    u128::MAX
}
#[requires(x == u128::MAX)]
#[ensures(result == -1)]
pub fn truncate(x: u128) -> i8 {
    x as i8
}
#[requires(x == -1)]
#[ensures(result == u128::MAX)]
pub fn extend(x: i8) -> u128 {
    x as u128
}
#[requires(x == i128::MIN)]
#[ensures(result == 170141183460469231731687303715884105728)]
pub fn bits(x: i128) -> u128 {
    x as u128
}
