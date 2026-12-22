use provably::prelude::*;

#[requires(value.is_some())]
#[ensures(result == value.unwrap_or(0))]
pub fn present(value: Option<u16>) -> u16 {
    value.unwrap()
}

#[requires(reply.is_ok())]
#[ensures(result == reply.unwrap_or(false))]
pub fn accepted(reply: Result<bool, i16>) -> bool {
    reply.unwrap()
}

#[ensures(result == input.unwrap_or(0))]
pub fn read_or_zero(input: Result<i8, u8>) -> i8 {
    if input.is_err() {
        return 0;
    }
    input.unwrap()
}
