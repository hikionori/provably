use provably::prelude::*;

#[ensures(xs.is_empty())]
pub fn reset(xs: &mut Vec<u8>) {
    xs.clear();
}

#[ensures(xs.len() <= old(xs.len()) && xs.len() <= n)]
#[ensures(xs.len() == n || xs.len() == old(xs.len()))]
#[ensures(implies(xs.len() <= 16, xs.prefix_eq(old(xs), xs.len())))]
pub fn shorten(xs: &mut Vec<i16>, n: usize) {
    xs.truncate(n);
}

#[requires(xs.len() <= 16)]
#[ensures(result.is_none() == old(xs.is_empty()))]
#[ensures(xs.len() == nat_sub(old(xs.len()), 1))]
#[ensures(xs.prefix_eq(old(xs), xs.len()))]
#[ensures(implies(result.is_some(), result.unwrap() == old(xs[xs.len() - 1])))]
pub fn take_last(xs: &mut Vec<u8>) -> Option<u8> {
    xs.pop()
}

#[ensures(text.is_empty())]
pub fn erase(text: &mut String) {
    text.clear();
}

#[ensures(!prices.contains_key(key))]
#[ensures(result.is_some() == old(prices.contains_key(key)))]
#[ensures(implies(result.is_some(), result.unwrap() == old(prices[key])))]
#[ensures(prices.contains_key(!key) == old(prices.contains_key(!key)))]
#[ensures(prices.get(!key).unwrap_or(0) == old(prices.get(!key).unwrap_or(0)))]
pub fn remove_price(prices: &mut std::collections::HashMap<bool, u8>, key: bool) -> Option<u8> {
    prices.remove(&key)
}

#[ensures(result == old(flags.contains(key)))]
#[ensures(!flags.contains(key) && flags.contains(!key) == old(flags.contains(!key)))]
pub fn remove_flag(flags: &mut std::collections::HashSet<bool>, key: bool) -> bool {
    flags.remove(&key)
}

#[ensures(prices.len() == 0 && prices.sum_values() == 0)]
pub fn clear_prices(prices: &mut std::collections::HashMap<bool, i16>) {
    prices.clear();
}

#[ensures(flags.is_empty())]
pub fn clear_flags(flags: &mut std::collections::HashSet<bool>) {
    flags.clear();
}
