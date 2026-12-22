//! Rust-native specifications for cargo-provably.
//! Verification is an explicit build step. Static markers have no runtime checks.
pub use provably_macros::*;

pub mod prelude {
    pub use provably_macros::*;
}
