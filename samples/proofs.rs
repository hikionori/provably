// No user postcondition. Check arithmetic safety and the return domain.
#[provably::verify]
#[provably::requires(x <= 127)]
pub fn doubled(x: u8) -> u8 {
    x * 2
}

#[provably::pure]
#[provably::requires(x<255)]
#[provably::hint(x+1<=255)]
#[provably::ghost(next = x+1)]
#[provably::ensures(result==next)]
pub fn successor(x: u8) -> u8 {
    x + 1
}

#[provably::lemma]
#[provably::requires(lo<=hi)]
#[provably::ensures(hi-lo+lo==hi)]
pub fn cancellation(lo: u8, hi: u8) {}

#[provably::requires(a<=b)]
#[provably::ensures(result+a==b)]
pub fn difference(a: u8, b: u8) -> u8 {
    cancellation(a, b);
    b - a
}

#[provably::assumes(x<=10)]
#[provably::ensures(result<=100)]
pub fn square(x: u8) -> u8 {
    x * x
}

#[provably::frame(pair.1)]
#[provably::ensures(pair.0==0)]
pub fn clear_first(pair: &mut (u8, u8)) {
    pair.0 = 0;
}
