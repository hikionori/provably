//! Differential tests for the arithmetic lowering itself. The tested widths
//! keep every intermediate below i128::MAX. CLI tests handle wider values.
use super::*;
use Expr::{Bool, Int, Var};

fn ty(s: &str) -> Ty {
    Ty::Int(s.into())
}

fn value(expr: &Expr, x: i128) -> i128 {
    let eval = |e: &Expr| value(e, x);
    match expr {
        Var(0) => x,
        Int(i) => *i,
        Expr::Binary(op, a, b) => match op {
            Op::Add => eval(a) + eval(b),
            Op::Sub => eval(a) - eval(b),
            Op::Mul => eval(a) * eval(b),
            Op::Div => eval(a) / eval(b),
            Op::Rem => eval(a) % eval(b),
            Op::Lt => i128::from(eval(a) < eval(b)),
            _ => panic!("unexpected operator {op:?}"),
        },
        Expr::Ite(c, a, b) => eval(if eval(c) == 1 { a } else { b }),
        _ => panic!("unexpected expression {expr:?}"),
    }
}

#[test]
fn every_byte_and_mask_matches_native_rust_in_both_operand_orders() {
    for signed in [false, true] {
        let operand = ty(if signed { "i8" } else { "u8" });
        let machine_value = |n: u8| {
            if signed {
                i128::from(n as i8)
            } else {
                i128::from(n)
            }
        };
        for m in u8::MIN..=u8::MAX {
            let mask_literal = Int(machine_value(m));
            let expressions = ["BitAnd", "BitOr", "BitXor"].map(|op| {
                let forward = mask(op, &operand, Var(0), mask_literal.clone(), 64).unwrap();
                let reverse = mask(op, &operand, mask_literal.clone(), Var(0), 64).unwrap();
                assert_eq!(forward, reverse);
                forward
            });
            for x in u8::MIN..=u8::MAX {
                let computed = expressions.each_ref().map(|e| value(e, machine_value(x)));
                let expected = if signed {
                    let (a, b) = (x as i8, m as i8);
                    [a & b, a | b, a ^ b].map(i128::from)
                } else {
                    [x & m, x | m, x ^ m].map(i128::from)
                };
                assert_eq!(computed, expected, "{operand:?} {x:#x} {m:#x}");
            }
        }
    }
}

#[test]
fn every_byte_complement_and_shift_matches_native_rust() {
    let (byte, signed, count) = (ty("u8"), ty("i8"), ty("u32"));
    for k in 0..8 {
        let shifted = |op, t| {
            let (e, guard) = shift(op, t, &count, Var(0), Int(k), 64).unwrap();
            assert_eq!(guard, Bool(true));
            e
        };
        let unsigned_ops = [
            not(&byte, Var(0), 64).unwrap(),
            shifted("Shl", &byte),
            shifted("Shr", &byte),
        ];
        let signed_ops = [
            not(&signed, Var(0), 64).unwrap(),
            shifted("Shl", &signed),
            shifted("Shr", &signed),
        ];
        for x in u8::MIN..=u8::MAX {
            let y = x as i8;
            assert_eq!(
                unsigned_ops.each_ref().map(|e| value(e, x.into())),
                [!x, x << k, x >> k].map(i128::from)
            );
            assert_eq!(
                signed_ops.each_ref().map(|e| value(e, y.into())),
                [!y, y << k, y >> k].map(i128::from)
            );
        }
    }
}

#[test]
fn negative_narrowing_matches_all_i16_to_byte_casts() {
    let unsigned = narrow(Var(0), bounds("u8", 64).unwrap());
    let signed = narrow(Var(0), bounds("i8", 64).unwrap());
    for x in i16::MIN..=i16::MAX {
        assert_eq!(value(&unsigned, x.into()), i128::from(x as u8));
        assert_eq!(value(&signed, x.into()), i128::from(x as i8));
    }
}

#[test]
fn pointer_masks_and_shifts_follow_the_selected_target() {
    for w in [16, 32, 64] {
        let top = 1i128 << (w - 1);
        let k = Int(i128::from(w - 1));
        for (t, high, max, min) in [
            (ty("usize"), top, 2 * top - 1, 0),
            (ty("isize"), -top, top - 1, -top),
        ] {
            let m = mask("BitAnd", &t, Var(0), Int(high), w).unwrap();
            let (left, safe) = shift("Shl", &t, &ty("u8"), Var(0), k.clone(), w).unwrap();
            assert_eq!(safe, Bool(true));
            assert_eq!(value(&left, max), high);
            assert_eq!(value(&m, high), high);
            assert_eq!(value(&m, 1), 0);
            let inverted = not(&t, Var(0), w).unwrap();
            assert_eq!(value(&inverted, max), min);
            assert_eq!(value(&inverted, min), max);
            let (_, unsafe_count) =
                shift("Shr", &t, &ty("usize"), Var(0), Int(w.into()), w).unwrap();
            assert_eq!(unsafe_count, Bool(false));
        }
    }
}

#[test]
fn invalid_shift_guards_and_unsupported_operations_fail_closed() {
    let byte = ty("u8");
    for op in ["Shl", "Shr"] {
        for (rhs, n) in [("i8", -1), ("i8", -128), ("u32", 8), ("u8", 255)] {
            let (_, safe) = shift(op, &byte, &ty(rhs), Var(0), Int(n), 64).unwrap();
            assert_eq!(safe, Bool(false));
        }
        assert!(shift(op, &byte, &byte, Var(0), Var(1), 64).is_err());
    }
    assert!(shift("Rot", &byte, &byte, Var(0), Int(2), 64).is_err());
    assert!(shift("Shl", &byte, &Ty::Bool, Var(0), Int(1), 64).is_err());
    assert!(not(&Ty::Bool, Var(0), 64).is_err());
    assert!(mask("Bool", &byte, Var(0), Int(3), 64).is_err());
    for op in ["BitAnd", "BitOr", "BitXor"] {
        assert!(mask(op, &byte, Var(0), Var(1), 64).is_err());
        let same = mask(op, &byte, Var(0), Var(0), 64).unwrap();
        assert_eq!(same, if op == "BitXor" { Int(0) } else { Var(0) });
    }
}
