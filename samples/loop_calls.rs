use provably::prelude::*;

#[requires(*remaining > 0)]
#[ensures(*remaining + 1 == old(*remaining))]
pub fn consume(remaining: &mut u8) {
    *remaining -= 1;
}

#[ensures(result == buckets[0])]
pub fn front(buckets: &[u8; 2]) -> u8 {
    buckets[0]
}

#[loop_invariant(buckets[1] == old(buckets[1]))]
#[loop_invariant(steps + buckets[0] == old(buckets[0]))]
#[decreases(buckets[0])]
#[ensures(buckets[0] == 0)]
#[ensures(buckets[1] == old(buckets[1]))]
#[ensures(result == old(buckets[0]))]
pub fn empty_front(buckets: &mut [u8; 2]) -> u8 {
    let mut steps = 0;
    while front(buckets) > 0 {
        consume(&mut buckets[0]);
        steps += 1;
    }
    steps
}

#[ensures(result == bounds.1)]
pub fn limit(bounds: (u8, u8)) -> u8 {
    bounds.1
}

#[requires(bounds.0 <= bounds.1)]
#[loop_invariant(i <= bounds.1)]
#[decreases(bounds.1 - i)]
#[ensures(result == bounds.1)]
pub fn finish(bounds: (u8, u8)) -> u8 {
    let mut i = bounds.0;
    while i < limit(bounds) {
        i += 1;
    }
    i
}

#[ensures(log.is_empty())]
pub fn reset(log: &mut Vec<u8>) {
    log.clear();
}

#[decreases(log.len())]
#[ensures(log.is_empty())]
pub fn drain(log: &mut Vec<u8>) {
    while !log.is_empty() {
        reset(log);
    }
}
