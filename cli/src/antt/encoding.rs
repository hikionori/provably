//! Total integer and boolean expressions lowered to native naturals. Only the
//! validated IR determines terms. User text is never spliced into declarations.
use super::{Plan, Reflection};
use crate::ir::{Expr, Goal, Op, Problem, Sort};
use anyhow::{Result, bail, ensure};
use std::fmt::Write;
mod range;

const MAX_MODULE: usize = 4 * 1024 * 1024;
const MAX_TERM: usize = 64 * 1024;

fn nat(a: &str, op: &str, b: &str) -> Result<String> {
    // In Prim.Native.Nat, n / 0 = 0 and n % 0 = n. Only fold genuine identities.
    Ok(match (a, op, b) {
        ("0", "+", _) | ("1", "*", _) => b.to_owned(),
        (_, "+" | "-" | "%", "0") | (_, "*" | "/", "1") => a.to_owned(),
        ("0", "-" | "*" | "/" | "%", _) | (_, "*" | "/", "0") => "0".into(),
        _ => {
            ensure!(
                a.len() + b.len() + 7 <= MAX_TERM,
                "unsupported: AnTT term expansion limit"
            );
            if op == "min" {
                format!("(min {a} {b})")
            } else {
                format!("({a} {op} {b})")
            }
        }
    })
}

/// An arbitrary integer represented by p - n, with no ordering assumption on p,n.
struct Integer {
    p: String,
    n: String,
}

impl Integer {
    fn positive(p: String) -> Self {
        Self { p, n: "0".into() }
    }

    fn plus(&self, other: &Self) -> Result<Self> {
        Ok(Self {
            p: nat(&self.p, "+", &other.p)?,
            n: nat(&self.n, "+", &other.n)?,
        })
    }

    fn flip(self) -> Self {
        Self {
            p: self.n,
            n: self.p,
        }
    }

    /// At most one component is nonzero. Its magnitude is the absolute value.
    fn parts(&self) -> Result<Self> {
        Ok(Self {
            p: nat(&self.p, "-", &self.n)?,
            n: nat(&self.n, "-", &self.p)?,
        })
    }

    fn arithmetic(self, op: Op, rhs: Self) -> Result<Self> {
        match op {
            Op::Add => self.plus(&rhs),
            Op::Sub => self.plus(&rhs.flip()),
            Op::NatSub => {
                let diff = self.plus(&rhs.flip())?;
                Ok(Self::positive(nat(&diff.p, "-", &diff.n)?))
            }
            Op::Mul | Op::Div => {
                // For division, normalize first. Quotients with an absent sign
                // component vanish, leaving truncation toward zero.
                let (a, b, symbol) = if op == Op::Div {
                    (self.parts()?, rhs.parts()?, "/")
                } else {
                    (self, rhs, "*")
                };
                Ok(Self {
                    p: nat(&nat(&a.p, symbol, &b.p)?, "+", &nat(&a.n, symbol, &b.n)?)?,
                    n: nat(&nat(&a.p, symbol, &b.n)?, "+", &nat(&a.n, symbol, &b.p)?)?,
                })
            }
            Op::Rem => {
                let (a, b) = (self.parts()?, rhs.parts()?);
                let divisor = nat(&b.p, "+", &b.n)?;
                Ok(Self {
                    p: nat(&a.p, "%", &divisor)?,
                    n: nat(&a.n, "%", &divisor)?,
                })
            }
            _ => bail!("unsupported: non-integer AnTT operation"),
        }
    }
}

enum Proposition {
    Eq(String, String),
    Le(String, String),
    Lt(String, String),
}

impl Proposition {
    fn text(&self) -> String {
        match self {
            // The explicit carrier also handles equations between two numerals.
            Self::Eq(a, b) => format!("◌≡◌ {{A = ℕ}} {a} {b}"),
            Self::Le(a, b) => format!("{a} ≤ {b}"),
            Self::Lt(a, b) => format!("{a} < {b}"),
        }
    }

