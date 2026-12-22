// Reduced standalone inputs from the finite and frontend studies.
#[provably::ensures(result == (if x < 0 { x + 65536 } else { x }))]
pub fn negative_to_unsigned_ok(x: i8) -> u16 {
    x as u16
}

#[provably::ensures(result == (x))]
pub fn roundtrip_ok(x: i8) -> i8 {
    x as u128 as i8
}

#[provably::ensures(result == (x))]
pub fn roundtrip_bad(x: i8) -> i8 {
    if x == -128 { 0 } else { x as u128 as i8 }
}

#[provably::ensures(result == (x == 0 || 10 / x > 1))]
pub fn div_or_bad(x: u8) -> bool {
    x == 0 || 10 / x >= 1
}

#[provably::ensures(result == (if x > y {
    if x <= 183 { x + 72 } else { x - 184 }
} else if y <= 183 { y + 72 } else { y - 184 }))]
pub fn wrap_peak(x: u8, y: u8) -> u8 {
    let v = if x >= y { x } else { y };
    if v >= 184 { v - 184 } else { v + 72 }
}
