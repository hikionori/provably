use provably::prelude::*;

#[requires(i < data.len())]
#[requires(i < 16)]
#[ensures(data.len() == old(data.len()))]
#[ensures(forall(0, 16, |j| implies(i == j, result == old(data.get(j).unwrap_or(0)))))]
#[ensures(forall(0, 16, |j| implies(i == j, data.get(j).unwrap_or(0) == value)))]
#[ensures(forall(0, 16, |j| implies(i != j, data.get(j).unwrap_or(0) == old(data.get(j).unwrap_or(0)))))]
pub fn replace(data: &mut Vec<u8>, i: usize, value: u8) -> u8 {
    let slot = &mut data[i];
    let previous = *slot;
    *slot = value;
    previous
}

#[requires(!data.is_empty())]
#[ensures(result == old(data.get(0).unwrap_or(0)))]
#[ensures(data.len() == old(data.len()))]
#[ensures(data.get(0).unwrap_or(255) == 0)]
#[ensures(data.get(1).unwrap_or(0) == old(data.get(1).unwrap_or(0)))]
pub fn clear_head(data: &mut Vec<u8>) -> u8 {
    replace(data, 0, 0)
}

#[requires(data.len() >= 2)]
#[ensures(data.get(0).unwrap_or(0) == old(data.get(0).unwrap_or(0)))]
#[ensures(data.get(1).unwrap_or(0) == byte)]
#[ensures(result == data.get(0).unwrap_or(0))]
pub fn write_second(data: &mut Vec<u8>, byte: u8) -> u8 {
    let mut index = 1;
    let selected = &mut data[index];
    index = 0;
    *selected = byte;
    data[index]
}
