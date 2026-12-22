use provably::prelude::*;

#[ensures(result.is_sorted())]
#[ensures(result.contains(x) && result.contains(y))]
#[ensures(result.sum() == x + y)]
pub fn ordered_pair(x: i8, y: i8) -> [i8; 2] {
    if x <= y { [x, y] } else { [y, x] }
}

#[ensures(result == readings.is_strictly_sorted())]
pub fn rising(readings: &[u16; 3]) -> bool {
    readings[0] < readings[1] && readings[1] < readings[2]
}

#[requires(samples.len() <= 2)]
#[ensures(result == samples.is_sorted())]
pub fn nondecreasing(samples: &[i16]) -> bool {
    samples.len() < 2 || samples[0] <= samples[1]
}

#[requires(flags.len() <= 2)]
#[ensures(result == flags.all_equal())]
pub fn unanimous(flags: &Vec<bool>) -> bool {
    flags.len() < 2 || flags[0] == flags[1]
}

// The header occupies entries 0..3. Only entries 1 and 2 hold bounds.
// Payloads after the header can have any length.
#[requires(packet.len() >= 3)]
#[ensures(result == packet.range_is_sorted(1, 3))]
pub fn valid_bounds(packet: &[i8]) -> bool {
    packet[1] <= packet[2]
}

#[requires(packet.len() >= 3)]
#[ensures(result == packet.range_contains(1, 3, x))]
pub fn touches_bound(packet: &[i8], x: i8) -> bool {
    x == packet[1] || x == packet[2]
}

#[requires(packet.len() >= 3)]
#[ensures(result == packet.range_all_equal(1, 3))]
pub fn single_point(packet: &Vec<i8>) -> bool {
    packet[1] == packet[2]
}

#[requires(packet.len() >= 3)]
#[ensures(result == packet.range_is_strictly_sorted(1, 3))]
pub fn increasing_bounds(packet: &[i8]) -> bool {
    packet[1] < packet[2]
}

#[requires(packet.len() >= 3)]
#[ensures(packet.range_is_sorted(1, 3))]
#[ensures(packet.range_contains(1, 3, old(packet[1])))]
#[ensures(packet.range_contains(1, 3, old(packet[2])))]
#[ensures(packet[1] + packet[2] == old(packet[1]) + old(packet[2]))]
#[ensures(packet.len() == old(packet.len()) && packet[0] == old(packet[0]))]
pub fn normalize_bounds(packet: &mut [i8]) {
    if packet[1] > packet[2] {
        let prior = packet[1];
        packet[1] = packet[2];
        packet[2] = prior;
    }
}

#[requires(i < 15 && i + 1 < packet.len())]
#[ensures(result == packet.range_is_sorted(i, i + 2))]
pub fn ordered_window(packet: &[i8], i: usize) -> bool {
    packet[i] <= packet[i + 1]
}
