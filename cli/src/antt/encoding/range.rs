//! Generate intermediate lemmas for small signed polynomial range goals.
//! No interval estimate becomes an assumption. Each local term must check
//! before the original two inequalities can be proved.
use super::{Encoding, Expr, Goal, Integer, Op, nat, polynomial};
use std::fmt::Write;

pub(super) struct RangeProof {
    pub conclusion: String,
    pub lemmas: String,
}

// Deliberately limited to sums and differences of directly bounded inputs.
// Failure to synthesize a hint leaves the original tactic plan intact.
fn interval(e: &Expr, facts: &[&Expr]) -> Option<(i128, i128)> {
    use Expr::*;
    match e {
        Int(x) => Some((*x, *x)),
        Var(_) => {
            let mut low = None;
            let mut high = None;
            for fact in facts {
                if let Binary(Op::Le, x, y) = fact {
                    match (x.as_ref(), y.as_ref()) {
                        (Int(l), v) if v == e => low = Some(*l),
                        (v, Int(h)) if v == e => high = Some(*h),
                        _ => {}
                    }
                }
            }
            Some((low?, high?))
        }
        Binary(op @ (Op::Add | Op::Sub), x, y) => {
            let (a, b) = interval(x, facts)?;
            let (c, d) = interval(y, facts)?;
            Some(if *op == Op::Add {
                (a.checked_add(c)?, b.checked_add(d)?)
            } else {
                (a.checked_sub(d)?, b.checked_sub(c)?)
            })
        }
        _ => None,
    }
}

fn factors(e: &Expr, facts: &[&Expr], env: &Encoding<'_>) -> Option<[(String, u128); 2]> {
    let (lo, hi) = interval(e, facts)?;
    let Integer { p, n } = env.integer(e).ok()?.parts().ok()?;
    Some([(p, hi.max(0) as u128), (n, lo.min(0).unsigned_abs())])
}

type Hints = Vec<(String, u128, &'static str)>;

fn products(e: &Expr, facts: &[&Expr], env: &Encoding<'_>, hints: &mut Hints) -> Option<()> {
    if let Expr::Binary(op, x, y) = e {
        products(x, facts, env, hints)?;
        products(y, facts, env, hints)?;
        if *op == Op::Mul && polynomial(x)?.degree == 1 && polynomial(y)?.degree == 1 {
            let lhs = factors(x, facts, env)?;
            let rhs = factors(y, facts, env)?;
            let mut add = |text: String, bound, tactic| {
                if text != "0" && !hints.iter().any(|(s, _, _)| *s == text) {
                    hints.push((text, bound, tactic));
                }
            };
            for (term, limit) in lhs.iter().chain(&rhs) {
                add(term.clone(), *limit, "omega");
            }
            for (l, a) in &lhs {
                for (r, b) in &rhs {
                    add(nat(l, "*", r).ok()?, a.checked_mul(*b)?, "grind");
                }
            }
        }
    }
    (hints.len() <= 16).then_some(())
}

pub(super) fn plan(g: &Goal, facts: &[&Expr], env: &Encoding<'_>) -> Option<RangeProof> {
    let Expr::Binary(Op::And, lo, hi) = &g.claim else {
        return None;
    };
    let (Expr::Binary(Op::Le, min, x), Expr::Binary(Op::Le, y, max)) = (lo.as_ref(), hi.as_ref())
    else {
        return None;
    };
    if x != y
        || !matches!(min.as_ref(), Expr::Int(..=-1))
        || !matches!(max.as_ref(), Expr::Int(0..))
        || g.facts.contains(&g.claim)
    {
        return None;
    }
    let p = polynomial(x)?;
    if !(2..=3).contains(&p.degree) || p.terms > 16 {
        return None;
    }
    let mut hints = vec![];
    products(x, facts, env, &mut hints)?;
    if hints.is_empty() {
        return None;
    }
    let mut lemmas = String::new();
    for (i, (term, k, tactic)) in hints.into_iter().enumerate() {
        write!(lemmas, "let u{i} : {term} ≤ {k} = {tactic} in ").ok()?;
        if lemmas.len() > 8192 {
            return None;
        }
    }
    let lower = env.predicate(lo).ok()?.text();
    let upper = env.predicate(hi).ok()?.text();
    Some(RangeProof {
        conclusion: format!("({lower}) × ({upper})"),
        lemmas,
    })
}
