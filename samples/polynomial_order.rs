// Pairing the larger factors together maximizes the sum of products.
#[provably::lemma]
#[provably::requires(a <= b && x <= y)]
#[provably::ensures(a * y + b * x <= a * x + b * y)]
pub fn rearrangement(a: u8, b: u8, x: u8, y: u8) {}

// Adding one extra term x makes this a polynomial upper bound. The
// mathematical sixth power is a specification-only intermediate.
#[provably::lemma]
#[provably::ghost(sixth = (x + y) * (x + y) * (x + y) * (x + y) * (x + y) * (x + y))]
#[provably::ensures(sixth * (x + y) <= x * sixth + y * sixth + x)]
pub fn distributed_upper_bound(x: u8, y: u8) {}
