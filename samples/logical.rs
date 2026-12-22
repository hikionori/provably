use provably::prelude::*;

#[ensures(result == a.sum())]
pub fn sum_triplet(a: [i8; 3]) -> i16 {
    a[0] as i16 + a[1] as i16 + a[2] as i16
}

#[ensures(result == a.contains(x))]
pub fn either(a: &[u8; 2], x: u8) -> bool {
    a[0] == x || a[1] == x
}

#[ensures(result == a.ext_eq(b))]
pub fn same_pair(a: &[bool; 2], b: &[bool; 2]) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

#[requires(i < 4)]
#[ensures(result == old(a[i]))]
#[ensures(a[i] == value)]
#[ensures(a.sum() + result == old(a.sum()) + value)]
pub fn replace_byte(a: &mut [u8; 4], i: usize, value: u8) -> u8 {
    let previous = a[i];
    a[i] = value;
    previous
}

#[requires(data.len() <= 2)]
#[ensures(result == data.sum())]
pub fn short_sum(data: &[u8]) -> u16 {
    if data.is_empty() {
        0
    } else if data.len() == 1 {
        data[0] as u16
    } else {
        data[0] as u16 + data[1] as u16
    }
}

#[requires(i >= data.len() || i < 16)]
#[ensures(result == data.get(i).unwrap_or(default))]
pub fn at_or(data: &[u8], i: usize, default: u8) -> u8 {
    if i < data.len() { data[i] } else { default }
}

#[requires(i < data.len() && i < 16)]
#[ensures(data[i] == value)]
#[ensures(data.prefix_eq(old(data), i))]
pub fn write_after_prefix(data: &mut [u8], i: usize, value: u8) {
    data[i] = value;
}

#[requires(small.is_subset(large))]
#[ensures(result && large.is_superset(small))]
pub fn ordered(
    small: &std::collections::HashSet<bool>,
    large: &std::collections::HashSet<bool>,
) -> bool {
    small.len() <= large.len()
}

#[requires(left.is_disjoint(right))]
#[ensures(!result)]
pub fn both(
    left: &std::collections::HashSet<bool>,
    right: &std::collections::HashSet<bool>,
    key: bool,
) -> bool {
    left.contains(&key) && right.contains(&key)
}

#[requires(prices.contains_key(key))]
#[ensures(result == prices[key] && prices.contains_value(result))]
pub fn quote(prices: &std::collections::HashMap<bool, u16>, key: bool) -> u16 {
    prices[&key]
}

#[requires(prices.len() == 2)]
#[ensures(result == prices.sum_values())]
pub fn bundle(prices: &std::collections::HashMap<bool, u16>) -> u32 {
    let standard = false;
    let premium = true;
    prices[&standard] as u32 + prices[&premium] as u32
}