    /// Zero exactly when this proposition is true. Addition implements
    /// conjunction and minimum implements disjunction on these distances.
    fn distance(&self) -> Result<String> {
        match self {
            Self::Eq(a, b) => nat(&nat(a, "-", b)?, "+", &nat(b, "-", a)?),
            Self::Le(a, b) => nat(a, "-", b),
            Self::Lt(a, b) => nat(&nat(a, "+", "1")?, "-", b),
        }
    }

    fn indicator(&self) -> Result<String> {
        nat("1", "-", &self.distance()?)
    }

    fn negate(self) -> Result<Self> {
        Ok(match self {
            Self::Le(a, b) => Self::Lt(b, a),
            Self::Lt(a, b) => Self::Le(b, a),
            Self::Eq(..) => Self::Lt("0".into(), self.distance()?),
        })
    }
}

fn flatten<'a>(expr: &'a Expr, facts: &mut Vec<&'a Expr>) {
    if let Expr::Binary(Op::And, a, b) = expr {
        flatten(a, facts);
        flatten(b, facts);
    } else {
        facts.push(expr);
    }
}

struct Encoding<'a> {
    vars: &'a [(String, Sort)],
    nonnegative: &'a [bool],
    canonical: bool,
}

impl Encoding<'_> {
    fn integer(&self, e: &Expr) -> Result<Integer> {
        Ok(match e {
            Expr::Var(i) if self.nonnegative[*i] => Integer::positive(format!("x{i}")),
            Expr::Var(i) => Integer {
                p: format!("x{i}"),
                n: format!("n{i}"),
            },
            Expr::Int(x) if *x < 0 => Integer::positive(x.unsigned_abs().to_string()).flip(),
            Expr::Int(x) => Integer::positive(x.to_string()),
            Expr::Binary(Op::Mul, a, b) if self.canonical => {
                let factor = |v: &Expr| -> Result<Integer> {
                    let x = self.integer(v)?;
                    if polynomial(v).is_some_and(|p| p.degree == 1) {
                        x.parts()
                    } else {
                        Ok(x)
                    }
                };
                factor(a)?.arithmetic(Op::Mul, factor(b)?)?
            }
            Expr::Binary(op, a, b) => self.integer(a)?.arithmetic(*op, self.integer(b)?)?,
            Expr::Ite(c, t, f) => {
                let condition = self.predicate(c)?.indicator()?;
                let select = |yes: &str, no: &str| {
                    nat(
                        &nat(&condition, "*", yes)?,
                        "+",
                        &nat(&nat("1", "-", &condition)?, "*", no)?,
                    )
                };
                let (a, b) = (self.integer(t)?, self.integer(f)?);
                Integer {
                    p: select(&a.p, &b.p)?,
                    n: select(&a.n, &b.n)?,
                }
            }
            _ => bail!("unsupported: expected integer for AnTT"),
        })
    }

    fn predicate(&self, e: &Expr) -> Result<Proposition> {
        use Proposition::*;
        Ok(match e {
            // All naturals are allowed. Zero denotes false and positive values true.
            Expr::Var(i) => Lt("0".into(), format!("x{i}")),
            Expr::Bool(b) => Le("1".into(), u8::from(*b).to_string()),
            Expr::Not(x) => self.predicate(x)?.negate()?,
            Expr::Binary(op @ (Op::And | Op::Or), a, b) => {
                let (x, y) = (
                    self.predicate(a)?.distance()?,
                    self.predicate(b)?.distance()?,
                );
                Le(
                    nat(&x, if *op == Op::And { "+" } else { "min" }, &y)?,
                    "0".into(),
                )
            }
            Expr::Binary(Op::Eq, a, b) if a.sort(self.vars)? == Sort::Bool => Eq(
                self.predicate(a)?.indicator()?,
                self.predicate(b)?.indicator()?,
            ),
            Expr::Binary(op, a, b) => {
                let (x, y) = (self.integer(a)?, self.integer(b)?);
                let (l, r) = (nat(&x.p, "+", &y.n)?, nat(&y.p, "+", &x.n)?);
                match op {
                    Op::Eq => Eq(l, r),
                    Op::Le => Le(l, r),
                    Op::Lt => Lt(l, r),
                    _ => bail!("unsupported: expected AnTT comparison"),
                }
            }
            Expr::Ite(c, t, f) => {
                let test = self.predicate(c)?;
                let yes = nat(&test.distance()?, "+", &self.predicate(t)?.distance()?)?;
                let no = nat(
                    &test.negate()?.distance()?,
                    "+",
                    &self.predicate(f)?.distance()?,
                )?;
                Le(nat(&yes, "min", &no)?, "0".into())
            }
            _ => bail!("unsupported: expected boolean for AnTT"),
        })
    }
}

