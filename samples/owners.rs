use provably::prelude::*;

#[ensures(result == *x)]
pub fn take(x: Box<u8>) -> u8 {
    *x.as_ref()
}

#[ensures(result == samples.len())]
pub fn sample_count(samples: Vec<i8>) -> usize {
    samples.len()
}

#[ensures(result == message.len())]
pub fn message_bytes(message: String) -> usize {
    let bytes = message.len();
    drop(message);
    bytes
}

#[ensures(*result == *input)]
pub fn transfer(input: Box<u8>) -> Box<u8> {
    input
}

#[ensures(result == *input)]
pub fn moved_twice(input: Box<u8>) -> u8 {
    let middle = transfer(input);
    take(middle)
}

#[ensures(implies(use_left, result == *left))]
#[ensures(implies(!use_left, result == *right))]
pub fn choose(left: Box<u8>, right: Box<u8>, use_left: bool) -> u8 {
    let picked = if use_left { left } else { right };
    *picked.as_ref()
}
