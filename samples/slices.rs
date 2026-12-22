use provably::prelude::*;

#[requires(i < 16)]
#[requires(i < bytes.len())]
#[ensures(bytes.len() == old(bytes.len()))]
#[ensures(forall(0, 16, |j| implies(i == j, result == old(bytes.get(j).unwrap_or(0)))))]
#[ensures(forall(0, 16, |j| implies(i == j, bytes.get(j).unwrap_or(0) == value)))]
#[ensures(forall(0, 16, |j| implies(i != j, bytes.get(j).unwrap_or(0) == old(bytes.get(j).unwrap_or(0)))))]
pub fn replace(bytes: &mut [u8], i: usize, value: u8) -> u8 {
    let previous = bytes[i];
    bytes[i] = value;
    previous
}

#[requires(bytes.len() >= 2)]
#[ensures(bytes.get(1).unwrap_or(0) == old(bytes.get(0).unwrap_or(0)))]
#[ensures(bytes.get(0).unwrap_or(0) == old(bytes.get(1).unwrap_or(0)))]
pub fn swap_head(bytes: &mut [u8]) {
    let first = bytes[0];
    bytes[0] = bytes[1];
    bytes[1] = first;
}

#[requires(!bytes.is_empty())]
#[requires(bytes.get(0).unwrap_or(0) < 255)]
#[ensures(bytes.get(0).unwrap_or(0) == old(bytes.get(0).unwrap_or(0)) + 1)]
pub fn increment(bytes: &mut [u8]) {
    bytes[0] += 1;
}

#[requires(values.len() >= 2)]
#[ensures(values.get(0).unwrap_or(0) == old(values.get(0).unwrap_or(0)))]
#[ensures(values.get(1).unwrap_or(0) == n)]
pub fn reborrow(values: &mut [i16], n: i16) {
    let item = &mut values[1];
    let nested = &mut *item;
    *nested = n;
}
