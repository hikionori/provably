use provably::prelude::*;

// The loop mutates through a temporary receiver. Forgetting that effect
// would make the nonempty entry assumption prove a false postcondition.
#[requires(!flags.is_empty())]
#[loop_invariant(i <= 1)]
#[decreases(1 - i)]
#[ensures(!flags.is_empty())]
pub fn direct(flags: &mut std::collections::HashSet<bool>) {
    let mut i = 0u8;
    while i < 1 {
        flags.clear();
        i += 1;
    }
}
