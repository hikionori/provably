//! Half-open observations of represented scalar elements. Whole-sequence
//! operations use the actual length as their upper bound.
use super::*;

pub(super) fn recognizes(name: &str) -> bool {
    matches!(
        name.strip_prefix("range_").unwrap_or(name),
        "contains" | "all_equal" | "is_sorted" | "is_strictly_sorted"
    )
}

// Truncate produces min(n, k) as "if n <= k { n } else { k }".
// A concrete position i is below that end exactly when i < n and i < k.
// Fold the constant comparison once per position to avoid duplicating a
// conditional expression across every inactive cell in the proof.
fn before_end(i: usize, end: &Expr) -> Expr {
    let index = Expr::Int(i as i128);
    if let Expr::Ite(cond, yes, no) = end
        && let Expr::Binary(Op::Le, left, right) = cond.as_ref()
        && left == yes
        && right == no
        && let Expr::Int(k) = no.as_ref()
    {
        if i as i128 >= *k {
            Expr::Bool(false)
        } else {
            index.binary(Op::Lt, yes.as_ref().clone())
        }
    } else {
        index.binary(Op::Lt, end.clone())
    }
}

// Both endpoints of a candidate (a single element or an adjacent pair)
// must be active. In particular, a pair crossing either boundary is absent.
fn covers(lo: &Expr, hi: &Expr, first: usize, last: usize) -> Expr {
    let left = lo.clone().binary(Op::Le, Expr::Int(first as i128));
    let right = before_end(last, hi);
    match (left, right) {
        (Expr::Bool(false), _) | (_, Expr::Bool(false)) => Expr::Bool(false),
        (Expr::Bool(true), e) | (e, Expr::Bool(true)) => e,
        (a, b) => a.binary(Op::And, b),
    }
}

