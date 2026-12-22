//! Contract markers persist through macro expansion and conditional compilation.
mod runtime;
use proc_macro::{Delimiter, Group, TokenStream, TokenTree};
use quote::quote;
use syn::{Expr, ItemFn, parse_macro_input};

// macro_rules! inserts invisible groups around expression fragments. The
// default token printer drops these, changing e.g. 2 * ($x + 1) into 2 * $x + 1.
// Render groups explicitly before encoding the contract for the compiler adapter.
fn explicit_groups(stream: TokenStream) -> TokenStream {
    stream
        .into_iter()
        .map(|t| match t {
            TokenTree::Group(g) => {
                let delimiter = match g.delimiter() {
                    Delimiter::None => Delimiter::Parenthesis,
                    d => d,
                };
                let mut group = Group::new(delimiter, explicit_groups(g.stream()));
                group.set_span(g.span());
                TokenTree::Group(group)
            }
            token => token,
        })
        .collect()
}

fn marker(name: &str, attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr = explicit_groups(attr);
    let text = format!("provably:{name}({attr})");
    let _: Expr = parse_macro_input!(attr as Expr);
    let mut output: TokenStream = quote!(#[doc = #text]).into();
    output.extend(item);
    output
}

macro_rules! attribute {
    ($name:ident) => {
        #[proc_macro_attribute]
        pub fn $name(attr: TokenStream, item: TokenStream) -> TokenStream {
            marker(stringify!($name), attr, item)
        }
    };
}

attribute!(requires);
attribute!(ensures);
attribute!(assumes);
attribute!(decreases);
attribute!(loop_invariant);
attribute!(hint);
attribute!(frame);
attribute!(ghost);

macro_rules! flag {
    ($name:ident) => {
        #[proc_macro_attribute]
        pub fn $name(attr:TokenStream,item:TokenStream)->TokenStream{
            if !attr.is_empty(){
                return "compile_error!(\"expected a bare marker\");".parse().unwrap();
            }
            let text=concat!("provably:",stringify!($name),"()");
            let mut output:TokenStream=quote!(#[doc = #text]).into();
            output.extend(item);
            output
        }
    }
}
flag!(verify);
flag!(pure);
flag!(lemma);

/// Register an invariant for the verification driver. No runtime code is emitted.
#[proc_macro_derive(Verify, attributes(invariant))]
pub fn derive_verify(_: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Opt in to executable checks using ordinary Rust expressions and machine arithmetic.
/// Place this attribute before all requires/ensures attributes. This mode is for
/// synchronous functions with immutable scalar inputs and a scalar result.
#[proc_macro_attribute]
pub fn runtime_contracts(attr: TokenStream, item: TokenStream) -> TokenStream {
    let f = parse_macro_input!(item as ItemFn);
    if !attr.is_empty() {
        return syn::Error::new_spanned(&f.sig, "expected bare runtime_contracts")
            .to_compile_error()
            .into();
    }
    match runtime::expand(f) {
        Ok(f) => quote!(#f).into(),
        Err(e) => e.to_compile_error().into(),
    }
}
