// Widen before adding.
#[provably::ensures(result == left + right)]
pub fn wide_sum(left: u8, right: u8) -> u16 {
    left as u16 + right as u16
}

#[provably::ensures(result == current - previous)]
pub fn signed_delta(current: i8, previous: i8) -> i16 {
    current as i16 - previous as i16
}

#[provably::ensures(result == word % 256)]
pub fn low_byte(word: u16) -> u8 {
    word as u8
}

#[provably::ensures((byte < 128 && result == byte) || (byte >= 128 && result + 256 == byte))]
pub fn decode_byte(byte: u8) -> i8 {
    byte as i8
}

#[provably::ensures((n >= 0 && result == n) || (n < 0 && result == n + 256))]
pub fn encode_byte(n: i8) -> u8 {
    n as u8
}

#[provably::ensures((flag && result == 1) || (!flag && result == 0))]
pub fn flag_bit(flag: bool) -> u8 {
    flag as u8
}

#[provably::ensures(result == offset + 1)]
pub fn next_index(offset: u8) -> usize {
    offset as usize + 1
}

#[provably::ensures(result == sample - 128)]
pub fn zero_center(sample: u8) -> isize {
    sample as isize - 128
}
