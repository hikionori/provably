//! Type-check every operand before building or simplifying its formula.
//! The spec language has two scalar sorts, integers and booleans.
use super::{Scope, parse};
use crate::{
    ir::{Expr, Op, Sort, bounds},
    memory::Value,
    mir_data::{Place, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use syn::{BinOp, Expr as E, UnOp, ext::IdentExt};

#[derive(Clone, Copy, Default)]
struct View<'a> {
    signed: bool,
    old: bool,
    induction: bool,
    subject: Option<&'a Value>,
    index: Option<(&'a str, i128)>,
}

fn int(e: Expr) -> Value {
    Value::Scalar(e, Ty::Int("mathematical".into()))
}
fn boolean(e: Expr) -> Value {
    Value::Scalar(e, Ty::Bool)
}

fn sort(t: &Ty) -> Result<Sort> {
    match t {
        Ty::Bool => Ok(Sort::Bool),
        Ty::Int(_) => Ok(Sort::Int),
        _ => bail!("expected a scalar in contract, got {t:?}"),
    }
}

fn expect(v: Value, expected: Sort) -> Result<Expr> {
    let Value::Scalar(expr, ty) = v else {
        bail!("expected {expected:?} in contract")
    };
    ensure!(
        sort(&ty)? == expected,
        "expected {expected:?} in contract, got {ty:?}"
    );
    Ok(expr)
}

fn binary(op: &BinOp, lhs: Value, rhs: Value, signed: bool) -> Result<Value> {
    use BinOp::*;
    let (x, t) = lhs.scalar()?;
    let (y, u) = rhs.scalar()?;
    let kind = sort(&t)?;
    ensure!(kind == sort(&u)?, "contract operands have different sorts");
    if matches!(op, Eq(_) | Ne(_)) {
        let eq = x.binary(Op::Eq, y);
        return Ok(boolean(if matches!(op, Eq(_)) { eq } else { eq.negate() }));
    }
    if matches!(op, And(_) | Or(_)) {
        ensure!(kind == Sort::Bool, "expected boolean operands");
        return Ok(boolean(x.binary(
            if matches!(op, And(_)) {
                Op::And
            } else {
                Op::Or
            },
            y,
        )));
    }
    ensure!(kind == Sort::Int, "expected integer operands");
    Ok(match op {
        Add(_) => int(x.binary(Op::Add, y)),
        Sub(_) => int(x.binary(if signed { Op::Sub } else { Op::NatSub }, y)),
        Mul(_) => int(x.binary(Op::Mul, y)),
        Div(_) => int(x.binary(Op::Div, y)),
        Rem(_) => int(x.binary(Op::Rem, y)),
        Le(_) => boolean(x.binary(Op::Le, y)),
        Lt(_) => boolean(x.binary(Op::Lt, y)),
        Ge(_) => boolean(y.binary(Op::Le, x)),
        Gt(_) => boolean(y.binary(Op::Lt, x)),
        _ => bail!(
            "unsupported binary contract operator {}",
            op.to_token_stream()
        ),
    })
}

impl Scope<'_> {
    pub fn predicate(&self, s: &str) -> Result<Expr> {
        let view = View {
            signed: self.spec.signed,
            ..View::default()
        };
        expect(self.eval(&parse(s)?, view)?, Sort::Bool)
            .with_context(|| format!("invalid predicate {s}"))
    }

    /// Evaluate a recursion measure at the entry snapshot. A decrease is
    /// checked separately by the caller at each recursive application.
    pub fn measure(&self, s: &str) -> Result<Expr> {
        let view = View {
            signed: self.spec.signed,
            old: true,
            ..View::default()
        };
        expect(self.eval(&parse(s)?, view)?, Sort::Int)
            .with_context(|| format!("invalid recursion measure {s}"))
    }

    /// A loop invariant or measure can observe current named locals and uses
    /// the function-entry snapshot for old(arguments). Loop locals cannot
    /// appear within old because they did not exist at entry.
    pub fn loop_expr(&self, s: &str) -> Result<Expr> {
        let view = View {
            signed: self.spec.signed,
            induction: true,
            ..View::default()
        };
        self.eval(&parse(s)?, view)?.expr()
    }

    pub(super) fn type_predicate(&self, s: &str, subject: &Value, signed: bool) -> Result<Expr> {
        let view = View {
            signed,
            subject: Some(subject),
            ..View::default()
        };
        expect(self.eval(&parse(s)?, view)?, Sort::Bool)
    }

    /// Return a binding, preserving reference identity until the caller
    /// decides whether an explicit dereference is legal.
    fn lookup(&self, name: &str, view: View<'_>) -> Result<Value> {
        if let Some((id, n)) = view.index
            && name == id
        {
            return Ok(int(Expr::Int(n)));
        }
        if let Some(subject) = view.subject {
            ensure!(name == "self", "only self is in scope in invariants");
            return Ok(subject.clone());
        }
        if name == "result" {
            ensure!(
                !view.old && !view.induction,
                "result unavailable in old or at a loop"
            );
            return Ok(self.result.context("result in precondition")?.clone());
        }
        if view.induction && !view.old {
            let mut matches = self
                .body
                .local_names
                .iter()
                .enumerate()
                .filter(|(_, x)| x.as_deref() == Some(name));
            let (local, _) = matches
                .next()
                .with_context(|| format!("unknown or shadowed loop variable {name}"))?;
            ensure!(
                local != 0 && matches.next().is_none(),
                "ambiguous loop variable {name}"
            );
            return self.now.read(&Place {
                local,
                projection: vec![],
            });
        }
        let i = self
            .body
            .arg_names
            .iter()
            .position(|a| a == name)
            .with_context(|| format!("unknown contract variable {name}"))?;
        self.args
            .get(i)
            .cloned()
            .context("missing contract argument")
    }

    fn eval(&self, e: &E, view: View<'_>) -> Result<Value> {
        let mem = if view.old { self.old } else { self.now };
        let value = |x: &E| self.eval(x, view);
        let number = |x: &E| expect(value(x)?, Sort::Int);
        let pred = |x: &E| expect(value(x)?, Sort::Bool);
        Ok(match e {
            E::Paren(p) => value(&p.expr)?,
            E::Group(p) => value(&p.expr)?,
            E::Path(p) if p.qself.is_none() => {
                if let Some(id) = p.path.get_ident() {
                    mem.deref(&self.lookup(&id.unraw().to_string(), view)?)?
                } else {
                    ensure!(p.path.segments.len() == 2, "unsupported contract path");
                    let ty = &p.path.segments[0].ident.to_string();
                    let (lo, hi) = bounds(ty, self.krate.pointer_width)?;
                    int(Expr::Int(
                        match p.path.segments[1].ident.to_string().as_str() {
                            "MAX" => hi,
                            "MIN" => lo,
                            _ => bail!("unsupported type constant"),
                        },
                    ))
                }
            }
            E::Lit(l) => match &l.lit {
                syn::Lit::Bool(b) => boolean(Expr::Bool(b.value)),
                syn::Lit::Int(n) if n.suffix().is_empty() => int(Expr::Int(n.base10_parse()?)),
                _ => bail!("use boolean or unsuffixed integer literals"),
            },
            E::Field(f) => {
                let key = match &f.member {
                    syn::Member::Named(id) => id.unraw().to_string(),
                    syn::Member::Unnamed(i) => i.index.to_string(),
                };
                mem.field(self.krate, &value(&f.base)?, &key)?
            }
            E::Index(i) => {
                let idx = number(&i.index)?;
                ensure!(
                    matches!(idx, Expr::Int(_)),
                    "unsupported dynamic specification index"
                );
                mem.index(&value(&i.expr)?, idx)?
            }
            E::Unary(u) => match u.op {
                UnOp::Not(_) => boolean(pred(&u.expr)?.negate()),
                UnOp::Neg(_) => int(Expr::Int(0).binary(Op::Sub, number(&u.expr)?)),
                UnOp::Deref(_) => {
                    let E::Path(p) = &*u.expr else {
                        bail!("expected reference name")
                    };
                    ensure!(p.qself.is_none(), "qualified dereference");
                    let id = p.path.get_ident().context("expected reference name")?;
                    let v = self.lookup(&id.unraw().to_string(), view)?;
                    ensure!(matches!(v, Value::Ref(..)), "expected reference input");
                    mem.deref(&v)?
                }
                _ => bail!("unsupported unary contract operator"),
            },
            E::Binary(b) => binary(&b.op, value(&b.left)?, value(&b.right)?, view.signed)?,
            E::MethodCall(m) if m.turbofish.is_none() => {
                let receiver = value(&m.receiver)?;
                let method = m.method.to_string();
                match (&receiver, method.as_str(), m.args.len()) {
                    (Value::Product(Ty::Array(_, n), _), "len", 0) => int(Expr::Int(*n as i128)),
                    (Value::Enum(Ty::Adt(name), tag, payloads), op, n) => {
                        let option = name.starts_with("core::option::Option<");
                        let result = name.starts_with("core::result::Result<");
                        let variant = match (op, n) {
                            ("is_some", 0) | ("unwrap_or", 1) if option => "Some",
                            ("is_none", 0) if option => "None",
                            ("is_ok", 0) | ("unwrap_or", 1) if result => "Ok",
                            ("is_err", 0) if result => "Err",
                            _ => bail!("unsupported enum predicate {op}"),
                        };
                        let (index, shape) = self
                            .krate
                            .adts
                            .iter()
                            .find(|a| a.name == *name)
                            .and_then(|a| {
                                a.variants
                                    .iter()
                                    .enumerate()
                                    .find(|(_, v)| v.name == variant)
                            })
                            .context("missing enum variant")?;
                        let hit = tag
                            .clone()
                            .binary(Op::Eq, Expr::Int(shape.discriminant.parse()?));
                        if op == "unwrap_or" {
                            let ty = &shape.fields.first().context("missing variant field")?.1;
                            let fallback = expect(value(&m.args[0])?, sort(ty)?)?;
                            let output = if hit == Expr::Bool(false) {
                                fallback
                            } else {
                                let field = payloads
                                    .get(index)
                                    .and_then(|f| f.first())
                                    .context("missing variant payload")?;
                                hit.ite(field.expr()?, fallback)
                            };
                            Value::Scalar(output, ty.clone())
                        } else {
                            boolean(hit)
                        }
                    }
                    _ => bail!("unsupported specification method {method}"),
                }
            }
            E::Call(f) => {
                let E::Path(p) = &*f.func else {
                    bail!("unsupported contract call")
                };
                ensure!(p.qself.is_none(), "qualified contract call");
                let name = p
                    .path
                    .get_ident()
                    .context("unsupported contract call")?
                    .to_string();
                match (name.as_str(), f.args.len()) {
                    ("old", 1)
                        if !view.old
                            && (self.result.is_some() || view.induction)
                            && view.subject.is_none() =>
                    {
                        self.eval(&f.args[0], View { old: true, ..view })?
                    }
                    ("implies", 2) => {
                        boolean(pred(&f.args[0])?.negate().binary(Op::Or, pred(&f.args[1])?))
                    }
                    ("math_sub", 2) => {
                        int(number(&f.args[0])?.binary(Op::Sub, number(&f.args[1])?))
                    }
                    ("nat_sub", 2) => {
                        int(number(&f.args[0])?.binary(Op::NatSub, number(&f.args[1])?))
                    }
                    ("forall" | "exists", 3) if view.index.is_none() => {
                        let (Expr::Int(lo), Expr::Int(hi), E::Closure(cl)) =
                            (number(&f.args[0])?, number(&f.args[1])?, &f.args[2])
                        else {
                            bail!("expected constant bounds and closure")
                        };
                        ensure!(
                            lo < hi && hi.abs_diff(lo) <= 64,
                            "unsupported finite quantifier range"
                        );
                        ensure!(
                            cl.inputs.len() == 1
                                && cl.capture.is_none()
                                && cl.constness.is_none()
                                && cl.asyncness.is_none()
                                && cl.movability.is_none()
                                && cl.lifetimes.is_none()
                                && matches!(cl.output, syn::ReturnType::Default),
                            "expected |index| expression"
                        );
                        let syn::Pat::Ident(i) = &cl.inputs[0] else {
                            bail!("expected index name")
                        };
                        ensure!(
                            i.by_ref.is_none() && i.mutability.is_none() && i.subpat.is_none(),
                            "expected index name"
                        );
                        let id = i.ident.unraw().to_string();
                        let all = name == "forall";
                        let mut fold = Expr::Bool(all);
                        for n in lo..hi {
                            let v = self.eval(
                                &cl.body,
                                View {
                                    index: Some((&id, n)),
                                    ..view
                                },
                            )?;
                            fold = fold
                                .binary(if all { Op::And } else { Op::Or }, expect(v, Sort::Bool)?);
                        }
                        boolean(fold)
                    }
                    _ => bail!("unsupported contract call {name}"),
                }
            }
            _ => bail!("unsupported contract expression {}", e.to_token_stream()),
        })
    }
}
