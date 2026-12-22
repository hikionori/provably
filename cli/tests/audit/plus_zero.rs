#[provably::ensures(result == (if x > 1 { y } else { 2 }) + 0)]
pub fn sample(x: i8, y: i8) -> i8 {
    if x <= 0 { 2 } else { y }
}
