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
