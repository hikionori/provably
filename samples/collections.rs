use provably::prelude::*;

#[ensures(result == data.get(0).unwrap_or(fallback))]
pub fn first(data: &[u8], fallback: u8) -> u8 {
    if data.is_empty() { fallback } else { data[0] }
}

#[requires(index < data.len())]
#[requires(index < 16)]
#[ensures(forall(0, 16, |i| implies(i == index, result == data.get(i).unwrap_or(0))))]
pub fn prefix(data: &[i16], index: usize) -> i16 {
    data[index]
}

#[ensures(result <= isize::MAX)]
#[ensures(result == samples.len() * 4)]
pub fn bytes(samples: &[u32]) -> usize {
    samples.len() * 4
}

#[ensures(result == data.get(1).unwrap_or(0))]
pub fn second(data: &Vec<u8>) -> u8 {
    if data.len() >= 2 { data[1] } else { 0 }
}

#[ensures(result == name.len())]
pub fn utf8_bytes(name: &String) -> usize {
    name.len()
}

#[ensures(result == (text.len() == 0))]
pub fn empty(text: &str) -> bool {
    text.is_empty()
}

#[ensures(implies(sample.is_none(), result == fallback))]
#[ensures(implies(sample.is_some(), result == sample.unwrap_or(0)))]
pub fn value(sample: Option<u8>, fallback: u8) -> u8 {
    sample.unwrap_or(fallback)
}

#[ensures(result == response.is_err())]
pub fn failed(response: Result<u8, i8>) -> bool {
    !response.is_ok()
}

#[ensures(result == **x)]
pub fn boxed(x: &Box<u8>) -> u8 {
    *x.as_ref()
}

#[requires(**x < 255)]
#[ensures(**x == old(**x) + 1)]
pub fn bump(x: &mut Box<u8>) {
    let counter = x.as_mut();
    let nested = &mut *counter;
    *nested += 1;
}

#[requires(**x <= 253)]
#[ensures(**x == old(**x) + 2)]
pub fn twice(x: &mut Box<u8>) {
    bump(x);
    bump(x);
}
