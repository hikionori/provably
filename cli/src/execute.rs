//! Symbolic execution of compiler-checked control flow. Every successor must
//! reach a return, a checked failure edge, or an explicit induction boundary.
mod bits;
mod induction;
use crate::{
    ir::{Expr, Goal, Op, Problem, bounds},
    memory::{Memory, Value, fresh_value, range},
    mir_data::{Body, Crate, Place, Rvalue, Span, Term, Ty},
    spec::{Scope, Specification},
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

pub const PANIC: &str = "::<builtin>::panic";
pub type Registry<'a> = BTreeMap<String, (&'a Body, Specification)>;

/// Observations for offline translation validation. The proof does not consume
/// these paths. Goals before entry into bb0 have an empty path.
#[derive(Default, Debug, serde::Serialize)]
pub struct Flow {
    pub paths: Vec<Vec<usize>>,
    pub returns: Vec<Return>,
}

#[derive(Debug, serde::Serialize)]
pub struct Return {
    path: Vec<usize>,
    result: Option<Expr>,
    poststate: Vec<(String, Expr)>,
    first_goal: usize,
    goal_count: usize,
}

/// Pair each observable scalar with its original input slot, even if
/// the argument local has been moved, reborrowed or rebound since entry.
/// Variant payloads without a fixed shape are deliberately omitted.
fn trace_state(entry: &Memory, now: &Memory, problem: &Problem) -> Vec<(String, Expr)> {
    fn slots(old: &Value, new: &Value, problem: &Problem, out: &mut Vec<(String, Expr)>) {
        match (old, new) {
            (Value::Scalar(Expr::Var(i), _), Value::Scalar(expr, _)) => {
                out.push((problem.vars[*i].0.clone(), expr.clone()));
            }
            (Value::Product(a, xs), Value::Product(b, ys)) if a == b && xs.len() == ys.len() => {
                for (x, y) in xs.iter().zip(ys) {
                    slots(x, y, problem, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for arg in entry.inputs() {
        if matches!(arg, Value::Ref(_, true))
            && let (Ok(before), Ok(after)) = (entry.deref(arg), now.deref(arg))
        {
            slots(&before, &after, problem, &mut out);
        }
    }
    out
}

#[derive(Clone)]
struct State {
    mem: Memory,
    facts: Vec<Expr>,
    seen: Vec<usize>,
    iterations: BTreeMap<usize, induction::Iteration>,
}

fn local(index: usize) -> Place {
    Place {
        local: index,
        projection: vec![],
    }
}

impl State {
    fn goal(&self, p: &mut Problem, span: &Span, kind: String, claim: Expr) -> Result<()> {
        ensure!(p.goals.len() < 4096, "obligation limit exceeded");
        let _emission = crate::timing::start("vc_generation");
        p.goals.push(Goal {
            kind,
            claim,
            span: span.clone(),
            facts: self.facts.clone(),
        });
        Ok(())
    }

    fn guard(&mut self, p: &mut Problem, span: &Span, kind: &str, claim: Expr) -> Result<()> {
        if !self.facts.contains(&claim) {
            self.goal(p, span, kind.to_owned(), claim.clone())?;
            self.facts.push(claim);
        }
        Ok(())
    }

    fn assign(&mut self, c: &Crate, p: &mut Problem, a: &crate::mir_data::Assign) -> Result<()> {
        let dest = self.mem.place_ty(c, &a.dest)?;
        let value = match &a.value {
            Rvalue::Model(kind, operands) => {
                let mut guards = vec![];
                let v = crate::memory::model_typed(
                    c,
                    &mut self.mem,
                    &dest,
                    kind,
                    operands,
                    &mut guards,
                )?;
                for (reason, claim) in guards {
                    self.guard(p, &a.span, &reason, claim)?;
                }
                v
            }
            Rvalue::Use(o) => self.mem.operand(o)?,
            Rvalue::Ref(place, mutable) => self.mem.borrow(place, *mutable)?,
            Rvalue::Discriminant(place) => self.mem.discriminant(c, place)?,
            Rvalue::Len(place) => {
                let Ty::Array(_, n) = self.mem.place_ty(c, place)? else {
                    bail!("unsupported length")
                };
                Value::Scalar(Expr::Int(n as i128), Ty::Int("usize".into()))
            }
            Rvalue::Aggregate(kind, ops) => {
                let vs = ops
                    .iter()
                    .map(|o| self.mem.operand(o))
                    .collect::<Result<Vec<_>>>()?;
                Value::aggregate(c, &dest, kind, vs)?
            }
            Rvalue::Cast(o, ty) => {
                let (x, from) = self.mem.operand(o)?.scalar()?;
                let Ty::Int(name) = ty else {
                    bail!("unsupported cast to {ty:?}")
                };
                let target = bounds(name, c.pointer_width)?;
                let result = match from {
                    Ty::Bool => x.ite(Expr::Int(1), Expr::Int(0)),
                    Ty::Int(n) => {
                        let source = bounds(&n, c.pointer_width)?;
                        if target.min <= source.min && source.max <= target.max {
                            x
                        } else {
                            bits::narrow(x, target)
                        }
                    }
                    _ => bail!("unsupported numeric conversion"),
                };
                Value::Scalar(result, ty.clone())
            }
            Rvalue::Unary(op, o) => {
                let (x, ty) = self.mem.operand(o)?.scalar()?;
                match op.as_str() {
                    "Not" if ty == Ty::Bool => Value::Scalar(x.negate(), ty),
                    "Not" => Value::Scalar(bits::not(&ty, x, c.pointer_width)?, ty),
                    "Neg" => {
                        let v = Expr::Int(0).binary(Op::Sub, x);
                        self.guard(
                            p,
                            &a.span,
                            "arithmetic safety: negation",
                            range(&ty, c.pointer_width, v.clone())?,
                        )?;
                        Value::Scalar(v, ty)
                    }
                    _ => bail!("unsupported unary operation {op}"),
                }
            }
            Rvalue::Binary(op, l, r) => {
                let (x, ty) = self.mem.operand(l)?.scalar()?;
                let (y, ty2) = self.mem.operand(r)?.scalar()?;
                ensure!(
                    ty == ty2 || matches!(op.as_str(), "Shl" | "Shr"),
                    "unsupported {op} operands: {ty:?} and {ty2:?}"
                );
                let boolean = |e| Value::Scalar(e, Ty::Bool);
                match op.as_str() {
                    "Eq" => boolean(x.binary(Op::Eq, y)),
                    "Ne" => boolean(x.binary(Op::Eq, y).negate()),
                    "Lt" => boolean(x.binary(Op::Lt, y)),
                    "Le" => boolean(x.binary(Op::Le, y)),
                    "Gt" => boolean(y.binary(Op::Lt, x)),
                    "Ge" => boolean(y.binary(Op::Le, x)),
                    "BitAnd" if ty == Ty::Bool => boolean(x.binary(Op::And, y)),
                    "BitOr" if ty == Ty::Bool => boolean(x.binary(Op::Or, y)),
                    "BitXor" if ty == Ty::Bool => boolean(x.binary(Op::Eq, y).negate()),
                    "BitAnd" | "BitOr" | "BitXor" => {
                        Value::Scalar(bits::mask(op, &ty, x, y, c.pointer_width)?, ty)
                    }
                    "Shl" | "Shr" => {
                        let (result, safe) = bits::shift(op, &ty, &ty2, x, y, c.pointer_width)?;
                        self.guard(p, &a.span, "arithmetic safety: shift count", safe)?;
                        Value::Scalar(result, ty)
                    }
                    "Div" | "Rem" => {
                        let Ty::Int(n) = &ty else {
                            bail!("expected integer division")
                        };
                        let min = bounds(n, c.pointer_width)?.min;
                        self.guard(
                            p,
                            &a.span,
                            "arithmetic safety: zero divisor",
                            y.clone().binary(Op::Eq, Expr::Int(0)).negate(),
                        )?;
                        if min < 0 {
                            let overflow = x
                                .clone()
                                .binary(Op::Eq, Expr::Int(min))
                                .binary(Op::And, y.clone().binary(Op::Eq, Expr::Int(-1)));
                            self.guard(
                                p,
                                &a.span,
                                "arithmetic safety: signed division",
                                overflow.negate(),
                            )?;
                        }
                        Value::Scalar(x.binary(if op == "Div" { Op::Div } else { Op::Rem }, y), ty)
                    }
                    "Add" | "Sub" | "Mul" | "AddWithOverflow" | "SubWithOverflow"
                    | "MulWithOverflow" => {
                        let operator = match &op[..3] {
                            "Add" => Op::Add,
                            "Sub" => Op::Sub,
                            _ => Op::Mul,
                        };
                        let result = x.binary(operator, y);
                        let safe = range(&ty, c.pointer_width, result.clone())?;
                        // Also require the mathematical result to be in range
                        // independently of any later MIR inspection of the flag.
                        self.guard(
                            p,
                            &a.span,
                            &format!("arithmetic safety: {op}"),
                            safe.clone(),
                        )?;
                        let v = Value::Scalar(result, ty);
                        if op.ends_with("WithOverflow") {
                            Value::aggregate(c, &dest, "tuple", vec![v, boolean(safe.negate())])?
                        } else {
                            v
                        }
                    }
                    _ => bail!("unsupported operation {op}"),
                }
            }
        };
        if let Value::Scalar(e, _) = &value {
            e.sort(&p.vars)?;
        }
        self.mem.write(&a.dest, value)
    }
}

fn switch_value(ty: &Ty, bits: &str, width: u8) -> Result<Expr> {
    let raw = bits.parse::<u128>()?;
    Ok(match ty {
        Ty::Bool if raw <= 1 => Expr::Bool(raw == 1),
        Ty::Int(n) => bounds(n, width)?.pattern(raw)?,
        _ => bail!("unsupported switch type"),
    })
}

struct Function<'a> {
    c: &'a Crate,
    b: &'a Body,
    s: &'a Specification,
    entry: Memory,
    registry: &'a Registry<'a>,
    hypotheses: Vec<Expr>,
}

impl Function<'_> {
    fn call(
        &self,
        st: &mut State,
        p: &mut Problem,
        span: &Span,
        name: &str,
        operands: &[crate::mir_data::Op],
        dest: &Place,
    ) -> Result<()> {
        let (b, s) = self
            .registry
            .get(name)
            .with_context(|| format!("unverified callee {name}"))?;
        ensure!(
            !self.s.pure || s.pure,
            "pure functions may only call verified pure functions"
        );
        ensure!(operands.len() == b.args, "incorrect callee arity");
        let args = operands
            .iter()
            .map(|o| st.mem.operand(o))
            .collect::<Result<Vec<_>>>()?;
        // At every enclosing induction cut, the entire lender of each
        // mutable argument must already have been made arbitrary. A local
        // reborrow can project into that lender but cannot invent a root.
        if !st.iterations.is_empty() {
            for (arg, ty) in args.iter().zip(&b.locals[1..=b.args]) {
                if matches!(ty, Ty::Ref(_, true)) {
                    let input = self
                        .entry
                        .mutable_input_root(arg)
                        .context("unsupported mutable loop call through a local lender")?;
                    ensure!(
                        st.iterations
                            .values()
                            .all(|it| it.mutated_inputs.contains(&input)),
                        "loop call writes an input outside its induction cut"
                    );
                }
            }
        }
        let old = st.mem.clone();
        let pre = Scope {
            krate: self.c,
            body: b,
            spec: s,
            args: &args,
            old: &old,
            now: &old,
            result: None,
        };
        for (kind, claim) in pre.entry()? {
            st.guard(p, span, &format!("call {name} {kind}"), claim)?;
        }
        if name == self.b.name {
            let measure = s.decreases.first().context("missing decreases")?;
            let entry = Scope {
                args: self.entry.inputs(),
                old: &self.entry,
                now: &self.entry,
                ..pre
            };
            let before = entry.measure(measure)?;
            let after = pre.measure(measure)?;
            for g in before.guards.into_iter().chain(after.guards) {
                st.guard(p, span, "definedness: recursive measure", g)?;
            }
            let (before, after) = (before.value, after.value);
            st.guard(
                p,
                span,
                "recursive measure nonnegative",
                Expr::Int(0).binary(Op::Le, before.clone()),
            )?;
            st.guard(
                p,
                span,
                "recursive measure decreases",
                after.binary(Op::Lt, before),
            )?;
        }
        let mut fresh = |ty: &Ty, label: &str| {
            fresh_value(self.c, ty, label, &mut |n, t| p.fresh(n, t), &mut st.facts)
        };
        let result = fresh(&b.locals[0], &format!("{name}.result"))?;
        for (i, v) in args.iter().enumerate() {
            if let Ty::Ref(t, true) = &b.locals[i + 1] {
                let post = crate::memory::fresh_referent(
                    self.c,
                    t,
                    &format!("{name}.post{i}"),
                    &mut |n, t| p.fresh(n, t),
                    &mut st.facts,
                )?;
                st.mem.write_ref(v, post)?;
            }
        }
        let post = Scope {
            now: &st.mem,
            result: Some(&result),
            ..pre
        };
        for (_, e) in post.exit()?.claims {
            st.facts.push(e)
        }
        st.mem.write(dest, result)
    }

    fn execute(
        &self,
        p: &mut Problem,
        max_steps: usize,
        mut flow: Option<&mut Flow>,
    ) -> Result<usize> {
        let induction = induction::Loop::analyze(self)?;
        if let Some(trace) = &mut flow {
            trace.paths.resize(p.goals.len(), vec![]);
        }
        let initial = State {
            iterations: BTreeMap::new(),
            mem: self.entry.clone(),
            facts: self.hypotheses.clone(),
            seen: vec![],
        };
        let mut work = vec![(0usize, initial)];
        let mut steps = 0;
        let mut returns = 0;
        let mut exit_invariant_goals = 0;
        let mut visited = std::collections::BTreeSet::new();
        while let Some((bb, mut st)) = work.pop() {
            steps += 1;
            ensure!(
                steps <= max_steps && work.len() <= max_steps,
                "path limit exceeded"
            );
            st.iterations
                .retain(|h, _| induction[h].members.contains(&bb));
            let path = flow.as_ref().map(|_| {
                let mut path = st.seen.clone();
                path.push(bb);
                path
            });
            if let Some(site) = induction.get(&bb) {
                visited.insert(bb);
                if site.cut(self, &mut st, p)? {
                    if let (Some(trace), Some(path)) = (&mut flow, path) {
                        trace.paths.resize(p.goals.len(), path);
                    }
                    continue;
                }
            }
            ensure!(
                !st.seen.contains(&bb),
                "unsupported cycle at bb{bb}, requires an inductive invariant"
            );
            st.seen.push(bb);
            let block = self.b.blocks.get(bb).context("missing block")?;
            for a in &block.assigns {
                st.assign(self.c, p, a)
                    .with_context(|| format!("bb{bb} at line {}", a.span.line))?;
            }
            let span = &block.span;
            match &block.term {
                Term::Return => {
                    let result = st.mem.read(&local(0))?;
                    let scope = Scope {
                        krate: self.c,
                        body: self.b,
                        spec: self.s,
                        args: self.entry.inputs(),
                        old: &self.entry,
                        now: &st.mem,
                        result: Some(&result),
                    };
                    let exit = scope.exit()?;
                    exit_invariant_goals += exit.invariant_goals;
                    let claims = exit.claims;
                    ensure!(!claims.is_empty(), "missing return obligations");
                    if let Some(trace) = &mut flow {
                        trace.returns.push(Return {
                            path: st.seen.clone(),
                            poststate: trace_state(&self.entry, &st.mem, p),
                            result: match &result {
                                Value::Scalar(e, _) => Some(e.clone()),
                                _ => None,
                            },
                            first_goal: p.goals.len(),
                            goal_count: claims.len(),
                        });
                    }
                    for (kind, claim) in claims {
                        st.goal(p, span, format!("bb{bb} {kind}"), claim)?;
                    }
                    returns += 1;
                }
                Term::Goto(to) => work.push((*to, st)),
                Term::Switch(o, arms, otherwise) => {
                    let (value, ty) = st.mem.operand(o)?.scalar()?;
                    ensure!(arms.len() <= max_steps, "switch limit exceeded");
                    let mut fallback = vec![];
                    for (raw, to) in arms {
                        let condition = value
                            .clone()
                            .binary(Op::Eq, switch_value(&ty, raw, self.c.pointer_width)?);
                        if condition == Expr::Bool(false) {
                            continue;
                        }
                        let mut other = st.clone();
                        other.facts.push(condition.clone());
                        work.push((*to, other));
                        fallback.push(condition.negate());
                    }
                    if !fallback.contains(&Expr::Bool(false)) {
                        st.facts.extend(fallback);
                        work.push((*otherwise, st));
                    }
                }
                Term::Assert(o, expected, why, to) => {
                    let (value, t) = st.mem.operand(o)?.scalar()?;
                    ensure!(t == Ty::Bool, "expected boolean assertion");
                    st.guard(
                        p,
                        span,
                        &format!("bb{bb} arithmetic safety: {why}"),
                        if *expected { value } else { value.negate() },
                    )?;
                    work.push((*to, st));
                }
                Term::Unreachable => {
                    st.goal(p, span, format!("bb{bb} unreachable"), Expr::Bool(false))?
                }
                Term::Call(name, _, _, None) if name == PANIC => st.goal(
                    p,
                    span,
                    format!("bb{bb} assertion or panic"),
                    Expr::Bool(false),
                )?,
                Term::Call(name, args, dest, Some(to)) => {
                    self.call(&mut st, p, span, name, args, dest)?;
                    work.push((*to, st));
                }
                Term::Call(name, ..) => bail!("unsupported diverging call {name}"),
                Term::Drop(place, to) => {
                    st.mem.retire(place)?;
                    work.push((*to, st));
                }
            }
            if let (Some(trace), Some(path)) = (&mut flow, path) {
                trace.paths.resize(p.goals.len(), path);
            }
        }
        ensure!(
            visited.len() == induction.len(),
            "unvisited loop annotations"
        );
        ensure!(returns > 0, "missing reachable return obligations");
        Ok(exit_invariant_goals)
    }
}

pub struct Generated {
    pub problem: Problem,
    pub inputs: usize,
    pub exit_invariant_goals: usize,
}

pub fn generate(
    c: &Crate,
    registry: &Registry<'_>,
    name: &str,
    max_steps: usize,
    flow: Option<&mut Flow>,
) -> Result<Generated> {
    let construction = crate::timing::start("ir_construction");
    let (b, s) = registry.get(name).context("missing selected function")?;

    let mut p = Problem::default();
    let mut facts = vec![];
    let entry = Memory::new(c, b, &mut |n, t| p.fresh(n, t), &mut facts)?;
    let scope = Scope {
        krate: c,
        body: b,
        spec: s,
        args: entry.inputs(),
        old: &entry,
        now: &entry,
        result: None,
    };
    let entry_clauses = scope.entry_clauses()?;
    // A partial precondition must not prove its own definedness. Only
    // independently total clauses and the type domain may discharge a guard.
    facts.extend(
        entry_clauses
            .iter()
            .filter(|(_, e)| e.guards.is_empty())
            .map(|(_, e)| e.value.clone()),
    );
    p.preconditions = facts.clone();
    for (kind, clause) in entry_clauses {
        if clause.guards.is_empty() {
            continue;
        }
        for claim in clause.guards {
            ensure!(p.goals.len() < 4096, "obligation limit exceeded");
            let _emission = crate::timing::start("vc_generation");
            p.goals.push(Goal {
                kind: format!("definedness: {kind}"),
                claim,
                span: b.span.clone(),
                facts: facts.clone(),
            });
        }
        p.preconditions.push(clause.value);
    }
    let mut hypotheses = p.preconditions.clone();
    for hint in &s.hints {
        for (kind, claim) in scope
            .predicate(hint)?
            .clauses(format!("proof hint ({hint})"))
        {
            ensure!(p.goals.len() < 4096, "obligation limit exceeded");
            let _emission = crate::timing::start("vc_generation");
            p.goals.push(Goal {
                kind,
                claim: claim.clone(),
                span: b.span.clone(),
                facts: hypotheses.clone(),
            });
            hypotheses.push(claim);
        }
    }
    let inputs = p.vars.len();
    drop(construction);
    let execution = crate::timing::start("symbolic_execution");
    let exit_invariant_goals = Function {
        c,
        b,
        s,
        entry,
        registry,
        hypotheses,
    }
    .execute(&mut p, max_steps, flow)?;
    drop(execution);
    p.validate()?;
    Ok(Generated {
        problem: p,
        inputs,
        exit_invariant_goals,
    })
}
