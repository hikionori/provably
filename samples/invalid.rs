#[provably::ensures(result > n)]
pub fn overflow(n: u64) -> u64 { n + 1 }

#[provably::requires(amount <= balance)]
#[provably::ensures(result + amount == balance)]
pub fn wrong(balance: u8, amount: u8) -> u8 {
    if amount < balance { 0 } else { balance - amount }
}