// A selector in a small proven range can be analyzed exhaustively. This
// avoids products of an arbitrary value and a nested symbolic branch flag.
// Only consider top-level premises of this goal and keep the bounds in the
// conclusion as independent obligations. No range is guessed or truncated.
fn selector(e: &Expr, upper: &[Option<i128>]) -> Option<(usize, i128)> {
    fn guard(c: &Expr, upper: &[Option<i128>]) -> Option<(usize, i128)> {
        match c {
            Expr::Binary(Op::Eq | Op::Lt | Op::Le, a, b) => match (a.as_ref(), b.as_ref()) {
                (Expr::Var(i), Expr::Int(_)) | (Expr::Int(_), Expr::Var(i)) => {
                    upper[*i].map(|n| (*i, n))
                }
                _ => None,
            },
            Expr::Binary(Op::And | Op::Or, a, b) => guard(a, upper).or_else(|| guard(b, upper)),
            Expr::Not(x) => guard(x, upper),
            _ => None,
        }
    }
    let child = |x: &Expr| selector(x, upper);
    match e {
        Expr::Ite(c, t, f) => guard(c, upper)
            .or_else(|| child(c))
            .or_else(|| child(t))
            .or_else(|| child(f)),
        Expr::Not(a) => child(a),
        Expr::Binary(_, a, b) => child(a).or_else(|| child(b)),
        _ => None,
    }
}

fn specialize(e: &Expr, id: usize, value: i128) -> Expr {
    let child = |x: &Expr| specialize(x, id, value);
    match e {
        Expr::Var(i) if *i == id => Expr::Int(value),
        Expr::Not(a) => child(a).negate(),
        Expr::Binary(op @ (Op::And | Op::Or), a, b) => match (child(a), child(b)) {
            (Expr::Bool(x), Expr::Bool(y)) => {
                Expr::Bool(if *op == Op::And { x && y } else { x || y })
            }
            (x, y) => x.binary(*op, y),
        },
        Expr::Binary(op, a, b) => child(a).binary(*op, child(b)),
        Expr::Ite(c, t, f) => match child(c) {
            Expr::Bool(true) => child(t),
            Expr::Bool(false) => child(f),
            condition => condition.ite(child(t), child(f)),
        },
        other => other.clone(),
    }
}

// A nested choice can otherwise turn linear arithmetic into nonlinear
// products of selectors. Select the innermost test in a guard first, then
// specialize all occurrences of that exact test (e.g. a cast's remainder).
fn first_test(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Ite(c, ..) => Some(first_test(c).unwrap_or(c)),
        Expr::Not(x) => first_test(x),
        Expr::Binary(_, x, y) => first_test(x).or_else(|| first_test(y)),
        _ => None,
    }
}

// A nested constant lookup already has a dedicated finite selector rule.
// Without a proved selector range leave its compact indicator form in
// place. Splitting the lookup here can multiply an unrelated decision tree.
fn constant_lookup(e: &Expr) -> bool {
    fn table(e: &Expr) -> bool {
        match e {
            Expr::Int(_) | Expr::Bool(_) => true,
            Expr::Ite(_, t, f) => table(t) && table(f),
            _ => false,
        }
    }
    matches!(e, Expr::Ite(_, t, f) if
        (matches!(t.as_ref(), Expr::Ite(..)) || matches!(f.as_ref(), Expr::Ite(..))) && table(e))
}

