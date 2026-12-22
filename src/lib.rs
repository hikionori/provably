//! Rust-native specifications for cargo-provably.
//! Verification is an explicit build step. Static markers have no runtime checks.
pub use provably_macros::*;

pub mod prelude {
    pub use provably_macros::*;
}

/// Run Rust assertions at entry and at every normal return.
///
/// Put `#[runtime_contracts]` above all `requires` and `ensures` attributes.
/// Use immutable primitive integer or boolean arguments and a scalar return.
/// Only executed calls are checked. The predicates use the build's Rust
/// arithmetic and overflow profile. Use a separate build configuration for
/// static verification so that the compiler sees the original function body.
///
/// ```
/// use provably::prelude::*;
///
/// #[runtime_contracts]
/// #[requires(amount <= balance)]
/// #[ensures(result + amount == balance)]
/// fn withdraw(balance: u64, amount: u64) -> u64 {
///     balance - amount
/// }
///
/// assert_eq!(withdraw(10, 7), 3);
/// assert!(std::panic::catch_unwind(|| withdraw(0, 1)).is_err());
/// ```
///
/// A requirement above the runtime marker would escape the executable checks.
///
/// ```compile_fail
/// use provably::prelude::*;
/// #[requires(x > 0)]
/// #[runtime_contracts]
/// #[ensures(result == x)]
/// fn misplaced(x: u8) -> u8 { x }
/// ```
///
/// A predicate cannot exit the enclosing function.
///
/// ```compile_fail
/// use provably::prelude::*;
/// #[runtime_contracts]
/// #[ensures({ return 0; true })]
/// fn escape(x: u8) -> u8 { x }
/// ```
pub use provably_macros::runtime_contracts;
