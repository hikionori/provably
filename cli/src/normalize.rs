//! Canonicalize total mathematical terms *after* generating every path and
//! definedness obligation. No branch, premise, goal or source label is removed.
//! In particular these rules would be invalid as rewrites of Rust expressions.
use crate::ir::{Expr, Op, Problem};
use anyhow::Result;
use std::mem;

pub fn problem(mut p: Problem) -> Result<Problem> {
    let _timer = crate::timing::start("normalization");
    // generate() already validated the input, including its depth and sorts.
    for e in p.preconditions.iter_mut().chain(
        p.goals
            .iter_mut()
            .flat_map(|g| g.facts.iter_mut().chain([&mut g.claim])),
    ) {
        *e = normalize(mem::replace(e, Expr::Bool(false)));
    }
    p.validate()?;
    Ok(p)
}

fn normalize(e: Expr) -> Expr {
    use Expr::*;
    match e {
        Not(x) => negate(normalize(*x)),
        Ite(c, a, b) => {
            let (c, a, b) = (normalize(*c), normalize(*a), normalize(*b));
            match (&a, &b) {
                _ if a == b => a,
                (Bool(true), Bool(false)) => c,
                (Bool(false), Bool(true)) => negate(c),
                _ => c.ite(a, b),
            }
        }
        Binary(op, a, b) => binary(op, normalize(*a), normalize(*b)),
        _ => e,
    }
}

fn negate(e: Expr) -> Expr {
    if let Expr::Not(x) = e { *x } else { e.negate() }
}

/// Fold only when the unbounded result is representable. Even i128::MIN/-1
/// is a well-defined mathematical expression. Leave it for the backend.
fn constant(op: Op, x: i128, y: i128) -> Option<i128> {
    match op {
        Op::Add => x.checked_add(y),
        Op::Sub => x.checked_sub(y),
        Op::NatSub if x <= y => Some(0),
        Op::NatSub => x.checked_sub(y),
        Op::Mul => x.checked_mul(y),
        Op::Div if y == 0 => Some(0),
        Op::Div => x.checked_div(y),
        Op::Rem if y == 0 => Some(x),
        Op::Rem if y == -1 => Some(0),
        Op::Rem => x.checked_rem(y),
        _ => None,
    }
}

/// When a = -b syntactically, return a test for their shared zero.
fn opposite_zero(a: &Expr, b: &Expr) -> Option<Expr> {
    use Expr::*;
    let (x, y) = match (a, b) {
        (Binary(Op::Sub, x, y), _) if **x == Int(0) && y.as_ref() == b => (x, y),
        (_, Binary(Op::Sub, x, y)) if **x == Int(0) && y.as_ref() == a => (x, y),
        (Binary(Op::Sub, x, y), Binary(Op::Sub, s, t)) if x == t && y == s => (x, y),
        _ => return None,
    };
    Some(x.as_ref().clone().binary(Op::Eq, *y.clone()))
}

/// Recognize only a literal singleton or closed nonempty integer interval.
/// This makes expanded finite quantifiers tractable without assuming a
/// bound on free variables or enumerating any unproven range.
fn interval(e: &Expr) -> Option<(usize, i128, i128)> {
    use Expr::*;
    if let Binary(Op::Eq, a, b) = e
        && let (Var(i), Int(k)) | (Int(k), Var(i)) = (a.as_ref(), b.as_ref())
    {
        return Some((*i, *k, *k));
    }
    if let Binary(Op::And, a, b) = e
        && let (Binary(Op::Le, l, x), Binary(Op::Le, y, h)) = (a.as_ref(), b.as_ref())
        && let (Int(lo), Var(i), Var(j), Int(hi)) = (l.as_ref(), x.as_ref(), y.as_ref(), h.as_ref())
        && i == j
        && lo <= hi
    {
        return Some((*i, *lo, *hi));
    }
    None
}

fn quotient_product(x: &Expr, q: &Expr, y: &Expr) -> bool {
    matches!(q, Expr::Binary(Op::Div, n, d) if n.as_ref() == x && d.as_ref() == y)
}

fn binary(op: Op, a: Expr, b: Expr) -> Expr {
    use Expr::*;
    use Op::*;
    if let (Int(x), Int(y)) = (&a, &b)
        && let Some(v) = constant(op, *x, *y)
    {
        return Int(v);
    }
    if op == Div
        && let Some(zero) = opposite_zero(&a, &b)
    {
        return zero.ite(Int(0), Int(-1));
    }
    if op == Or
        && let (Some((i, l, h)), Some((j, u, v))) = (interval(&a), interval(&b))
        && i == j
        && l <= v.saturating_add(1)
        && u <= h.saturating_add(1)
    {
        return Int(l.min(u))
            .binary(Le, Var(i))
            .binary(And, Var(i).binary(Le, Int(h.max(v))));
    }
    match (op, &a, &b) {
        (Add | Sub, _, Int(0)) | (Mul | Div, _, Int(1)) | (Rem, _, Int(0)) => a,
        (Add, Int(0), _) | (Mul, Int(1), _) => b,
        (Mul | Div | Rem, Int(0), _) | (Mul | Div, _, Int(0)) | (Rem, _, Int(-1 | 1)) => Int(0),
        (Div, _, Int(-1)) => Int(0).binary(Sub, a),
        // x - trunc(x/y)*y = rem(x,y), including y=0 in the total logic.
        (Sub, _, Binary(Mul, q, y)) if quotient_product(&a, q, y) => a.binary(Rem, *y.clone()),
        (Sub, _, Binary(Mul, y, q)) if quotient_product(&a, q, y) => a.binary(Rem, *y.clone()),
        (Sub | NatSub, _, _) if a == b => Int(0),
        (Eq | Le, _, _) if a == b => Bool(true),
        (Lt, _, _) if a == b => Bool(false),
        (Eq | And, Bool(true), _) | (Or, Bool(false), _) => b,
        (Eq | And, _, Bool(true)) | (Or, _, Bool(false)) => a,
        (Eq, Bool(false), _) => negate(b),
        (Eq, _, Bool(false)) => negate(a),
        (And, Bool(false), _) | (And, _, Bool(false)) => Bool(false),
        (Or, Bool(true), _) | (Or, _, Bool(true)) => Bool(true),
        (And | Or, _, _) if a == b => a,
        _ => a.binary(op, b),
    }
}

#[cfg(test)]
mod tests;
