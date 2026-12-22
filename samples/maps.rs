use provably::prelude::*;

#[ensures(result == prices.get(premium).unwrap_or(default))]
pub fn lookup(prices: &std::collections::HashMap<bool, u16>, premium: bool, default: u16) -> u16 {
    if prices.contains_key(&premium) {
        prices[&premium]
    } else {
        default
    }
}

#[requires(enabled.contains_key(key))]
#[ensures(result == enabled.get(key).unwrap_or(false))]
pub fn require_flag(enabled: &std::collections::HashMap<bool, bool>, key: bool) -> bool {
    enabled[&key]
}

#[ensures(result <= 2)]
#[ensures((result == 2) == (flags.contains(false) && flags.contains(true)))]
#[ensures((result == 0) == flags.is_empty())]
pub fn count(flags: &std::collections::HashSet<bool>) -> usize {
    flags.len()
}

#[ensures(result == flags.contains(!key))]
pub fn other(flags: &std::collections::HashSet<bool>, key: bool) -> bool {
    flags.contains(&!key)
}
