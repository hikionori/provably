use provably::prelude::*;

// Two calls to the same relation, feeding the first answer into both
// arguments of the second call. The executable check makes a missed
// precondition observable as a panic.
#[requires(enabled || !locked)]
#[ensures(result == (enabled && !locked))]
pub fn permit(enabled: bool, locked: bool) -> bool {
    if locked {
        assert!(enabled);
        false
    } else {
        enabled
    }
}

#[requires(!b || a)]
#[ensures(result == (a && !b && !c))]
pub fn chain(a: bool, b: bool, c: bool) -> bool {
    let first = permit(a, b);
    permit(first, first & c)
}

#[requires(!b || a)]
#[ensures(result == (a && !b && !c))]
pub fn bad_call(a: bool, b: bool, c: bool) -> bool {
    let first = permit(a, b);
    permit(first, c)
}

#[requires(!b || a)]
#[ensures(result == (a && !b && !c))]
pub fn bad_result(a: bool, b: bool, c: bool) -> bool {
    let first = permit(a, b);
    permit(first, first & !c)
}

// The returned snapshot, new value and identity of the lender are separate.
#[ensures(result == old(*slot))]
#[ensures(*slot == value)]
pub fn replace(slot: &mut bool, value: bool) -> bool {
    let old_value = *slot;
    *slot = value;
    old_value
}

#[ensures(*a == ((first && !value) || (!first && old(*a))))]
#[ensures(*b == ((!first && !value) || (first && old(*b))))]
#[ensures(result == ((first && old(*a)) || (!first && old(*b))))]
pub fn route(a: &mut bool, b: &mut bool, first: bool, value: bool) -> bool {
    let target = if first { &mut *a } else { &mut *b };
    let loan = &mut *target;
    let snapshot = replace(&mut *loan, value);
    *loan = !*loan;
    snapshot
}

#[ensures(*a == ((first && !value) || (!first && old(*a))))]
#[ensures(*b == ((!first && !value) || (first && old(*b))))]
#[ensures(result == ((first && old(*a)) || (!first && old(*b))))]
pub fn misroute(a: &mut bool, b: &mut bool, first: bool, value: bool) -> bool {
    let target = if first { &mut *b } else { &mut *a };
    let loan = &mut *target;
    let snapshot = replace(&mut *loan, value);
    *loan = !*loan;
    snapshot
}

// Borrow an element, change the index, then write through the captured loan.
#[ensures(pair[0] == ((!right && value) || (right && old(pair[0]))))]
#[ensures(pair[1] == ((right && value) || (!right && old(pair[1]))))]
#[ensures(result == ((right && old(pair[0])) || (!right && old(pair[1]))))]
pub fn captured(pair: &mut [bool; 2], right: bool, value: bool) -> bool {
    let mut index = right as usize;
    let slot = &mut pair[index];
    index = (!right) as usize;
    *slot = value;
    pair[index]
}

// Distinguish the two back edges and the zero-iteration return.
#[loop_invariant(i <= n)]
#[loop_invariant(*flag == (old(*flag) || i > 0))]
#[decreases(n - i)]
#[ensures(*flag == (old(*flag) || n > 0))]
#[ensures(result == n)]
pub fn mark(flag: &mut bool, n: u8) -> u8 {
    let mut i = 0u8;
    while i < n {
        i += 1;
        if i == 1 {
            *flag = true;
            continue;
        }
        *flag = i > 1;
    }
    i
}

#[loop_invariant(i <= n)]
#[loop_invariant(*flag == (old(*flag) || i > 0))]
#[decreases(n - i)]
#[ensures(*flag == (old(*flag) || n > 0))]
#[ensures(result == n)]
pub fn bad_start(flag: &mut bool, n: u8) -> u8 {
    let mut i = 0u8;
    *flag = false;
    while i < n {
        i += 1;
        if i == 1 {
            *flag = true;
            continue;
        }
        *flag = i > 1;
    }
    i
}

#[loop_invariant(i <= n)]
#[loop_invariant(*flag == (old(*flag) || i > 0))]
#[decreases(n - i)]
#[ensures(*flag == (old(*flag) || n > 0))]
#[ensures(result == n)]
pub fn bad_step(flag: &mut bool, n: u8) -> u8 {
    let mut i = 0u8;
    while i < n {
        i += 1;
        if i == 1 {
            *flag = true;
            continue;
        }
        *flag = i > 2;
    }
    i
}

// The clear is a library operation. The loop cut must forget the membership
// of both keys before it uses the helper's checked postcondition.
#[ensures(flags.is_empty())]
pub fn clear(flags: &mut std::collections::HashSet<bool>) {
    flags.clear();
}

#[loop_invariant(i == 0 || flags.is_empty())]
#[decreases(1 - i)]
#[ensures(flags.is_empty())]
pub fn flush(flags: &mut std::collections::HashSet<bool>) {
    let mut i = 0u8;
    while i < 1 {
        clear(flags);
        i += 1;
    }
}

#[loop_invariant(i == 0 || flags.is_empty())]
#[decreases(1 - i)]
#[ensures(flags.is_empty())]
pub fn skip(flags: &mut std::collections::HashSet<bool>, skip: bool) {
    let mut i = 0u8;
    while i < 1 {
        if !skip {
            clear(flags);
        }
        i += 1;
    }
}

// One definition with two machine domains. The callers fix a different
// argument at each site, including a negative signed constant.
#[ensures(result <= a && result <= b)]
#[ensures(result == a || result == b)]
pub fn lesser<T: Ord + Copy>(a: T, b: T) -> T {
    if a <= b { a } else { b }
}

#[ensures(result <= x && result <= 250)]
#[ensures(result == x || result == 250)]
pub fn byte(x: u8) -> u8 {
    lesser(x, 250)
}

#[ensures(result <= x && result <= -5)]
#[ensures(result == x || result == -5)]
pub fn signed(x: i8) -> i8 {
    lesser(-5, x)
}

// The same error is benign at N = 1 and observable at N = 2.
#[requires(N > 0)]
#[ensures(result == bits[0])]
pub fn end<const N: usize>(bits: [bool; N]) -> bool {
    bits[N - 1]
}

#[ensures(result == bit)]
pub fn one(bit: bool) -> bool {
    end([bit])
}

#[ensures(result == left)]
pub fn two(left: bool, right: bool) -> bool {
    end([left, right])
}

// This contract deliberately leaves the new value unconstrained. Two
// concrete flips restore the input. The summary alone cannot establish it.
#[ensures(result == old(*x))]
pub fn flip(x: &mut bool) -> bool {
    let snapshot = *x;
    *x = !snapshot;
    snapshot
}

#[ensures(result)]
#[ensures(*x == old(*x))]
pub fn twice(x: &mut bool) -> bool {
    let first = flip(x);
    let second = flip(x);
    first != second
}
