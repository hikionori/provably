//! Calls inside contracts are references to checked definitions. An explicit
//! crate path names a local declaration, independently of source imports.
//! The dependency graph uses exactly the resolver used during substitution.
use super::{Specification, marker, parse};
use crate::mir_data::{Body, Crate, Ty};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use serde::Serialize;
use std::collections::BTreeSet;
use syn::{Expr, ExprCall, ext::IdentExt, visit::Visit};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Definition {
    // The reviewed record includes the target signature and every contract.
    // MIR instruction changes are covered by dependency proofs and binding.
    pub spec: Specification,
    pub expression: String,
    #[serde(skip)]
    pub signature: Body,
}

pub(super) fn resolve(call: &ExprCall) -> Option<String> {
    let Expr::Path(p) = &*call.func else {
        return None;
    };
    if p.qself.is_some()
        || p.path.leading_colon.is_some()
        || p.path.segments.len() < 2
        || p.path.segments[0].ident != "crate"
        || p.path.segments.iter().any(|s| !s.arguments.is_none())
    {
        return None;
    }
    Some(
        p.path
            .segments
            .iter()
            .skip(1)
            .map(|s| s.ident.unraw().to_string())
            .collect::<Vec<_>>()
            .join("::"),
    )
}

#[derive(Default)]
struct Calls(BTreeSet<String>);

impl<'ast> Visit<'ast> for Calls {
    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Some(name) = resolve(call) {
            self.0.insert(name);
        }
        syn::visit::visit_expr_call(self, call);
    }
}

/// Invalid clauses still fail mandatory extraction. They cannot create a
/// usable definition when the call graph is constructed.
pub(crate) fn dependencies(body: &Body) -> BTreeSet<String> {
    let mut calls = Calls::default();
    for doc in &body.docs {
        if let Ok((_, expr)) = marker(doc)
            && !expr.is_empty()
            && let Ok(e) = parse(expr)
        {
            calls.visit_expr(&e);
        }
    }
    calls.0
}

fn ungroup(e: &Expr) -> &Expr {
    match e {
        Expr::Group(g) => ungroup(&g.expr),
        Expr::Paren(p) => ungroup(&p.expr),
        e => e,
    }
}

fn is_result(e: &Expr) -> bool {
    matches!(ungroup(e), Expr::Path(p) if p.qself.is_none() && p.path.is_ident("result"))
}

impl Definition {
    fn extract(c: &Crate, body: &Body) -> Result<Self> {
        let spec = Specification::base(c, body)?;
        ensure!(spec.pure && !spec.lemma, "logical calls require #[pure]");
        ensure!(
            body.locals[..=body.args]
                .iter()
                .all(|t| matches!(t, Ty::Int(_) | Ty::Bool)),
            "logical calls currently require scalar parameters and return"
        );
        ensure!(
            dependencies(body).is_empty(),
            "nested or cyclic logical definitions are unsupported"
        );
        let mut definition = None;
        for text in &spec.ensures {
            let e = parse(text)?;
            if let Expr::Binary(eq) = ungroup(&e)
                && matches!(eq.op, syn::BinOp::Eq(_))
            {
                let rhs = if is_result(&eq.left) {
                    &eq.right
                } else if is_result(&eq.right) {
                    &eq.left
                } else {
                    continue;
                };
                if is_result(rhs) {
                    bail!("a self-equality cannot define a result");
                }
                definition = Some(rhs.to_token_stream().to_string());
                break;
            }
        }
        let expression = definition
            .context("expected a defining #[ensures(result == expression)] on the pure function")?;
        let signature = Body {
            name: body.name.clone(),
            docs: vec![],
            arg_names: body.arg_names.clone(),
            span: body.span.clone(),
            args: body.args,
            locals: body.locals[..=body.args].to_vec(),
            local_names: vec![],
            blocks: vec![],
            error: None,
        };
        Ok(Self {
            spec,
            expression,
            signature,
        })
    }
}

impl Specification {
    pub(super) fn bind_logical(&mut self, c: &Crate, b: &Body) -> Result<()> {
        for name in dependencies(b) {
            ensure!(name != b.name, "self-reference in a logical contract");
            let mut matches = c.bodies.iter().filter(|body| body.name == name);
            let callee = matches
                .next()
                .with_context(|| format!("unresolved logical function crate::{name}"))?;
            ensure!(
                matches.next().is_none(),
                "ambiguous logical function crate::{name}"
            );
            let def = Definition::extract(c, callee)
                .with_context(|| format!("invalid logical function crate::{name}"))?;
            self.definitions.insert(name, def);
        }
        Ok(())
    }
}
