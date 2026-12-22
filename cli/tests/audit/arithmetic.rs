#[provably::ensures(result == x * y)]
pub fn widen_product_i8_original(x: i8, y: i8) -> i16 { x as i16 * y as i16 }

#[provably::ensures(result == x * y)]
pub fn widen_product_i8_mutant(x: i8, y: i8) -> i16 { (x * y) as i16 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn cast_i8_u128_original(x: i8) -> u128 { x as u128 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn cast_i8_u128_mutant(x: i8) -> u128 { (!x) as u128 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn cast_i16_u128_original(x: i16) -> u128 { x as u128 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn cast_i16_u128_mutant(x: i16) -> u128 { (!x) as u128 }

#[provably::ensures(result == if x < 0 { u128::MAX + 1 + x } else { x })]
pub fn sign_extension_chain_original(x: i8) -> u128 { x as i16 as i64 as i128 as u128 }

#[provably::ensures(result == if x < 0 { u128::MAX + 1 + x } else { x })]
pub fn sign_extension_chain_mutant(x: i8) -> u128 { x as u8 as u128 }

#[provably::ensures(result == if x < 0 { x + u8::MAX + 1 } else { x })]
pub fn reinterpret_i8_original(x: i8) -> u8 { x as u8 }

#[provably::ensures(result == if x < 0 { x + u8::MAX + 1 } else { x })]
pub fn reinterpret_i8_mutant(x: i8) -> u8 { (x >> 1) as u8 }

#[provably::ensures(result == if x < 0 { x + u16::MAX + 1 } else { x })]
pub fn reinterpret_i16_original(x: i16) -> u16 { x as u16 }

#[provably::ensures(result == if x < 0 { x + u16::MAX + 1 } else { x })]
pub fn reinterpret_i16_mutant(x: i16) -> u16 { (x >> 1) as u16 }

#[provably::ensures(result == if x < 0 { x + u32::MAX + 1 } else { x })]
pub fn reinterpret_i32_original(x: i32) -> u32 { x as u32 }

#[provably::ensures(result == if x < 0 { x + u32::MAX + 1 } else { x })]
pub fn reinterpret_i32_mutant(x: i32) -> u32 { (x >> 1) as u32 }

#[provably::ensures(result == if x < 0 { x + u64::MAX + 1 } else { x })]
pub fn reinterpret_i64_original(x: i64) -> u64 { x as u64 }

#[provably::ensures(result == if x < 0 { x + u64::MAX + 1 } else { x })]
pub fn reinterpret_i64_mutant(x: i64) -> u64 { (x >> 1) as u64 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn reinterpret_i128_original(x: i128) -> u128 { x as u128 }

#[provably::ensures(result == if x < 0 { x + u128::MAX + 1 } else { x })]
pub fn reinterpret_i128_mutant(x: i128) -> u128 { (x >> 1) as u128 }

#[provably::ensures(result == if x < 0 { x + usize::MAX + 1 } else { x })]
pub fn reinterpret_isize_original(x: isize) -> usize { x as usize }

#[provably::ensures(result == if x < 0 { x + usize::MAX + 1 } else { x })]
pub fn reinterpret_isize_mutant(x: isize) -> usize { (x >> 1) as usize }

#[provably::ensures(result == ((x + 256) % 256) / 2)]
pub fn cast_shift_order_original(x: i8) -> u8 { (x as u8) >> 1 }

#[provably::ensures(result == ((x + 256) % 256) / 2)]
pub fn cast_shift_order_mutant(x: i8) -> u8 { (x >> 1) as u8 }
