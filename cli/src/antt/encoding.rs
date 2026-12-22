//! Total integer and boolean expressions lowered to native naturals. Only the
//! validated IR determines terms. User text is never spliced into declarations.
use crate::ir::{Expr, Goal, Op, Problem, Sort};
use anyhow::{Result, bail, ensure};
use std::fmt::Write;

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
    nonnegative: Vec<bool>,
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
    let child = |x: &Expr| selector(x, upper);
    match e {
        Expr::Ite(c, t, f) => {
            if let Expr::Binary(Op::Eq | Op::Lt | Op::Le, a, b) = c.as_ref()
                && let (Expr::Var(i), Expr::Int(_)) | (Expr::Int(_), Expr::Var(i)) =
                    (a.as_ref(), b.as_ref())
                && let Some(n) = upper[*i]
            {
                return Some((*i, n));
            }
            child(c).or_else(|| child(t)).or_else(|| child(f))
        }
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
        Expr::Binary(op, a, b) => child(a).binary(*op, child(b)),
        Expr::Ite(c, t, f) => match child(c) {
            Expr::Bool(true) => child(t),
            Expr::Bool(false) => child(f),
            condition => condition.ite(child(t), child(f)),
        },
        other => other.clone(),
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
        for k in 0..n {
            let at = env.predicate(&specialize(claim, id, k))?;
            write!(s, " × (◌≡◌ {{A = ℕ}} x{id} {k} → {})", at.text()).unwrap();
            ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
        }
        s.push('\n');
    } else {
        writeln!(s, "{}", env.predicate(claim)?.text()).unwrap();
    }
    Ok(())
}

fn declaration(
    s: &mut String,
    vars: &[(String, Sort)],
    i: usize,
    g: &Goal,
    ring: bool,
) -> Result<()> {
    let mut facts = Vec::new();
    for fact in &g.facts {
        flatten(fact, &mut facts);
    }
    // Only use a single Nat binder when 0 <= x is itself a top-level conjunct
    // among THIS goal's premises. Keep the premise in the theorem as well.
    let mut nonnegative = vec![false; vars.len()];
    for fact in &facts {
        if let Expr::Binary(Op::Le, a, b) = fact
            && let (Expr::Int(0), Expr::Var(id)) = (a.as_ref(), b.as_ref())
        {
            nonnegative[*id] = true;
        }
    }
    let env = Encoding { vars, nonnegative };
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
    let mut equality = None;
    for (j, fact) in facts.iter().enumerate() {
        let p = env.predicate(fact)?;
        if matches!(p, Proposition::Eq(..)) {
            equality.get_or_insert(j);
        }
        write!(s, "{} → ", p.text()).unwrap();
        names.push(format!("h{j}"));
        ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
    }
    conclusion(s, &env, &facts, &g.claim)?;
    write!(s, "goal{i} {} = ", names.join(" ")).unwrap();
    if ring {
        s.push_str("ring ⦃T = ℕ_setting⦄ (reify atoms) tt\n");
    } else {
        s.push_str("first_of (");
        if let Some(j) = equality {
            write!(s, "simp h{j}, ").unwrap();
        }
        s.push_str("omega, grind)\n");
    }
    ensure!(s.len() <= MAX_MODULE, "unsupported: AnTT module size limit");
    Ok(())
}

/// Restrict reflection to polynomial identities. After pair encoding even a
/// signed subtraction here contains only addition and multiplication on ℕ.
pub(super) fn nonlinear_identity(claim: &Expr) -> bool {
    fn degree(e: &Expr) -> Option<u8> {
        match e {
            Expr::Int(_) => Some(0),
            Expr::Var(_) => Some(1),
            Expr::Binary(Op::Add | Op::Sub, a, b) => Some(degree(a)?.max(degree(b)?)),
            Expr::Binary(Op::Mul, a, b) => Some(degree(a)?.saturating_add(degree(b)?)),
            _ => None,
        }
    }
    let Expr::Binary(Op::Eq, a, b) = claim else {
        return false;
    };
    matches!((degree(a), degree(b)), (Some(l), Some(r)) if l.max(r) > 1)
}

pub(super) fn module(problem: &Problem, ring: &[usize]) -> Result<String> {
    problem.validate()?;
    ensure!(
        problem.vars.len() <= 1024 && problem.goals.len() <= 4096,
        "unsupported: AnTT problem size limit"
    );
    let mut src="from Prim.Native.Nat use ℕ, ◌+◌, ◌-◌, ◌*◌, ◌/◌, ◌%◌, ◌<◌, ◌≤◌, min\nfrom std.Path use ◌≡◌\n".to_owned();
    if !ring.is_empty() {
        src.push_str("from solver.Records use ℕ_setting\nfrom solver.Ring use atoms, ring\n");
    }
    for (i, g) in problem.goals.iter().enumerate() {
        declaration(
            &mut src,
            &problem.vars,
            i,
            g,
            ring.binary_search(&i).is_ok(),
        )?;
    }
    Ok(src)
}
