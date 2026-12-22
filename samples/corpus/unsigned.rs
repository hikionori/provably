// A precondition suffices to rule out unsigned underflow.
#[provably::requires(cost <= balance)]
#[provably::ensures(result + cost == balance)]
pub fn debit(balance: u8, cost: u8) -> u8 {
    balance - cost
}

// The addition in the precondition uses mathematical naturals.
#[provably::requires(stock + incoming <= 255)]
#[provably::ensures(result == stock + incoming)]
pub fn replenish(stock: u8, incoming: u8) -> u8 {
    stock + incoming
}

#[provably::requires(words <= 63)]
#[provably::ensures(result == words * 4)]
pub fn byte_count(words: u8) -> u8 {
    words * 4
}

// Both orders occur. Each path has a different safety obligation.
#[provably::ensures(result + lo == hi || result + hi == lo)]
pub fn distance(lo: u8, hi: u8) -> u8 {
    if lo <= hi { hi - lo } else { lo - hi }
}

#[provably::requires(base <= 128)]
#[provably::requires(extra <= 127)]
#[provably::ensures(result <= 180)]
#[provably::ensures(result == base + extra || (result == 180 && base + extra >= 180))]
pub fn capped(base: u8, extra: u8) -> u8 {
    let total = base + extra;
    if total > 180 { 180 } else { total }
}

#[provably::requires(a + b <= 255)]
#[provably::ensures(2 * result <= a + b)]
#[provably::ensures(a + b < 2 * result + 2)]
pub fn midpoint(a: u8, b: u8) -> u8 {
    (a + b) / 2
}

#[provably::requires(size != 0)]
#[provably::ensures(result == items / size)]
pub fn full_batches(items: u8, size: u8) -> u8 {
    items / size
}

#[provably::ensures(result < 16)]
#[provably::ensures(result + 16 * (address / 16) == address)]
pub fn page_offset(address: u8) -> u8 {
    address % 16
}

#[provably::requires(bits <= 248)]
#[provably::ensures(bits <= result * 8 && result * 8 < bits + 8)]
pub fn packed_len(bits: u8) -> u8 {
    (bits + 7) / 8
}

// Subtraction in an all-unsigned specification truncates at zero.
#[provably::ensures(result == available - consumed)]
pub fn leftover(available: u8, consumed: u8) -> u8 {
    if available < consumed {
        0
    } else {
        available - consumed
    }
}
