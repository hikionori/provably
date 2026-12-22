use provably::prelude::*;

#[loop_invariant(iter.end == n)]
#[loop_invariant(total <= n + 1)]
#[loop_invariant(implies(!iter.exhausted, total == iter.start))]
#[loop_invariant(implies(iter.exhausted, total == n + 1))]
#[decreases(if iter.exhausted { 0 } else { iter.end + 1 - iter.start })]
#[ensures(result == n + 1)]
pub fn count_inclusive(n: u8) -> u16 {
    let mut total = 0;
    for _ in 0..=n {
        total += 1;
    }
    total
}

#[requires(lo <= hi)]
#[loop_invariant(iter.end == hi)]
#[loop_invariant(total <= hi - lo + 1)]
#[loop_invariant(implies(!iter.exhausted, total == iter.start - lo))]
#[loop_invariant(implies(iter.exhausted, total == hi - lo + 1))]
#[decreases(hi - lo + 1 - total)]
#[ensures(result == hi - lo + 1)]
pub fn count_signed(lo: i8, hi: i8) -> u16 {
    let mut total = 0;
    for _ in lo..=hi {
        total += 1;
    }
    total
}

#[ensures(result)]
pub fn last_is_yielded_once() -> bool {
    let mut range = u128::MAX..=u128::MAX;
    let first = range.next();
    let second = range.next();
    first.is_some() && second.is_none()
}
