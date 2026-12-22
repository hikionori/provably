use super::*;
use Expr::*;
use Op::*;

// Independent evaluator for the small, well-sorted terms below. The test
// inputs fit in i64. A boolean is represented by 0 or 1.
fn value(e: &Expr, input: [i64; 2]) -> i64 {
    let eval = |e| value(e, input);
    match e {
        Int(n) => (*n).try_into().unwrap(),
        Bool(b) => i64::from(*b),
        Var(i) => input[*i],
        Ite(c, a, b) => {
            if eval(c) == 1 {
                eval(a)
            } else {
                eval(b)
            }
        }
        Not(c) => 1 - eval(c),
        Binary(op, a, b) => {
            let (m, n) = (eval(a), eval(b));
            match op {
                Add => m + n,
                Sub => m - n,
                NatSub => (m - n).max(0),
                Mul => m * n,
                Div => m.checked_div(n).unwrap_or(0),
                Rem => m.checked_rem(n).unwrap_or(m),
                Eq => i64::from(m == n),
                Lt => i64::from(m < n),
                Le => i64::from(m <= n),
                And => m & n,
                Or => m | n,
            }
        }
    }
}

#[test]
fn total_rules_agree_on_signed_byte_pairs() {
    let x = Var(0);
    let y = Var(1);
    let q = x.clone().binary(Div, y.clone());
    let d = x.clone().binary(Sub, y.clone());
    let test = d.clone().binary(Le, Int(1));
    let mut terms = vec![
        x.clone().binary(Sub, q.clone().binary(Mul, y.clone())),
        x.clone().binary(Sub, y.clone().binary(Mul, q.clone())),
        // Similar shapes with the wrong factor or dividend must not match.
        x.clone().binary(Sub, q.clone().binary(Mul, x.clone())),
        y.clone().binary(Sub, q.clone().binary(Mul, y.clone())),
        d.clone().binary(Div, y.clone().binary(Sub, x.clone())),
        x.clone().binary(Div, Int(0).binary(Sub, x.clone())),
        Int(0).binary(Sub, x.clone()).binary(Div, x.clone()),
        test.clone().ite(d.clone(), d.clone()),
        test.clone().ite(Bool(false), Bool(true)),
        test.clone().negate().negate(),
        test.clone().binary(Eq, test.clone()),
    ];
    for k in [-1, 0, 1] {
        for op in [Add, Sub, NatSub, Mul, Div, Rem, Eq, Le, Lt] {
            terms.push(q.clone().binary(op, Int(k)));
            terms.push(Int(k).binary(op, d.clone()));
        }
    }
    for b in [false, true] {
        for op in [Eq, Or, And] {
            terms.push(test.clone().binary(op, Bool(b)));
            terms.push(Bool(b).binary(op, test.clone()));
        }
    }
    let range = |x: Expr, l, h| {
        Int(l)
            .binary(Le, x.clone())
            .binary(And, x.binary(Le, Int(h)))
    };
    for v in [Var(0), Var(1)] {
        for k in -2..=3 {
            terms.push(range(Var(0), 0, 1).binary(Or, v.clone().binary(Eq, Int(k))));
            terms.push(range(v.clone(), k, k + 1).binary(Or, range(Var(0), 0, 1)));
        }
    }
    for term in terms {
        let after = normalize(term.clone());
        for m in -128..=127 {
            for n in -128..=127 {
                let v = [m, n];
                assert_eq!(
                    value(&term, v),
                    value(&after, v),
                    "{term:?} => {after:?} at {v:?}"
                );
            }
        }
    }
}

#[test]
fn wide_constants_do_not_wrap_and_natural_subtraction_is_distinct() {
    for expr in [
        Int(i128::MAX).binary(Add, Int(1)),
        Int(i128::MIN).binary(Sub, Int(1)),
        Int(i128::MAX).binary(NatSub, Int(-1)),
        Int(i128::MAX).binary(Mul, Int(2)),
    ] {
        assert_eq!(normalize(expr.clone()), expr);
    }
    assert_eq!(
        normalize(Int(i128::MIN).binary(Div, Int(-1))),
        Int(0).binary(Sub, Int(i128::MIN))
    );
    assert_eq!(normalize(Int(i128::MIN).binary(Rem, Int(-1))), Int(0));
    assert_eq!(normalize(Int(i128::MIN).binary(NatSub, Int(1))), Int(0));
    assert_eq!(normalize(Int(-1).binary(Sub, Int(0))), Int(-1));
    assert_eq!(normalize(Int(-1).binary(NatSub, Int(0))), Int(0));
    assert_eq!(normalize(Int(-7).binary(Div, Int(3))), Int(-2));
    assert_eq!(normalize(Int(-7).binary(Rem, Int(3))), Int(-1));
}