fn decide(e: &Expr, test: &Expr, yes: bool) -> Expr {
    let child = |e| decide(e, test, yes);
    match e {
        Expr::Ite(c, t, f) if c.as_ref() == test => child(if yes { t } else { f }),
        Expr::Ite(c, t, f) => child(c).ite(child(t), child(f)),
        Expr::Not(x) => child(x).negate(),
        Expr::Binary(op, x, y) => child(x).binary(*op, child(y)),
        _ => e.clone(),
    }
}

enum Cases {
    Leaf(Expr),
    Split(Expr, Box<Cases>, Box<Cases>),
}

impl Cases {
    fn plan(e: Expr, splits: &mut u8) -> Option<Self> {
        let Some(test) = first_test(&e) else {
            return Some(Self::Leaf(e));
        };
        *splits = splits.checked_sub(1)?;
        let yes = Self::plan(decide(&e, test, true), splits)?;
        let no = Self::plan(decide(&e, test, false), splits)?;
        Some(Self::Split(test.clone(), Box::new(yes), Box::new(no)))
    }

    fn render(&self, s: &mut String, env: &Encoding<'_>) -> Result<()> {
        match self {
            Self::Leaf(e) => s.push_str(&env.predicate(e)?.text()),
            Self::Split(c, t, f) => {
                let test = env.predicate(c)?;
                let branch = |s: &mut String, guard: &str, v: &Self| -> Result<()> {
                    write!(s, "({guard} → ").unwrap();
                    if matches!(v, Self::Split(..)) {
                        s.push('(');
                        v.render(s, env)?;
                        s.push(')');
                    } else {
                        v.render(s, env)?;
                    }
                    s.push(')');
                    Ok(())
                };
                branch(s, &test.text(), t)?;
                s.push_str(" × ");
                branch(s, &test.negate()?.text(), f)?;
            }
        }
        ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
        Ok(())
    }
}

fn conclusion(s: &mut String, env: &Encoding<'_>, facts: &[&Expr], claim: &Expr) -> Result<()> {
    let mut upper = vec![None; env.vars.len()];
    for fact in facts {
        if let Expr::Binary(Op::Lt, a, b) = fact
            && let (Expr::Var(i), Expr::Int(n @ 1..=16)) = (a.as_ref(), b.as_ref())
            && env.nonnegative[*i]
        {
            upper[*i] = Some(*n);
        }
    }
    if let Some((id, n)) = selector(claim, &upper) {
        write!(s, "(0 ≤ x{id}) × (x{id} < {n})").unwrap();
        // Keep the same limit for two independent dimensions. If a second
        // bound is absent or too large, its variable stays fully symbolic.
        upper[id] = None;
        let second = selector(claim, &upper).filter(|(_, m)| n * m <= 16);
        if let Some((j, m)) = second {
            write!(s, " × (0 ≤ x{j}) × (x{j} < {m})").unwrap();
        }
        for k in 0..n {
            let row = specialize(claim, id, k);
            if let Some((j, m)) = second {
                for l in 0..m {
                    let at = env.predicate(&specialize(&row, j, l))?;
                    write!(
                        s,
                        " × (◌≡◌ {{A = ℕ}} x{id} {k} → ◌≡◌ {{A = ℕ}} x{j} {l} → {})",
                        at.text()
                    )
                    .unwrap();
                    ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
                }
            } else {
                let at = env.predicate(&row)?;
                write!(s, " × (◌≡◌ {{A = ℕ}} x{id} {k} → {})", at.text()).unwrap();
            }
            ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
        }
        s.push('\n');
    } else if let Expr::Binary(Op::Eq | Op::Lt | Op::Le, a, b) = claim
        && !constant_lookup(a) && !constant_lookup(b)
        && first_test(claim).is_some()
        // Seven binary splits permit at most eight leaves in total.
        && let Some(cases) = Cases::plan(claim.clone(), &mut 7)
    {
        cases.render(s, env)?;
        s.push('\n');
    } else {
        writeln!(s, "{}", env.predicate(claim)?.text()).unwrap();
    }
    Ok(())
}

