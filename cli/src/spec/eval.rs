//! Type-check every operand before building or simplifying its formula.
//! The spec language has two scalar sorts, integers and booleans.
use super::{Checked, Scope, logical, parse};
use crate::{
    ir::{Expr, Op, Sort, bounds},
    memory::{Value, models},
    mir_data::{Place, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use std::cell::{Cell, RefCell};
use syn::{BinOp, Expr as E, UnOp, ext::IdentExt};

/// Acyclic definitions may still duplicate their arguments exponentially.
/// Count syntax evaluation, copied scalar trees and outstanding guards across
/// logical calls, including the preconditions and ghosts of each expansion.
#[derive(Default)]
pub(super) struct Budget {
    work: Cell<usize>,
    depth: Cell<usize>,
}

impl Budget {
    fn tick(&self) -> Result<()> {
        ensure!(
            self.work.get() < 262_144,
            "contract expansion limit exceeded"
        );
        self.work.set(self.work.get() + 1);
        Ok(())
    }

    fn tree(&self, e: &Expr, depth: usize) -> Result<()> {
        ensure!(depth < 160, "contract expression limit exceeded");
        self.tick()?;
        match e {
            Expr::Var(_) | Expr::Int(_) | Expr::Bool(_) => (),
            Expr::Not(x) => self.tree(x, depth + 1)?,
            Expr::Binary(_, x, y) => {
                self.tree(x, depth + 1)?;
                self.tree(y, depth + 1)?;
            }
            Expr::Ite(c, x, y) => {
                self.tree(c, depth + 1)?;
                self.tree(x, depth + 1)?;
                self.tree(y, depth + 1)?;
            }
        }
        Ok(())
    }
}

/// Lexical bindings for finite quantifiers. An inner body sees the enclosing
/// indices, including inside old(...), without changing the memory snapshot.
struct Index<'a> {
    parent: Option<&'a Index<'a>>,
    name: &'a str,
    value: i128,
    instances: u128,
}

#[derive(Clone, Copy)]
struct View<'a> {
    guards: &'a RefCell<Vec<Expr>>,
    budget: &'a Budget,
    signed: bool,
    old: bool,
    induction: bool,
    ghost: bool,
    subject: Option<&'a Value>,
    index: Option<&'a Index<'a>>,
}

impl<'a> View<'a> {
    fn new(signed: bool, guards: &'a RefCell<Vec<Expr>>, budget: &'a Budget) -> Self {
        Self {
            signed,
            guards,
            budget,
            old: false,
            induction: false,
            ghost: false,
            subject: None,
            index: None,
        }
    }

    fn require(self, claim: Expr) -> Result<()> {
        if claim != Expr::Bool(true) {
            self.budget.tree(&claim, 0)?;
            let mut guards = self.guards.borrow_mut();
            ensure!(guards.len() < 512, "contract definedness limit exceeded");
            guards.push(claim);
        }
        Ok(())
    }

    fn bound(self, name: &str) -> Option<i128> {
        let mut next = self.index;
        while let Some(i) = next {
            if i.name == name {
                return Some(i.value);
            }
            next = i.parent;
        }
        None
    }
}

