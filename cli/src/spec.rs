//! Decode expanded annotations, validate the specification language and
//! substitute values from the entry, exit or induction point of a function.
mod eval;
mod invariants;

use crate::{
    ir::Expr,
    memory::{Memory, Value},
    mir_data::{Adt, Body, Crate, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use syn::{Expr as E, visit::Visit};

/// These fields feed the reviewed specification lock. Include the complete
/// layout of each reachable type, even a nested type with no invariant.
#[derive(Clone, Default, Debug, Serialize)]
pub struct Specification {
    pub signature: String,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub assumes: Vec<String>,
    pub invariants: Vec<String>,
    pub signed: bool,
    pub decreases: Vec<String>,
    pub loop_invariants: Vec<String>,
    types: BTreeMap<String, TypeSpec>,
}

#[derive(Clone, Debug, Serialize)]
struct TypeSpec {
    layout: Adt,
    signed: bool,
    invariants: Vec<String>,
}

#[derive(Default)]
struct Syntax {
    unsupported: bool,
    depth: usize,
    nodes: usize,
}

impl<'ast> Visit<'ast> for Syntax {
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {
        self.unsupported = true;
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.unsupported |=
            path.leading_colon.is_some() || path.segments.iter().any(|s| !s.arguments.is_none());
    }

    fn visit_expr(&mut self, e: &'ast E) {
        self.nodes += 1;
        if self.depth >= 64 || self.nodes > 1024 {
            self.unsupported = true;
            return;
        }
        self.depth += 1;
        syn::visit::visit_expr(self, e);
        self.depth -= 1;
    }
}

fn parse(s: &str) -> Result<E> {
    let e = syn::parse_str::<E>(s).context("invalid specification")?;
    let mut check = Syntax::default();
    check.visit_expr(&e);
    ensure!(
        !check.unsupported,
        "unsupported or oversized contract syntax"
    );
    Ok(e)
}

fn marker(s: &str) -> Result<(&str, &str)> {
    let (kind, expr) = s
        .strip_prefix("provably:")
        .and_then(|s| s.split_once('('))
        .context("invalid Provably marker")?;
    let expr = expr
        .strip_suffix(')')
        .context("unterminated Provably marker")?;
    parse(expr)?;
    Ok((kind, expr))
}

impl Specification {
    pub fn extract(c: &Crate, b: &Body) -> Result<Self> {
        if let Some(error) = &b.error {
            bail!("unsupported {}: {error}", b.name)
        }
        ensure!(
            b.args == b.arg_names.len() && b.locals.len() > b.args,
            "malformed function signature"
        );
        ensure!(
            !b.arg_names.iter().any(|x| x == "result" || x.is_empty()),
            "result is reserved and all inputs must be named"
        );
        ensure!(
            b.arg_names.iter().collect::<BTreeSet<_>>().len() == b.args,
            "ambiguous argument names"
        );
        let mut s = Self::default();
        let mut args = vec![];
        for (i, ty) in b.locals[..=b.args].iter().enumerate() {
            s.signed |= s.collect(c, ty, 0)?;
            if i > 0 {
                args.push(format!("{}: {ty:?}", b.arg_names[i - 1]));
            }
        }
        s.signature = format!(
            "fn {}({}) -> {:?} [pointer width {}]",
            b.name,
            args.join(", "),
            b.locals[0],
            c.pointer_width,
        );
        for doc in b.docs.iter().filter(|s| s.starts_with("provably:")) {
            let (kind, expr) = marker(doc)?;
            match kind {
                "requires" => &mut s.requires,
                "ensures" => &mut s.ensures,
                "assumes" => &mut s.assumes,
                "decreases" => &mut s.decreases,
                "loop_invariant" => &mut s.loop_invariants,
                _ => bail!("unsupported function marker {kind}"),
            }
            .push(expr.to_string());
        }
        ensure!(
            !s.ensures.is_empty() || !s.invariants.is_empty(),
            "missing #[provably::ensures(...)]"
        );
        Ok(s)
    }

    /// Signed fields anywhere in a type affect its own arithmetic mode.
    /// An invariant's meaning must be independent of the function using it.
    fn collect(&mut self, c: &Crate, ty: &Ty, depth: usize) -> Result<bool> {
        ensure!(depth <= 32, "recursive or excessively deep signature");
        let mut signed = false;
        match ty {
            Ty::Int(n) => signed = n.starts_with('i'),
            Ty::Ref(t, _) | Ty::Array(t, _) => signed = self.collect(c, t, depth + 1)?,
            Ty::Tuple(ts) => {
                for t in ts {
                    signed |= self.collect(c, t, depth + 1)?;
                }
            }
            Ty::Adt(name) => {
                if let Some(spec) = self.types.get(name) {
                    return Ok(spec.signed);
                }
                let mut layout = c
                    .adts
                    .iter()
                    .find(|a| a.name == *name)
                    .with_context(|| format!("missing type definition for {name}"))?
                    .clone();
                for (_, field) in layout.variants.iter().flat_map(|v| &v.fields) {
                    signed |= self.collect(c, field, depth + 1)?;
                }
                let mut invariants = vec![];
                for doc in layout.docs.drain(..).filter(|d| d.starts_with("provably:")) {
                    let (kind, e) = marker(&doc)?;
                    ensure!(kind == "invariant", "unsupported type marker {kind}");
                    self.invariants.push(format!("{name}: {e}"));
                    invariants.push(e.to_string());
                }
                self.types.insert(
                    name.clone(),
                    TypeSpec {
                        layout,
                        signed,
                        invariants,
                    },
                );
            }
            Ty::Unit | Ty::Bool | Ty::Unsupported(_) => (),
        }
        Ok(signed)
    }
}

pub struct Scope<'a> {
    pub krate: &'a Crate,
    pub body: &'a Body,
    pub spec: &'a Specification,
    pub args: &'a [Value],
    pub old: &'a Memory,
    pub now: &'a Memory,
    pub result: Option<&'a Value>,
}

impl Scope<'_> {
    pub fn entry(&self) -> Result<Vec<(String, Expr)>> {
        let mut out = self.invariants(false)?;
        for (kind, clauses) in [
            ("requires", &self.spec.requires),
            ("assumes", &self.spec.assumes),
        ] {
            for (i, s) in clauses.iter().enumerate() {
                out.push((format!("{kind} #{} ({s})", i + 1), self.predicate(s)?));
            }
        }
        Ok(out)
    }

    pub fn exit(&self) -> Result<Vec<(String, Expr)>> {
        let mut out = self.invariants(true)?;
        for (i, s) in self.spec.ensures.iter().enumerate() {
            out.push((format!("ensures #{} ({s})", i + 1), self.predicate(s)?));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
