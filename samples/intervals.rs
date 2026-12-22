use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.low <= self.high)]
pub struct Interval<T> {
    low: T,
    high: T,
}

impl<T: Copy + Ord> Interval<T> {
    #[requires(low <= high)]
    #[ensures(result.low == low && result.high == high)]
    pub fn ordered(low: T, high: T) -> Self {
        Self { low, high }
    }

    #[ensures(result == self.low)]
    pub fn lower(&self) -> T {
        self.low
    }

    #[ensures(result == self.high)]
    pub fn upper(&self) -> T {
        self.high
    }
}

#[requires(left <= right)]
#[ensures(result == left)]
pub fn start(left: u8, right: u8) -> u8 {
    Interval::ordered(left, right).lower()
}

#[requires(minimum <= maximum)]
#[ensures(result == maximum)]
pub fn warmest(minimum: i16, maximum: i16) -> i16 {
    Interval::ordered(minimum, maximum).upper()
}

#[ensures(result.low == span.low && result.high == span.high)]
pub fn forward<T>(span: T) -> T {
    span
}

#[ensures(result.low <= result.high)]
pub fn checked(span: Interval<u8>) -> Interval<u8> {
    forward(span)
}

// Match both signed discriminants, including i8::MIN.
#[repr(i8)]
pub enum Reading<T> {
    Absent = -128,
    Measured(T) = 42,
}

#[ensures((result == 1) == active)]
#[ensures(result == 0 || result == 1)]
pub fn score<T: Copy>(sample: T, active: bool) -> u8 {
    let reading = if active {
        Reading::Measured(sample)
    } else {
        Reading::Absent
    };
    match reading {
        Reading::Absent => 0,
        Reading::Measured(_) => 1,
    }
}

#[ensures((result == 1) == active)]
pub fn measured(byte: u8, active: bool) -> u8 {
    score(byte, active)
}
