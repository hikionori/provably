use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.used <= self.capacity)]
struct Storage {
    used: u64,
    capacity: u64,
}

#[requires(x==0)]
#[ensures(result==1)]
fn marker_only(x: u8) -> u8 {
    x
}

#[runtime_contracts]
#[requires(x<255)]
#[ensures(result>x)]
fn runtime(x: u8) -> u8 {
    if x == 1 {
        return x;
    }
    x + 1
}

#[test]
fn markers_are_erased_at_runtime() {
    let s = Storage {
        used: 2,
        capacity: 1,
    };
    assert!(s.used > s.capacity);
    assert_eq!(marker_only(42), 42);
}

#[test]
fn executable_checks_cover_early_returns_and_entry() {
    assert_eq!(runtime(254), 255);
    assert!(std::panic::catch_unwind(|| runtime(1)).is_err());
    assert!(std::panic::catch_unwind(|| runtime(255)).is_err());
}

#[runtime_contracts]
#[provably::requires(n < i16::MAX)]
#[ensures(result == n + 1)]
#[ensures(result > n)]
fn successor(n: i16) -> i16 {
    n + 1
}

#[runtime_contracts]
#[ensures(result == !x)]
fn invert(x: bool) -> bool {
    !x
}

#[test]
fn checked_runtime_scalar_boundaries() {
    assert_eq!(successor(i16::MIN), i16::MIN + 1);
    assert_eq!(successor(i16::MAX - 1), i16::MAX);
    assert!(std::panic::catch_unwind(|| successor(i16::MAX)).is_err());
    assert!(invert(false));
    assert!(!invert(true));
}
