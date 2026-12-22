//! L1 is an opt-in Rust assertion wrapper. Check the syntax independently of
//! static verification. An early return in a predicate must never bypass it.
use quote::quote;
use std::collections::BTreeSet;
use syn::{BinOp, Error, Expr, Ident, ItemFn, Result, Type, ext::IdentExt};

fn scalar(ty: &Type) -> Result<&Ident> {
    if let Type::Path(p) = ty
        && p.qself.is_none()
        && let Some(t) = p.path.get_ident()
        && matches!(
            t.to_string().as_str(),
            "bool"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
        )
    {
        return Ok(t);
    }
    Err(Error::new_spanned(
        ty,
        "expected a primitive integer or boolean for a runtime contract",
    ))
}

fn validate(e: &Expr, inputs: &BTreeSet<String>, post: bool) -> Result<()> {
    let check = |x: &Expr| validate(x, inputs, post);
    match e {
        Expr::Group(g) if g.attrs.is_empty() => check(&g.expr),
        Expr::Paren(p) if p.attrs.is_empty() => check(&p.expr),
        Expr::Binary(b)
            if b.attrs.is_empty()
                && matches!(
                    b.op,
                    BinOp::Add(_)
                        | BinOp::Sub(_)
                        | BinOp::Mul(_)
                        | BinOp::Div(_)
                        | BinOp::Rem(_)
                        | BinOp::And(_)
                        | BinOp::Or(_)
                        | BinOp::Eq(_)
                        | BinOp::Ne(_)
                        | BinOp::Lt(_)
                        | BinOp::Le(_)
                        | BinOp::Gt(_)
                        | BinOp::Ge(_)
                ) =>
        {
            check(&b.left)?;
            check(&b.right)
        }
        Expr::Unary(u)
            if u.attrs.is_empty() && matches!(u.op, syn::UnOp::Neg(_) | syn::UnOp::Not(_)) =>
        {
            check(&u.expr)
        }
        Expr::Lit(l)
            if l.attrs.is_empty() && matches!(l.lit, syn::Lit::Int(_) | syn::Lit::Bool(_)) =>
        {
            Ok(())
        }
        Expr::Path(p)
            if p.attrs.is_empty() && p.qself.is_none() && p.path.leading_colon.is_none() =>
        {
            if let Some(id) = p.path.get_ident() {
                let name = id.unraw().to_string();
                if inputs.contains(&name) || (post && name == "result") {
                    return Ok(());
                }
            } else if p.path.segments.len() == 2
                && p.path.segments.iter().all(|s| s.arguments.is_none())
                && matches!(p.path.segments[1].ident.to_string().as_str(), "MIN" | "MAX")
            {
                let ty = &p.path.segments[0].ident;
                scalar(&syn::parse_quote!(#ty))?;
                return Ok(());
            }
            Err(Error::new_spanned(e, "unknown name in executable contract"))
        }
        _ => Err(Error::new_spanned(
            e,
            "runtime predicates support scalar expressions only",
        )),
    }
}

pub(super) fn expand(mut f: ItemFn) -> Result<ItemFn> {
    let sig = &f.sig;
    if sig.asyncness.is_some()
        || sig.constness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || sig.variadic.is_some()
        || !sig.generics.params.is_empty()
    {
        return Err(Error::new_spanned(
            sig,
            "runtime checks require a safe synchronous Rust function with concrete types",
        ));
    }
    let mut names = BTreeSet::new();
    let mut types = Vec::new();
    for a in &sig.inputs {
        let syn::FnArg::Typed(a) = a else {
            return Err(Error::new_spanned(
                a,
                "runtime checks require free functions",
            ));
        };
        let syn::Pat::Ident(p) = &*a.pat else {
            return Err(Error::new_spanned(&a.pat, "expected a named input"));
        };
        let id = &p.ident;
        let name = id.unraw().to_string();
        if p.by_ref.is_some()
            || p.subpat.is_some()
            || p.mutability.is_some()
            || name == "result"
            || !names.insert(name)
            || !a.attrs.is_empty()
        {
            return Err(Error::new_spanned(
                a,
                "expected an immutable input with an unambiguous name other than result",
            ));
        }
        let ty = scalar(&a.ty)?;
        // Resolve the actual primitive type even when the source shadows u8, etc.
        types.push(quote!(let _: ::core::primitive::#ty = #id;));
    }
    let syn::ReturnType::Type(_, ret) = &sig.output else {
        return Err(Error::new_spanned(
            sig,
            "runtime checks require a scalar result",
        ));
    };
    let out = scalar(ret)?;
    let mut before = Vec::new();
    let mut after = Vec::new();
    for a in &f.attrs {
        let path = a.path();
        if path.is_ident("doc")
            && let syn::Meta::NameValue(doc) = &a.meta
            && let Expr::Lit(v) = &doc.value
            && let syn::Lit::Str(s) = &v.lit
            && !s.value().starts_with("provably:")
        {
            continue;
        }
        if [
            "allow", "deny", "warn", "forbid", "inline", "must_use", "cold",
        ]
        .iter()
        .any(|s| path.is_ident(s))
        {
            continue;
        }
        let segment = &path.segments.last().unwrap().ident;
        let post = segment == "ensures";
        if (!post && segment != "requires")
            || !(path.segments.len() == 1
                || (path.segments.len() == 2 && path.segments[0].ident == "provably"))
        {
            return Err(Error::new_spanned(
                a,
                "place runtime_contracts before all contracts and use only requires and ensures",
            ));
        }
        let expr: Expr = a.parse_args()?;
        validate(&expr, &names, post)?;
        let message = format!("Provably runtime {segment} failed: {}", quote!(#expr));
        let checks = if post { &mut after } else { &mut before };
        checks.push(quote!(::core::assert!(#expr, "{}", #message);));
    }
    if after.is_empty() {
        return Err(Error::new_spanned(
            sig,
            "place runtime_contracts above an ensures attribute",
        ));
    }
    let body = &f.block;
    f.block = syn::parse_quote!({
        #(#types)*
        #(#before)*
        let result: ::core::primitive::#out = (|| -> #ret #body)();
        #(#after)*
        result
    });
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_guards_that_can_skip_execution_or_change_inputs() {
        for s in [
            "#[requires(return 0)] #[ensures(true)] fn f(x:u8)->u8{x}",
            "#[ensures({return 0; true})] fn f(x:u8)->u8{x}",
            "#[ensures(assert!(false))] fn f(x:u8)->u8{x}",
            "#[ensures(false)] fn f(x:&mut u8)->u8{*x}",
            "#[ensures(true)] fn f(mut x:u8)->u8{x}",
            "#[ensures(result==1)] fn f(r#result:u8)->u8{1}",
            "#[requires(result>0)] #[ensures(true)] fn f(x:u8)->u8{x}",
            "#[ensures(true)] fn f(x:String)->u8{0}",
            "#[doc=\"provably:requires(false)\"] #[ensures(true)] fn f()->u8{0}",
            "#[assumes(false)] #[ensures(true)] fn f()->u8{0}",
            "#[ensures(true)] async fn f()->u8{0}",
        ] {
            assert!(expand(syn::parse_str(s).unwrap()).is_err(), "{s}");
        }
    }
}
