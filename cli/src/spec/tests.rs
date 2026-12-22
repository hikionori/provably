use super::*;
use crate::{
    ir::{Op, Problem},
    mir_data::{Place, Proj, Span, VERSION},
};

fn byte() -> Ty {
    Ty::Int("u8".into())
}

fn body() -> (Crate, Body) {
    let k = Crate {
        version: VERSION,
        target: "test".into(),
        host_target: false,
        linkage: Default::default(),
        source: "spec.rs".into(),
        name: "test".into(),
        pointer_width: 64,
        adts: vec![],
        bodies: vec![],
    };
    let b = Body {
        name: "update".into(),
        docs: vec![
            "provably:requires(n > 0)".into(),
            "provably:ensures(result == old(*a))".into(),
        ],
        args: 2,
        arg_names: vec!["a".into(), "n".into()],
        local_names: vec![
            None,
            Some("a".into()),
            Some("n".into()),
            Some("count".into()),
        ],
        span: Span {
            file: "spec.rs".into(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
        },
        locals: vec![byte(), Ty::Ref(Box::new(byte()), true), byte(), byte()],
        blocks: vec![],
        error: None,
    };
    (k, b)
}

fn initial(k: &Crate, b: &Body) -> Result<Memory> {
    let mut p = Problem::default();
    Memory::new(k, b, &mut |n, t| p.fresh(n, t), &mut vec![])
}

#[test]
fn loop_bindings_distinguish_current_state_from_entry_and_result() -> Result<()> {
    let (k, b) = body();
    let spec = Specification::extract(&k, &b)?;
    let old = initial(&k, &b)?;
    let mut now = old.clone();
    for (local, n) in [(1, 10), (2, 11), (3, 12)] {
        let projection = if local == 1 {
            vec![Proj::Deref]
        } else {
            vec![]
        };
        now.write(
            &Place { local, projection },
            Value::Scalar(Expr::Int(n), byte()),
        )?;
    }
    let result = Value::Scalar(Expr::Int(15), byte());
    let scope = Scope {
        krate: &k,
        body: &b,
        spec: &spec,
        args: old.inputs(),
        old: &old,
        now: &now,
        result: Some(&result),
    };
    assert_eq!(scope.loop_expr("*a")?.value, Expr::Int(10));
    assert_eq!(scope.loop_expr("n")?.value, Expr::Int(11));
    assert_eq!(scope.loop_expr("count")?.value, Expr::Int(12));
    assert_eq!(scope.loop_expr("old(*a)")?.value, Expr::Var(0));
    assert_eq!(scope.loop_expr("old(n)")?.value, Expr::Var(1));
    assert_eq!(
        scope.predicate("n == 11")?.value,
        Expr::Var(1).binary(Op::Eq, Expr::Int(11))
    );
    assert!(scope.loop_expr("old(count)").is_err());
    assert!(scope.loop_expr("result").is_err());
    assert!(scope.predicate("count == 12").is_err());
    assert_eq!(scope.measure("n")?.value, Expr::Var(1));
    assert_eq!(scope.measure("*a")?.value, Expr::Var(0));
    for invalid in ["result", "true", "n > 0", "old(n)", "count"] {
        assert!(scope.measure(invalid).is_err(), "accepted {invalid}");
    }
    Ok(())
}

#[test]
fn missing_loop_local_must_not_fall_back_to_an_argument() -> Result<()> {
    let (k, mut b) = body();
    b.local_names[2] = None;
    let spec = Specification::extract(&k, &b)?;
    let m = initial(&k, &b)?;
    let scope = Scope {
        krate: &k,
        body: &b,
        spec: &spec,
        args: m.inputs(),
        old: &m,
        now: &m,
        result: None,
    };
    assert!(scope.loop_expr("n").is_err());
    assert_eq!(scope.loop_expr("old(n)")?.value, Expr::Var(1));
    assert!(scope.predicate("old(n) == n").is_err());
    Ok(())
}

#[test]
fn reject_ill_typed_or_qualified_expressions_even_in_dead_clauses() -> Result<()> {
    let (k, b) = body();
    let spec = Specification::extract(&k, &b)?;
    let m = initial(&k, &b)?;
    let result = Value::Scalar(Expr::Int(1), byte());
    let scope = Scope {
        krate: &k,
        body: &b,
        spec: &spec,
        args: m.inputs(),
        old: &m,
        now: &m,
        result: Some(&result),
    };
    for invalid in [
        "!!1 == 1",
        "!n == n",
        "1 || true",
        "false && n",
        "true == 1",
        "true + false == 1",
        "-true < 0",
        "n % true == 0",
        "true < false",
        "1",
        "n & 1 == 1",
        "implies(false, 7)",
        "nat_sub(true, true) == 0",
        "math_sub(0, true) < 1",
        "*n == n",
        "old(result) == 1",
        "old(old(n)) == n",
        "n::<u8> == 1",
        "::n == 1",
        "u8::<bool>::MAX > 0",
        "old::<u8>(n) == 1",
        "forall(0,1,|mut i| i == 0)",
        "forall(0,1,|i| i)",
        "exists(0,65,|i| i > n)",
        "exists(0,1,|i| exists(0,1,|i| i == i))",
        "forall(0,8,|i| exists(0,9,|j| j > i))",
        "exists(0,1,|i| forall(1,1,|j| j == i))",
        "exists(0,1,|i| forall(0,1,|j| i == true))",
        "exists(0,1,|i| i == 0) && i == 0",
        "n == 1u8",
    ] {
        assert!(scope.predicate(invalid).is_err(), "accepted {invalid}");
    }
    for valid in [
        "!!true",
        "n != 1 || result == old(*a)",
        "implies(n > 1, n <= u8::MAX)",
        "forall(0, 4, |i| i <= 3)",
        "exists(0, 1, |i| i == 0)",
        "forall(0, 8, |i| exists(0, 8, |j| j == i))",
        "exists(0, 4, |i| forall(0, 4, |j| exists(0, 4, |k| i + j == k)))",
        "nat_sub(0,1) == 0",
        "math_sub(0,1) == -1",
    ] {
        scope.predicate(valid).with_context(|| valid)?;
    }
    Ok(())
}

#[test]
fn annotations_used_by_induction_and_trust_are_serialized() -> Result<()> {
    let (k, mut b) = body();
    b.docs.extend([
        "provably:decreases(n)".into(),
        "provably:loop_invariant(n > 0)".into(),
        "provably:assumes(n < 100)".into(),
    ]);
    let spec = Specification::extract(&k, &b)?;
    let json = serde_json::to_value(&spec)?;
    assert_eq!(json["decreases"][0], "n");
    assert_eq!(json["loop_invariants"][0], "n > 0");
    assert_eq!(json["assumes"][0], "n < 100");
    assert_eq!(json["signed"], false);
    Ok(())
}
