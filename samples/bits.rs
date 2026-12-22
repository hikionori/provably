#[provably::ensures(result + x == u8::MAX)]
pub fn invert(x: u8) -> u8 {
    !x
}
#[provably::ensures(result + x == -1)]
pub fn signed_invert(x: i8) -> i8 {
    !x
}
#[provably::ensures(result == x % 16)]
pub fn low_nibble(x: u8) -> u8 {
    x & 15
}
#[provably::ensures(result == ((x + 128) % 16))]
pub fn signed_low(x: i8) -> i8 {
    x & 15
}
#[provably::ensures(result == x / 16 * 16)]
pub fn high_nibble(x: u8) -> u8 {
    0xf0 & x
}
#[provably::ensures(result == x % 2 + (x/4)%2*4 + (x/16)%2*16 + (x/64)%2*64)]
pub fn even_bits(x: u8) -> u8 {
    x & 0x55
}
#[provably::ensures(result == x % 128 + 128)]
pub fn tag(x: u8) -> u8 {
    x | 128
}
#[provably::ensures(result == if x<128{x+128}else{x-128})]
pub fn toggle(x: u8) -> u8 {
    x ^ 128
}
#[provably::ensures(result == x % 64 * 4)]
pub fn times_four(x: u8) -> u8 {
    x << 2
}
#[provably::ensures(result == x / 16)]
pub fn top_nibble(x: u8) -> u8 {
    x >> 4u32
}
#[provably::ensures(result*2 <= x && x < (result+1)*2)]
pub fn arithmetic(x: i8) -> i8 {
    x >> 1u64
}
#[provably::ensures(result == ((x*2 + 384)%256 - 128))]
pub fn signed_double(x: i8) -> i8 {
    x << 1u16
}
#[provably::ensures(result == ((x+128)/16*16 - 128))]
pub fn signed_block(x: i8) -> i8 {
    x & -16
}
#[provably::ensures(result == x / 16 * 16)]
pub fn clear_nibble(x: u8) -> u8 {
    x & !15
}
