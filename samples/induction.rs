// The verifier proposes i <= n and a decreasing gap, then proves both.
#[provably::ensures(result == n)]
pub fn count(n: u8) -> u8 {
    let mut i = 0;
    while i < n {
        i += 1;
    }
    i
}

#[provably::loop_invariant(i<=n)]
#[provably::loop_invariant(total==i+i)]
#[provably::decreases(n-i)]
#[provably::ensures(result==n+n)]
pub fn twice(n: u8) -> u16 {
    let mut i = 0;
    let mut total = 0;
    loop {
        if i == n {
            break;
        }
        i += 1;
        total += 2;
        if i < n {
            continue;
        }
    }
    total
}

#[provably::decreases(n)]
#[provably::ensures(result==n)]
pub fn recursive(n: u8) -> u8 {
    if n == 0 { 0 } else { recursive(n - 1) + 1 }
}

#[provably::loop_invariant(iter.end==n)]
#[provably::loop_invariant(iter.start<=n)]
#[provably::loop_invariant(total==iter.start)]
#[provably::decreases(iter.end-iter.start)]
#[provably::ensures(result==n)]
pub fn count_range(n: u8) -> u8 {
    let mut total = 0;
    for _ in 0..n {
        total += 1;
    }
    total
}
