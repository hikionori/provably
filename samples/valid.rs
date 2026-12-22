#[provably::requires(amount <= balance)]
#[provably::ensures(result + amount == balance)]
#[provably::ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}

#[provably::ensures(result == balance - amount)]
pub fn saturating(balance: u8, amount: u8) -> u8 {
    if amount <= balance {
        balance - amount
    } else {
        0
    }
}

#[provably::requires(x < 4294967295)]
#[provably::ensures(result > x)]
pub fn increment(x: u32) -> u32 {
    x + 1
}

#[provably::requires(x <= 100)]
#[provably::ensures(result <= 110)]
pub fn cap(x: u16, limit: u16) -> u16 {
    let total = x + 10;
    if total > limit { limit } else { total }
}
