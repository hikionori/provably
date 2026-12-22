use provably::prelude::*;

#[requires(index < frame.len())]
#[ensures(forall(0, 4, |i| implies(i == index, frame[i] == byte)))]
#[ensures(forall(0, 4, |i| implies(i != index, frame[i] == old(frame[i]))))]
pub fn write_byte(frame: &mut [u8; 4], index: usize, byte: u8) {
    let destination = &mut frame[index];
    *destination = byte;
}

#[requires(index < frame.len())]
#[ensures(exists(0, 4, |i| i == index && frame[i] == result))]
pub fn read_byte(frame: &[u8; 4], index: usize) -> u8 {
    frame[index]
}

#[ensures(pair.0 == old(pair.1) && pair.1 == old(pair.0))]
pub fn reverse(pair: &mut (u8, u8)) {
    *pair = (pair.1, pair.0);
}

#[ensures(implies(primary, *a == sample && *b == old(*b)))]
#[ensures(implies(!primary, *b == sample && *a == old(*a)))]
pub fn route(a: &mut u8, b: &mut u8, primary: bool, sample: u8) {
    let output = if primary { a } else { b };
    *output = sample;
}

#[ensures(result == (*reading <= *limit))]
pub fn in_range(reading: &u8, limit: &u8) -> bool {
    *reading <= *limit
}

pub struct Channel(pub u8);
pub struct Reading {
    pub low: Channel,
    pub high: Channel,
}

#[ensures(result == reading.low.0 + reading.high.0)]
pub fn total(reading: Reading) -> u16 {
    let low = reading.low;
    low.0 as u16 + reading.high.0 as u16
}

pub enum Event {
    Missing,
    Sample(u8),
    Error,
}

#[ensures(result <= 255)]
pub fn sample_or_zero(e: Event) -> u16 {
    match e {
        Event::Missing => 0,
        Event::Sample(x) => x as u16,
        Event::Error => 0,
    }
}

#[ensures(result.is_ok() == (sample <= 7))]
#[ensures(implies(result.is_ok(), result.unwrap_or(0) == sample))]
pub fn three_bits(sample: u8) -> Result<u8, u8> {
    if sample <= 7 { Ok(sample) } else { Err(sample) }
}

#[ensures(result == input.unwrap_or(0))]
pub fn channel_or_zero(input: Option<u8>) -> u8 {
    match input {
        Some(x) => x,
        None => 0,
    }
}

#[ensures(result == input.is_err())]
pub fn is_fault(input: Result<u8, u8>) -> bool {
    match input {
        Ok(_) => false,
        Err(_) => true,
    }
}
