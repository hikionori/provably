//! Contract markers for cargo-provably. The verifier reads the original source.
//! Compiling the annotated function alone performs no checks.
use proc_macro::TokenStream;

/// Assume a comparison over the unsigned input parameters during verification.
#[proc_macro_attribute]
pub fn requires(_: TokenStream, item: TokenStream) -> TokenStream {
    item
}

/// Prove a comparison over the inputs and `result` at each return.
#[proc_macro_attribute]
pub fn ensures(_: TokenStream, item: TokenStream) -> TokenStream {
    item
}