impl Sequence<'_> {
    pub(super) fn predicate(&self, method: &str, args: &[Value]) -> Result<Observation> {
        let (name, lo, hi, args, guards) = if let Some(name) = method.strip_prefix("range_") {
            let [start, end, rest @ ..] = args else {
                bail!("range_{name} requires start and end indices");
            };
            let (lo, hi) = (integer(start)?, integer(end)?);
            let mut guards = vec![
                Expr::Int(0).binary(Op::Le, lo.clone()),
                lo.clone().binary(Op::Le, hi.clone()),
                hi.clone().binary(Op::Le, self.len.clone()),
            ];
            if self.dynamic {
                guards.push(
                    hi.clone()
                        .binary(Op::Le, Expr::Int(self.elements.len() as i128)),
                );
            }
            (name, lo, hi, rest, guards)
        } else {
            (
                method,
                Expr::Int(0),
                self.len.clone(),
                args,
                vec![self.complete()],
            )
        };
        ensure!(
            (size(&lo, 0)? + size(&hi, 0)?) * self.elements.len() <= MAX_VALUE_NODES,
            "symbolic range size limit"
        );
        let result = match (name, args) {
            ("contains", [x]) => {
                let needle = fallback(x, self.item).with_context(|| {
                    format!("{method} requires integer values for integer sequences and booleans for boolean sequences")
                })?;
                self.membership(&lo, &hi, needle)?
            }
            ("all_equal", []) => self.adjacent(&lo, &hi, Op::Eq)?,
            ("is_sorted", []) => self.adjacent(&lo, &hi, Op::Le)?,
            ("is_strictly_sorted", []) => self.adjacent(&lo, &hi, Op::Lt)?,
            _ => bail!("invalid arguments for sequence predicate {method}"),
        };
        Ok((guards, boolean(result)))
    }

    fn membership(&self, lo: &Expr, hi: &Expr, needle: Expr) -> Result<Expr> {
        ensure!(
            size(&needle, 0)? * self.elements.len() <= MAX_VALUE_NODES,
            "symbolic membership size limit"
        );
        let mut terms = Vec::new();
        for (i, x) in self.elements.iter().enumerate() {
            let active = covers(lo, hi, i, i);
            if active != Expr::Bool(false) {
                let equal = x.expr()?.binary(Op::Eq, needle.clone());
                terms.push(if active == Expr::Bool(true) {
                    equal
                } else {
                    active.binary(Op::And, equal)
                });
            }
        }
        fold(terms, Op::Or, Expr::Bool(false))
    }

    fn adjacent(&self, lo: &Expr, hi: &Expr, op: Op) -> Result<Expr> {
        // Validate before enumeration, even for empty and singleton ranges.
        if op == Op::Eq {
            ensure!(
                matches!(self.item, Ty::Bool | Ty::Int(_)),
                "all_equal requires boolean or integer elements"
            );
        } else {
            ensure!(
                matches!(self.item, Ty::Int(_)),
                "ordering requires integer elements"
            );
        }
        let mut terms = Vec::new();
        for (i, pair) in self.elements.windows(2).enumerate() {
            let active = covers(lo, hi, i, i + 1);
            if active != Expr::Bool(false) {
                let claim = pair[0].expr()?.binary(op, pair[1].expr()?);
                terms.push(condition(active, claim));
            }
        }
        fold(terms, Op::And, Expr::Bool(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Literal comparisons reduce during construction. Check the remaining
    // connectives independently of both theorem provers.
    fn truth(e: &Expr) -> bool {
        match e {
            Expr::Bool(b) => *b,
            Expr::Binary(Op::And, l, r) => truth(l) && truth(r),
            Expr::Binary(Op::Or, l, r) => truth(l) || truth(r),
            _ => panic!("unexpected residual ground expression {e:?}"),
        }
    }

    #[test]
    fn all_small_windows_and_every_padding_pattern() {
        // Four cells, all ternary patterns, including every possible inactive
        // suffix and a real length one past the represented prefix.
        let ty = Ty::Int("i8".into());
        let scalar = |i| Value::Scalar(Expr::Int(i), ty.clone());
        for pattern in 0..3_i128.pow(4) {
            let xs = [0, 1, 2, 3].map(|i| pattern / 3_i128.pow(i) % 3 - 1);
            let cells = xs.map(scalar);
            for len in 0..=5 {
                let seq = Sequence {
                    item: &ty,
                    elements: &cells,
                    len: Expr::Int(len),
                    dynamic: true,
                };
                for lo in -1..=5 {
                    for hi in -1..=5 {
                        let valid = 0 <= lo && lo <= hi && hi <= len && hi <= 4;
                        let values = [scalar(lo), scalar(hi), scalar(0)];
                        for op in ["is_sorted", "is_strictly_sorted", "all_equal", "contains"] {
                            let args = if op == "contains" {
                                &values[..]
                            } else {
                                &values[..2]
                            };
                            let (guards, value) =
                                seq.predicate(&format!("range_{op}"), args).unwrap();
                            assert_eq!(guards.iter().all(truth), valid);
                            if valid {
                                let active = &xs[lo as usize..hi as usize];
                                let expected = match op {
                                    "is_sorted" => active.is_sorted(),
                                    "is_strictly_sorted" => active.windows(2).all(|p| p[0] < p[1]),
                                    "all_equal" => active.windows(2).all(|p| p[0] == p[1]),
                                    _ => active.contains(&0),
                                };
                                assert_eq!(
                                    truth(&value.expr().unwrap()),
                                    expected,
                                    "{op} {xs:?} {lo}..{hi}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clipping_requires_the_exact_minimum() {
        let n = Expr::Var(0);
        let k = Expr::Int(2);
        let le = n.clone().binary(Op::Le, k.clone());
        let min = le.clone().ite(n.clone(), k.clone());
        assert_eq!(before_end(1, &min), Expr::Int(1).binary(Op::Lt, n.clone()));
        assert_eq!(before_end(2, &min), Expr::Bool(false));
        for different in [
            le.clone().ite(Expr::Var(1), k.clone()),
            le.clone().ite(n.clone(), Expr::Int(3)),
            le.negate().ite(n, k),
        ] {
            assert_eq!(
                before_end(2, &different),
                Expr::Int(2).binary(Op::Lt, different)
            );
        }
    }
}
