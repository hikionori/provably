#[provably::requires(12 / d > 0)]
#[provably::ensures(result == d)]
pub fn undefined_entry(d: u8) -> u8 {
    d
}

#[provably::requires(d <= 12)]
#[provably::ensures(result == 12 / d)]
pub fn undefined_exit(d: u8) -> u8 {
    if d == 0 { 0 } else { 12 / d }
}