fn block_expr(b: &syn::Block) -> Result<&E> {
    let [syn::Stmt::Expr(e, None)] = b.stmts.as_slice() else {
        bail!("contract branches need one expression without a semicolon")
    };
    Ok(e)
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
    fn ghost(
        &self,
        name: &str,
        clause: &str,
        guards: &RefCell<Vec<Expr>>,
        budget: &Budget,
    ) -> Result<Value> {
        let view = View {
            old: true,
            ghost: true,
            ..View::new(self.spec.signed, guards, budget)
        };
        let value = self
            .eval(&parse(clause)?, view)
            .with_context(|| format!("invalid ghost {name}"))?;
        let (_, ty) = value.scalar().context("expected scalar ghost value")?;
        sort(&ty)?;
        Ok(value)
    }

    pub(super) fn ghost_conditions(&self, budget: &Budget) -> Result<Vec<(String, Checked)>> {
        let mut out = vec![];
        for (name, definition) in &self.spec.ghosts {
            let checks = RefCell::default();
            self.ghost(name, definition, &checks, budget)?;
            let guards = checks.into_inner();
            if !guards.is_empty() {
                out.push((
                    format!("ghost {name}"),
                    Checked {
                        value: Expr::Bool(true),
                        guards,
                    },
                ));
            }
        }
        Ok(out)
    }

    pub fn predicate(&self, s: &str) -> Result<Checked> {
        self.predicate_in(s, &Budget::default())
    }

    pub(super) fn predicate_in(&self, s: &str, budget: &Budget) -> Result<Checked> {
        let guards = RefCell::default();
        let view = View::new(self.spec.signed, &guards, budget);
        let value = expect(self.eval(&parse(s)?, view)?, Sort::Bool)
            .with_context(|| format!("invalid predicate {s}"))?;
        Ok(Checked {
            value,
            guards: guards.into_inner(),
        })
    }

    /// The caller checks descent at each recursive application.
    pub fn measure(&self, s: &str) -> Result<Checked> {
        let guards = RefCell::default();
        let budget = Budget::default();
        let view = View {
            old: true,
            ..View::new(self.spec.signed, &guards, &budget)
        };
        let value = expect(self.eval(&parse(s)?, view)?, Sort::Int)
            .with_context(|| format!("invalid recursion measure {s}"))?;
        Ok(Checked {
            value,
            guards: guards.into_inner(),
        })
    }

    /// Loop locals cannot appear within old because they did not exist at entry.
    pub fn loop_expr(&self, s: &str) -> Result<Checked> {
        let guards = RefCell::default();
        let budget = Budget::default();
        let view = View {
            induction: true,
            ..View::new(self.spec.signed, &guards, &budget)
        };
        let value = self.eval(&parse(s)?, view)?.expr()?;
        Ok(Checked {
            value,
            guards: guards.into_inner(),
        })
    }

    pub(super) fn type_predicate(&self, s: &str, subject: &Value, signed: bool) -> Result<Checked> {
        let guards = RefCell::default();
        let budget = Budget::default();
        let view = View {
            subject: Some(subject),
            ..View::new(signed, &guards, &budget)
        };
        let value = expect(self.eval(&parse(s)?, view)?, Sort::Bool)?;
        Ok(Checked {
            value,
            guards: guards.into_inner(),
        })
    }

    /// A right operand contributes obligations only when it is evaluated.
    /// Its syntax and sort are always validated.
    fn conditional(&self, e: &E, when: &Expr, view: View<'_>) -> Result<Value> {
        let guards = RefCell::default();
        let scoped = View {
            guards: &guards,
            ..view
        };
        let right = self.eval(e, scoped)?;
        for check in guards.into_inner() {
            view.require(when.clone().negate().binary(Op::Or, check))?;
        }
        Ok(right)
    }

    /// Substitute evaluated arguments, retaining the callee's signedness,
    /// parameter names and contract scope. No Rust expression is spliced.
    fn logical_call(&self, name: &str, call: &syn::ExprCall, view: View<'_>) -> Result<Value> {
        ensure!(
            view.subject.is_none(),
            "logical calls in type invariants are unsupported"
        );
        let def = self
            .spec
            .definitions
            .get(name)
            .context("unregistered logical dependency")?;
        let body = &def.signature;
        ensure!(
            call.args.len() == body.args,
            "logical call arity mismatch for {name}"
        );
        let mut args = Vec::with_capacity(body.args);
        for (expr, ty) in call.args.iter().zip(&body.locals[1..]) {
            let e = expect(self.eval(expr, view)?, sort(ty)?)?;
            view.require(crate::memory::range(
                ty,
                self.krate.pointer_width,
                e.clone(),
            )?)?;
            args.push(Value::Scalar(e, ty.clone()));
        }
        let scope = Scope {
            krate: self.krate,
            body,
            spec: &def.spec,
            args: &args,
            old: self.old,
            now: self.now,
            result: None,
        };
        for (_, clause) in scope.entry_clauses_in(view.budget)? {
            for guard in clause.guards {
                view.require(guard)?;
            }
            view.require(clause.value)?;
        }
        let value = scope.eval(
            &parse(&def.expression)?,
            View::new(def.spec.signed, view.guards, view.budget),
        )?;
        let ty = &body.locals[0];
        let e = expect(value, sort(ty)?)?;
        view.require(crate::memory::range(
            ty,
            self.krate.pointer_width,
            e.clone(),
        )?)?;
        Ok(Value::Scalar(e, ty.clone()))
    }

    /// Return a binding, preserving reference identity until the caller
    /// decides whether an explicit dereference is legal.
    fn lookup(&self, name: &str, view: View<'_>) -> Result<Value> {
        if let Some(n) = view.bound(name) {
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
        if let Some(clause) = self.spec.ghosts.get(name) {
            ensure!(!view.ghost, "nested ghost reference {name}");
            return self.ghost(name, clause, view.guards, view.budget);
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
        let value = self.args.get(i).context("missing contract argument")?;
        if let Value::Scalar(e, _) = value {
            view.budget.tree(e, 0)?;
        }
        Ok(value.clone())
    }

    fn eval(&self, e: &E, view: View<'_>) -> Result<Value> {
        view.budget.tick()?;
        let depth = view.budget.depth.get();
        ensure!(depth < 96, "contract evaluation depth limit exceeded");
        view.budget.depth.set(depth + 1);
        let result = self.eval_expr(e, view);
        view.budget.depth.set(depth);
        result
    }

    fn eval_expr(&self, e: &E, view: View<'_>) -> Result<Value> {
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
                    let interval = bounds(ty, self.krate.pointer_width)?;
                    int(match p.path.segments[1].ident.to_string().as_str() {
                        "MAX" => Expr::unsigned(interval.max),
                        "MIN" => Expr::Int(interval.min),
                        _ => bail!("unsupported type constant"),
                    })
                }
            }
            E::Lit(l) => match &l.lit {
                syn::Lit::Bool(b) => boolean(Expr::Bool(b.value)),
                syn::Lit::Int(n) if n.suffix().is_empty() => int(Expr::unsigned(n.base10_parse()?)),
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
                let (guards, result) = models::index(mem, &value(&i.expr)?, &value(&i.index)?)?;
                for guard in guards {
                    view.require(guard)?;
                }
                result
            }
            E::Unary(u) => match u.op {
                UnOp::Not(_) => boolean(pred(&u.expr)?.negate()),
                UnOp::Neg(_) => int(Expr::Int(0).binary(Op::Sub, number(&u.expr)?)),
                UnOp::Deref(_) if matches!(&*u.expr,E::Unary(n) if matches!(n.op,UnOp::Deref(_))) =>
                {
                    let Value::Product(Ty::Boxed(_), items) = value(&u.expr)? else {
                        bail!("expected a borrowed Box")
                    };
                    items.into_iter().next().context("missing boxed element")?
                }
                UnOp::Deref(_) => {
                    let E::Path(p) = &*u.expr else {
                        bail!("expected reference name")
                    };
                    ensure!(p.qself.is_none(), "qualified dereference");
                    let id = p.path.get_ident().context("expected reference name")?;
                    let v = self.lookup(&id.unraw().to_string(), view)?;
                    match v {
                        Value::Product(Ty::Boxed(_), items) => items
                            .into_iter()
                            .next()
                            .context("missing owned Box element")?,
                        Value::Ref(..) => mem.deref(&v)?,
                        _ => bail!("expected reference or owned Box input"),
                    }
                }
                _ => bail!("unsupported unary contract operator"),
            },
            E::If(branch) => {
                let cond = pred(&branch.cond)?;
                let (_, otherwise) = branch
                    .else_branch
                    .as_ref()
                    .context("contract if requires an else")?;
                let no = match &**otherwise {
                    E::If(_) => otherwise.as_ref(),
                    E::Block(b) if b.label.is_none() => block_expr(&b.block)?,
                    _ => bail!("unsupported contract else branch"),
                };
                let yes = self.conditional(block_expr(&branch.then_branch)?, &cond, view)?;
                let no = self.conditional(no, &cond.clone().negate(), view)?;
                let (left, lty) = yes.scalar()?;
                let (right, rty) = no.scalar()?;
                let kind = sort(&lty)?;
                ensure!(kind == sort(&rty)?, "mismatched contract branches");
                let result = cond.ite(left, right);
                if kind == Sort::Int {
                    int(result)
                } else {
                    boolean(result)
                }
            }
            E::Binary(b) if matches!(b.op, BinOp::And(_) | BinOp::Or(_)) => {
                let left = pred(&b.left)?;
                let and = matches!(b.op, BinOp::And(_));
                let when = if and {
                    left.clone()
                } else {
                    left.clone().negate()
                };
                let right = expect(self.conditional(&b.right, &when, view)?, Sort::Bool)?;
                boolean(left.binary(if and { Op::And } else { Op::Or }, right))
            }
            E::Binary(b) => {
                let left = value(&b.left)?;
                let right = value(&b.right)?;
                if matches!(b.op, BinOp::Div(_) | BinOp::Rem(_)) {
                    let divisor = expect(right.clone(), Sort::Int)?;
                    view.require(divisor.binary(Op::Eq, Expr::Int(0)).negate())?;
                }
                binary(&b.op, left, right, view.signed)?
            }
            E::MethodCall(m) if m.turbofish.is_none() => {
                let args = m.args.iter().map(value).collect::<Result<Vec<_>>>()?;
                let method = m.method.to_string();
                let (guards, result) = if let E::MethodCall(get) = &*m.receiver
                    && get.method == "get"
                    && get.turbofish.is_none()
                    && get.args.len() == 1
                {
                    models::get(
                        &value(&get.receiver)?,
                        &value(&get.args[0])?,
                        &method,
                        &args,
                    )?
                } else if method == "unwrap" && args.is_empty() {
                    let (guard, payload) = models::unwrap(self.krate, &value(&m.receiver)?)?;
                    (vec![guard], payload)
                } else {
                    models::observe(self.krate, &value(&m.receiver)?, &method, &args)?
                };
                for guard in guards {
                    view.require(guard)?;
                }
                result
            }
            E::Call(f) => {
                if let Some(name) = logical::resolve(f) {
                    return self
                        .logical_call(&name, f, view)
                        .with_context(|| format!("logical call crate::{name}"));
                }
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
                        let left = pred(&f.args[0])?;
                        let right = expect(self.conditional(&f.args[1], &left, view)?, Sort::Bool)?;
                        boolean(left.negate().binary(Op::Or, right))
                    }
                    ("math_sub", 2) => {
                        int(number(&f.args[0])?.binary(Op::Sub, number(&f.args[1])?))
                    }
                    ("nat_sub", 2) => {
                        int(number(&f.args[0])?.binary(Op::NatSub, number(&f.args[1])?))
                    }
                    ("forall" | "exists", 3) => {
                        let (Expr::Int(lo), Expr::Int(hi), E::Closure(cl)) =
                            (number(&f.args[0])?, number(&f.args[1])?, &f.args[2])
                        else {
                            bail!("expected constant bounds and closure")
                        };
                        ensure!(
                            lo < hi && hi.abs_diff(lo) <= 64,
                            "unsupported finite quantifier range"
                        );
                        // Each parent's product is already at most 64.
                        let instances = view.index.map_or(1, |i| i.instances) * hi.abs_diff(lo);
                        ensure!(
                            instances <= 64,
                            "unsupported nested quantifier range product"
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
                        ensure!(
                            !self.spec.ghosts.contains_key(&id)
                                && id != "result"
                                && view.bound(&id).is_none(),
                            "index shadows a ghost, result or enclosing index"
                        );
                        let all = name == "forall";
                        let mut fold = Expr::Bool(all);
                        for n in lo..hi {
                            let index = Index {
                                parent: view.index,
                                name: &id,
                                value: n,
                                instances,
                            };
                            let v = self.eval(
                                &cl.body,
                                View {
                                    index: Some(&index),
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
