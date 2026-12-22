#[requires(n <= 6 && k <= 6)]
#[ensures(result == n * k)]
#[loop_invariant(at_loop(0, i <= n))]
#[loop_invariant(at_loop(0, total == i * k))]
#[loop_invariant(at_loop(1, j <= k))]
#[loop_invariant(at_loop(1, total == i * k + j))]
#[decreases(at_loop(0, n - i))]
#[decreases(at_loop(1, k - j))]
pub fn area_nested(n: u8, k: u8) -> u8 {
    let mut i = 0;
    let mut total = 0;
    while i < n {
        let mut j = 0;
        while j < k {
            total += 1;
            j += 1;
        }
        i += 1;
    }
    total
}
