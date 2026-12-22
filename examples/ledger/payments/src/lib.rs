//! Amounts are expressed in cents. Callers enforce the available balance.
use provably::prelude::*;

#[cfg_attr(feature = "runtime-checks", runtime_contracts)]
#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
#[ensures(result <= balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 {
    balance - amount
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn withdraw_at_the_limits() {
        assert_eq!(withdraw(0, 0), 0);
        assert_eq!(withdraw(u64::MAX, 0), u64::MAX);
        assert_eq!(withdraw(u64::MAX, u64::MAX), 0);
    }

    #[cfg(feature = "runtime-checks")]
    #[test]
    #[should_panic(expected = "Provably runtime requires failed")]
    fn reject_overdraft_before_subtraction() {
        withdraw(3, 4);
    }
}
