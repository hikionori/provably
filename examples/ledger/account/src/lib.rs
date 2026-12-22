//! Reservations reduce available funds without changing the balance.
use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.reserved <= self.balance)]
pub struct Account {
    balance: u64,
    reserved: u64,
}

impl Account {
    #[ensures(result.balance == deposit)]
    #[ensures(result.reserved == 0)]
    pub fn open(deposit: u64) -> Self {
        Self {
            balance: deposit,
            reserved: 0,
        }
    }

    #[ensures(result + self.reserved == self.balance)]
    pub fn available(&self) -> u64 {
        self.balance - self.reserved
    }

    #[requires(amount <= self.balance - self.reserved)]
    #[frame(self.balance)]
    #[ensures(self.reserved == old(self.reserved) + amount)]
    pub fn reserve(&mut self, amount: u64) {
        self.reserved += amount;
    }

    #[requires(amount <= self.reserved)]
    #[ensures(self.balance + amount == old(self.balance))]
    #[ensures(self.reserved + amount == old(self.reserved))]
    pub fn settle(&mut self, amount: u64) {
        // The invariant can be open between these two assignments.
        self.balance = payments::withdraw(self.balance, amount);
        self.reserved -= amount;
    }

    #[ensures(result == (amount <= old(self.balance) - old(self.reserved)))]
    #[ensures(self.reserved == old(self.reserved) + if result { amount } else { 0 })]
    #[frame(self.balance)]
    pub fn try_reserve(&mut self, amount: u64) -> bool {
        if amount > self.available() {
            return false;
        }
        self.reserve(amount);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_preserves_the_available_balance() {
        let mut account = Account::open(900);
        assert!(account.try_reserve(750));
        assert!(!account.try_reserve(151));
        assert_eq!(account.available(), 150);
        account.settle(600);
        assert_eq!((account.balance, account.reserved), (300, 150));
        assert_eq!(account.available(), 150);
    }

    #[test]
    fn reserve_and_settle_the_full_domain_boundary() {
        let mut account = Account::open(u64::MAX);
        assert!(account.try_reserve(u64::MAX));
        assert!(!account.try_reserve(1));
        account.settle(u64::MAX);
        assert_eq!((account.balance, account.reserved), (0, 0));
    }
}
