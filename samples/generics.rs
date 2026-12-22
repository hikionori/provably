use provably::prelude::*;

// One definition, two checked specializations with different machine domains.
#[pure]
#[ensures(result >= x && result >= y)]
#[ensures(result == x || result == y)]
pub fn larger<T: Copy + Ord>(x: T, y: T) -> T {
    if x > y { x } else { y }
}

#[ensures(result >= current && result >= incoming)]
pub fn high_water(current: u8, incoming: u8) -> u8 {
    larger(current, incoming)
}

#[ensures(result >= indoor && result >= outdoor)]
pub fn warmer(indoor: i16, outdoor: i16) -> i16 {
    larger(indoor, outdoor)
}

#[requires(N > 0)]
#[ensures(result == frame[0])]
pub fn first<const N: usize>(frame: [u8; N]) -> u8 {
    frame[0]
}

#[ensures(result == frame[0])]
pub fn header(frame: [u8; 4]) -> u8 {
    first(frame)
}

pub trait Tick {
    type Reading;
    #[pure]
    #[requires(self < 255)]
    #[ensures(result == self + 1)]
    fn tick(self) -> Self::Reading;
}

impl Tick for u8 {
    type Reading = u8;
    #[requires(self <= 254)]
    fn tick(self) -> u8 {
        self + 1
    }
}

#[requires(n < 255)]
#[ensures(result == n + 1)]
pub fn advance<T: Tick<Reading = u8>>(n: T) -> u8 {
    n.tick()
}

#[requires(n < 255)]
#[ensures(result > n)]
pub fn next_byte(n: u8) -> u8 {
    advance(n)
}