fn premises(g: &Goal) -> Vec<&Expr> {
    let mut facts = vec![];
    for fact in &g.facts {
        flatten(fact, &mut facts);
    }
    facts
}

pub(super) fn candidates(g: &Goal) -> Vec<String> {
    let mut alternatives = Vec::new();
    if let Some(j) = premises(g)
        .iter()
        .position(|f| matches!(f, Expr::Binary(Op::Eq, ..)))
    {
        alternatives.push(format!("simp h{j}"));
    }
    alternatives.extend(["omega".to_owned(), "grind".to_owned()]);
    alternatives
}

fn nonnegative(vars: &[(String, Sort)], facts: &[&Expr]) -> Vec<bool> {
    // Only use a single Nat binder when 0 <= x is itself a top-level conjunct
    // among THIS goal's premises. Keep the premise in the theorem as well.
    let mut nonnegative = vec![false; vars.len()];
    for fact in facts {
        if let Expr::Binary(Op::Le, a, b) = fact
            && let (Expr::Int(0), Expr::Var(id)) = (a.as_ref(), b.as_ref())
        {
            nonnegative[*id] = true;
        }
    }
    nonnegative
}

pub(super) fn local_lemmas(vars: &[(String, Sort)], g: &Goal) -> Option<String> {
    let facts = premises(g);
    let env = Encoding {
        vars,
        nonnegative: &nonnegative(vars, &facts),
        canonical: true,
    };
    range::plan(g, &facts, &env).map(|p| p.lemmas)
}

fn declaration(
    s: &mut String,
    vars: &[(String, Sort)],
    i: usize,
    g: &Goal,
    tactic: Option<Reflection>,
) -> Result<()> {
    let facts = premises(g);
    let env = Encoding {
        vars,
        nonnegative: &nonnegative(vars, &facts),
        canonical: false,
    };
    let mut names = Vec::new();
    for (j, (_, sort)) in vars.iter().enumerate() {
        names.push(format!("x{j}"));
        if *sort == Sort::Int && !env.nonnegative[j] {
            names.push(format!("n{j}"));
        }
    }
    write!(s, "\ngoal{i} : ").unwrap();
    if !names.is_empty() {
        write!(s, "({} : ℕ) → ", names.join(" ")).unwrap();
    }
    for (j, fact) in facts.iter().enumerate() {
        let p = env.predicate(fact)?;
        write!(s, "{} → ", p.text()).unwrap();
        names.push(format!("h{j}"));
        ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
    }
    let range = range::plan(
        g,
        &facts,
        &Encoding {
            canonical: true,
            ..env
        },
    );
    if let Some(proof) = &range {
        writeln!(s, "{}", proof.conclusion).unwrap();
    } else {
        conclusion(s, &env, &facts, &g.claim)?;
    }
    write!(s, "goal{i} {} =", names.join(" ")).unwrap();
    match tactic {
        None => {
            let prefix = range.map(|proof| proof.lemmas).unwrap_or_default();
            writeln!(s, " {prefix}first_of ({})", candidates(g).join(", ")).unwrap()
        }
        Some(Reflection::Ring) => s.push_str(" ring ⦃T = ℕ_setting⦄ (reify atoms) tt\n"),
        Some(order) => {
            s.push('\n');
            s.push_str(include_str!("order.antt.inc"));
            write!(s, "    {} (over L", order.name()).unwrap();
            for j in 0..facts.len() {
                write!(s, " & h{j}").unwrap();
            }
            s.push_str(") (reify atoms) found tt\n");
        }
    }
    ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
    Ok(())
}

/// Classify only syntactic polynomials. Signed subtraction is safe here
/// because cross-addition in the encoding eliminates every such subtraction.
struct Polynomial {
    degree: u8,
    // Estimate before collecting like terms, saturated above omega's cutoff.
    terms: u8,
}

