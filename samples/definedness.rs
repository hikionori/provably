// Division and unwrap in contracts must be defined whenever evaluated.

#[ensures(implies(y != 0, result == x / y))]
#[ensures(y != 0 || result == 0)]
pub fn divide_or_zero(x: u8, y: u8) -> u8 {
    if y == 0 { 0 } else { x / y }
}

#[requires(y != 0)]
#[requires(x % y == 0)]
#[ensures(result == x / y)]
pub fn exact_division(x: u8, y: u8) -> u8 {
    x / y
}

#[ensures(value.is_none() || result == value.unwrap())]
#[ensures(!value.is_none() || result == 0)]
pub fn option_or_zero(value: Option<u8>) -> u8 {
    match value {
        Some(n) => n,
        None => 0,
    }
}

#[requires(v.is_ok())]
#[ensures(result == v.unwrap())]
pub fn get_success(v: Result<u8, bool>) -> u8 {
    v.unwrap()
}
