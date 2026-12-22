use provably::prelude::*;

#[pure]
#[requires(amount <= balance)]
#[ensures(result == balance - amount)]
pub fn debit(balance: u8, amount: u8) -> u8 {
    balance - amount
}

#[pure]
#[requires(amount < balance)]
#[ensures(result == crate::debit(crate::debit(balance, amount), 1))]
pub fn after_fee(balance: u8, amount: u8) -> u8 {
    balance - (amount + 1)
}

#[pure]
#[requires(amount < balance)]
#[ensures(result == (crate::after_fee(balance, amount) >= 10))]
pub fn keeps_reserve(balance: u8, amount: u8) -> bool {
    balance - 1 - amount >= 10
}

#[requires(amount < balance)]
#[requires(crate::keeps_reserve(balance, amount))]
#[ensures(result == crate::after_fee(balance, amount))]
#[ensures(result >= 10)]
pub fn settle(balance: u8, amount: u8) -> u8 {
    balance - amount - 1
}