fn polynomial(e: &Expr) -> Option<Polynomial> {
    match e {
        Expr::Int(_) => Some(Polynomial {
            degree: 0,
            terms: 1,
        }),
        Expr::Var(_) => Some(Polynomial {
            degree: 1,
            terms: 1,
        }),
        Expr::Binary(op @ (Op::Add | Op::Sub | Op::Mul), a, b) => {
            let (a, b) = (polynomial(a)?, polynomial(b)?);
            Some(if *op == Op::Mul {
                Polynomial {
                    degree: a.degree.saturating_add(b.degree),
                    terms: a.terms.saturating_mul(b.terms),
                }
            } else {
                Polynomial {
                    degree: a.degree.max(b.degree),
                    terms: a.terms.saturating_add(b.terms),
                }
            })
        }
        _ => None,
    }
}

/// Only retry classes where the checked solver library has improved on
/// native tactics. Reject a large hypothesis set before building products.
pub(super) fn fallback(goal: &Goal) -> Option<Reflection> {
    let Expr::Binary(op @ (Op::Eq | Op::Le | Op::Lt), a, b) = &goal.claim else {
        return None;
    };
    let (left, right) = (polynomial(a)?, polynomial(b)?);
    if *op == Op::Eq {
        return (left.degree.max(right.degree) > 1).then_some(Reflection::Ring);
    }
    if left.degree != right.degree || left.degree < 2 {
        return None;
    }
    let facts = premises(goal);
    if facts.len() > 16 {
        return None;
    }
    let mut relation = false;
    for f in facts {
        let Expr::Binary(Op::Lt | Op::Le, a, b) = f else {
            return None;
        };
        let (l, r) = (polynomial(a)?.degree, polynomial(b)?.degree);
        relation |= l > 0 && r > 0;
    }
    match left.degree {
        2 if relation => Some(Reflection::Nlinarith),
        _ if left.terms.max(right.terms) > 64 => Some(Reflection::Linarith),
        _ => None,
    }
}

pub(super) fn module(problem: &Problem, plan: &Plan) -> Result<String> {
    Ok(encode(&[problem], plan)?.source)
}

pub(super) struct Encoded {
    pub source: String,
    // Every generated theorem has exactly one original (problem, goal) pair.
    pub owners: Vec<(usize, usize)>,
}

pub(super) fn encode(problems: &[&Problem], plan: &Plan) -> Result<Encoded> {
    let _timer = crate::timing::start("antt_encoding");
    ensure!(!problems.is_empty(), "missing AnTT problems");
    ensure!(
        problems.len() == 1 || plan.tactic.is_none(),
        "reflection must be scoped to an individual problem"
    );
    let mut src="from Prim.Native.Nat use ℕ, ◌+◌, ◌-◌, ◌*◌, ◌/◌, ◌%◌, ◌<◌, ◌≤◌, min\nfrom std.Path use ◌≡◌\n".to_owned();
    if plan.ordered() {
        src.push_str(
            "use reals.Rational.Rat\nuse reals.Rational.RatLaws\n\
            from solver_examples.Rational use ℚ_ring\nfrom solver.Ordered use Ordered\n\
            from solver.Ring use atoms\n\
            from solver.Linarith use Linear, of_ring, linarith, nlinarith, over, found, ◌&◌\n",
        );
    } else if plan.tactic == Some(Reflection::Ring) {
        src.push_str("from solver.Records use ℕ_setting\nfrom solver.Ring use atoms, ring\n");
    }
    let mut owners = Vec::new();
    for (id, problem) in problems.iter().enumerate() {
        problem.validate()?;
        ensure!(
            problem.vars.len() <= 1024 && problem.goals.len() <= 4096 - owners.len(),
            "unsupported: AnTT problem size limit"
        );
        for (local, g) in problem.goals.iter().enumerate() {
            let i = owners.len();
            declaration(&mut src, &problem.vars, i, g, plan.for_goal(i))?;
            owners.push((id, local));
        }
    }
    Ok(Encoded {
        source: src,
        owners,
    })
}
