//! Decode expanded annotations, validate the specification language and
//! substitute values from the entry, exit or induction point of a function.
mod eval;
mod invariants;
mod logical;
pub(crate) use logical::dependencies;

use crate::{
    ir::Expr,
    memory::{Memory, Value},
    mir_data::{Adt, Body, Crate, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ghosts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub safety: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pure: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lemma: bool,
    pub decreases: Vec<String>,
    pub loop_invariants: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    definitions: BTreeMap<String, logical::Definition>,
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
    if matches!(kind, "verify" | "pure" | "lemma") {
        ensure!(expr.is_empty(), "unexpected arguments to {kind}");
    } else {
        parse(expr)?;
    }
    Ok((kind, expr))
}

impl Specification {
    pub fn extract(c: &Crate, b: &Body) -> Result<Self> {
        let _timer = crate::timing::start("contract_extraction");
        let mut s = Self::base(c, b)?;
        s.bind_logical(c, b)?;
        Ok(s)
    }
    fn base(c: &Crate, b: &Body) -> Result<Self> {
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
                "verify"=>{s.safety=true;continue}
                "pure"=>{s.pure=true;continue}
                "lemma"=>{s.lemma=true;s.pure=true;continue}
                "ghost"=>{
                    let E::Assign(assign)=parse(expr)? else{bail!("expected #[ghost(name = expression)]")};
                    let E::Path(id)=*assign.left else{bail!("expected ghost variable name")};
                    let name=id.path.get_ident().context("expected ghost variable name")?.unraw().to_string();
                    ensure!(id.qself.is_none() && name!="result" && name!="self" && !b.arg_names.contains(&name) && !b.local_names.iter().flatten().any(|n|n==&name),"ambiguous ghost variable {name}");
                    ensure!(s.ghosts.insert(name,assign.right.to_token_stream().to_string()).is_none(),"duplicate ghost name");
                    continue
                }
                "frame"=> {
                    let mut e=parse(expr)?;
                    while let E::Field(f) = e { e = *f.base; }
                    let E::Path(id)=e else{bail!("frame expects a mutable input or a field of one")};
                    let root=id.path.get_ident().context("invalid frame root")?.unraw().to_string();
                    ensure!(b.arg_names.iter().enumerate().any(|(i,n)|n==&root && matches!(b.locals[i+1],Ty::Ref(_,true))),"frame requires a mutable reference input");
                    &mut s.frames
                }
                "hint"=>&mut s.hints,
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
            s.safety || !s.ensures.is_empty() || !s.invariants.is_empty() || !s.frames.is_empty(),
            "missing #[provably::ensures(...)]"
        );
        if s.pure {
            ensure!(
                !b.locals[1..=b.args]
                    .iter()
                    .any(|t| matches!(t, Ty::Ref(_, true))),
                "pure functions cannot take mutable references"
            );
        }
        if s.lemma {
            ensure!(
                b.locals[0] == Ty::Unit && !s.ensures.is_empty(),
                "a lemma must return unit and state a conclusion"
            );
        }
        Ok(s)
    }

    /// Signed fields anywhere in a type affect its own arithmetic mode.
    /// An invariant's meaning must be independent of the function using it.
    fn collect(&mut self, c: &Crate, ty: &Ty, depth: usize) -> Result<bool> {
        ensure!(depth <= 32, "recursive or excessively deep signature");
        let mut signed = false;
        match ty {
            Ty::Int(n) => signed = n.starts_with('i'),
            Ty::Ref(t, _)
            | Ty::Array(t, _)
            | Ty::Sequence(t, _)
            | Ty::BoolMap(t, _)
            | Ty::Boxed(t) => signed = self.collect(c, t, depth + 1)?,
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

/// Expressions are total in the backends. Each partial operation in a
/// specification also produces an independent definedness obligation.
#[derive(Debug)]
pub struct Checked {
    pub value: Expr,
    pub guards: Vec<Expr>,
}

impl Checked {
    pub fn clauses(self, name: String) -> impl Iterator<Item = (String, Expr)> {
        let label = format!("definedness: {name}");
        self.guards
            .into_iter()
            .map(move |e| (label.clone(), e))
            .chain([(name, self.value)])
    }
}

pub struct Exit {
    pub claims: Vec<(String, Expr)>,
    /// Includes definedness checks for the invariants of actual exit values.
    pub invariant_goals: usize,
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
        Ok(self
            .entry_clauses()?
            .into_iter()
            .flat_map(|(name, e)| e.clauses(name))
            .collect())
    }

    pub fn entry_clauses(&self) -> Result<Vec<(String, Checked)>> {
        self.entry_clauses_in(&eval::Budget::default())
    }

    fn entry_clauses_in(&self, budget: &eval::Budget) -> Result<Vec<(String, Checked)>> {
        let mut out = self.invariants(false)?;
        out.extend(self.ghost_conditions(budget)?);
        for (kind, clauses) in [
            ("requires", &self.spec.requires),
            ("assumes", &self.spec.assumes),
        ] {
            for (i, s) in clauses.iter().enumerate() {
                out.push((
                    format!("{kind} #{} ({s})", i + 1),
                    self.predicate_in(s, budget)?,
                ));
            }
        }
        Ok(out)
    }

    pub fn exit(&self) -> Result<Exit> {
        let mut out = self
            .invariants(true)?
            .into_iter()
            .flat_map(|(name, e)| e.clauses(name))
            .collect::<Vec<_>>();
        let invariant_goals = out.len();
        if self.spec.safety {
            let value = self.result.context("missing safety return")?;
            let claim = match value {
                Value::Scalar(e, ty @ Ty::Int(_)) => {
                    crate::memory::range(ty, self.krate.pointer_width, e.clone())?
                }
                Value::Scalar(e, Ty::Bool) => {
                    e.clone().binary(crate::ir::Op::Or, e.clone().negate())
                }
                Value::Unit => Expr::Bool(true),
                _ => bail!("unsupported safety-only return type"),
            };
            out.push(("checked return domain".to_string(), claim));
        }
        for field in &self.spec.frames {
            out.extend(
                self.predicate(&format!("({field}) == old({field})"))?
                    .clauses(format!("frame ({field})")),
            );
        }
        for (i, s) in self.spec.ensures.iter().enumerate() {
            out.extend(
                self.predicate(s)?
                    .clauses(format!("ensures #{} ({s})", i + 1)),
            );
        }
        Ok(Exit {
            claims: out,
            invariant_goals,
        })
    }
}

#[cfg(test)]
mod tests;
