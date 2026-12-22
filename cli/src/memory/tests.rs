use super::*;
use crate::{
    ir::Problem,
    mir_data::{Span, VERSION, Variant},
};

fn krate() -> Crate {
    Crate {
        source: "test.rs".into(),
        version: VERSION,
        target: "test".into(),
        host_target: false,
        linkage: Default::default(),
        name: "test".into(),
        pointer_width: 32,
        bodies: vec![],
        adts: vec![],
    }
}

fn ty() -> Ty {
    Ty::Int("u8".into())
}

fn int(n: i128) -> Value {
    Value::Scalar(Expr::Int(n), ty())
}

fn r(t: Ty, mutable: bool) -> Ty {
    Ty::Ref(Box::new(t), mutable)
}

fn p(local: usize, projection: &[Proj]) -> Place {
    Place {
        local,
        projection: projection.to_vec(),
    }
}

fn setup(k: &Crate, args: usize, locals: Vec<Ty>) -> Result<(Memory, Problem)> {
    let body = Body {
        name: "f".into(),
        docs: vec![],
        arg_names: (0..args).map(|i| format!("a{i}")).collect(),
        local_names: vec![],
        span: Span {
            file: "test.rs".into(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
        },
        args,
        locals,
        blocks: vec![],
        error: None,
    };
    let mut problem = Problem::default();
    let mut facts = vec![];
    let memory = Memory::new(
        k,
        &body,
        &mut |name, sort| problem.fresh(name, sort),
        &mut facts,
    )?;
    problem.preconditions = facts;
    Ok((memory, problem))
}

#[test]
fn reborrow_writes_reach_original_field_but_not_sibling_or_snapshot() -> Result<()> {
    let pair = Ty::Tuple(vec![ty(), ty()]);
    let k = krate();
    let (mut m, _) = setup(&k, 1, vec![Ty::Unit, r(pair, true), r(ty(), true)])?;
    let old = m.clone();
    let left = p(1, &[Proj::Deref, Proj::Field(0)]);
    assert_eq!(m.place_ty(&k, &left)?, ty());
    m.write(&p(2, &[]), m.borrow(&left, true)?)?;
    let nested = m.borrow(&p(2, &[Proj::Deref]), true)?;
    m.write_ref(&nested, int(255))?;
    assert_eq!(m.field(&k, &m.inputs()[0], "0")?, int(255));
    assert_eq!(m.field(&k, &m.inputs()[0], "1")?.expr()?, Expr::Var(1));
    assert_eq!(old.read(&left)?.expr()?, Expr::Var(0));
    assert!(m.write_ref(&nested, Value::Unit).is_err());
    Ok(())
}

#[test]
fn rebinding_a_parameter_preserves_its_original_referent() -> Result<()> {
    let (mut m, _) = setup(&krate(), 2, vec![Ty::Unit, r(ty(), true), r(ty(), true)])?;
    let first = p(1, &[Proj::Deref]);
    m.write(&first, int(2))?;
    let second = m.operand(&Operand::Move(p(2, &[])))?;
    m.write(&p(1, &[]), second)?;
    m.write(&first, int(1))?;
    assert_eq!(m.deref(&m.inputs()[0])?, int(2));
    assert_eq!(m.deref(&m.inputs()[1])?, int(1));
    assert!(m.read(&p(2, &[])).is_err());
    Ok(())
}

#[test]
fn shared_borrows_forbid_mutation_and_do_not_assume_distinct_contents() -> Result<()> {
    let (mut m, prob) = setup(&krate(), 2, vec![Ty::Unit, r(ty(), false), r(ty(), false)])?;
    let place = p(1, &[Proj::Deref]);
    let loan = m.borrow(&place, false)?;
    assert_eq!(m.deref(&loan)?, m.read(&place)?);
    assert!(m.write(&place, int(0)).is_err());
    assert!(m.write_ref(&loan, int(0)).is_err());
    assert!(m.borrow(&place, true).is_err());
    assert_eq!(
        prob.preconditions,
        vec![
            range(&ty(), 32, Expr::Var(0))?,
            range(&ty(), 32, Expr::Var(1))?
        ]
    );
    Ok(())
}

#[test]
fn a_partial_move_invalidates_only_its_source() -> Result<()> {
    let pair = Ty::Tuple(vec![ty(), ty()]);
    let (mut m, _) = setup(&krate(), 1, vec![Ty::Unit, pair])?;
    let left = p(1, &[Proj::Field(0)]);
    let right = p(1, &[Proj::Field(1)]);
    let x = m.operand(&Operand::Move(left.clone()))?;
    assert!(m.read(&left).is_err());
    assert!(m.read(&p(1, &[])).is_err());
    assert_eq!(m.operand(&Operand::Copy(right.clone()))?, m.read(&right)?);
    m.write(&left, x)?;
    assert_eq!(m.read(&p(1, &[]))?, m.inputs()[0]);
    Ok(())
}

fn choice() -> Adt {
    Adt {
        name: "Choice".into(),
        docs: vec![],
        kind: "enum".into(),
        needs_drop: false,
        discriminant_ty: Ty::Int("i8".into()),
        variants: vec![
            Variant {
                name: "A".into(),
                fields: vec![],
                discriminant: "-5".into(),
            },
            Variant {
                name: "B".into(),
                fields: vec![("0".into(), ty())],
                discriminant: "100".into(),
            },
        ],
    }
}

#[test]
fn logical_discriminants_are_independent_of_variant_indices() -> Result<()> {
    let mut k = krate();
    k.adts.push(choice());
    let t = Ty::Adt("Choice".into());
    let (mut m, prob) = setup(&k, 1, vec![t.clone(), t.clone()])?;
    let d = m.discriminant(&k, &p(1, &[]))?.expr()?;
    assert_eq!(
        prob.preconditions.last(),
        Some(
            &d.clone()
                .binary(Op::Eq, Expr::Int(-5))
                .binary(Op::Or, d.binary(Op::Eq, Expr::Int(100)))
        )
    );
    let v = Value::aggregate(&k, &t, "adt:1", vec![int(99)])?;
    m.write(&p(0, &[]), v)?;
    assert_eq!(m.discriminant(&k, &p(0, &[]))?.expr()?, Expr::Int(100));
    assert_eq!(
        m.read(&p(0, &[Proj::Downcast(1), Proj::Field(0)]))?,
        int(99)
    );
    assert!(m.read(&p(0, &[Proj::Downcast(0), Proj::Field(0)])).is_err());
    assert!(m.read(&p(0, &[Proj::Field(0)])).is_err());
    assert!(Value::aggregate(&k, &t, "adt:1", vec![]).is_err());
    assert!(Value::aggregate(&k, &t, "adt:0", vec![int(0)]).is_err());
    Ok(())
}

#[test]
fn reject_inconsistent_and_unsupported_layouts() {
    let mut k = krate();
    k.adts.push(choice());
    let t = Ty::Adt("Choice".into());
    for output in [
        Ty::Array(Box::new(ty()), 257),
        Ty::Array(Box::new(r(ty(), false)), 0),
        Ty::Tuple(vec![r(ty(), true)]),
        Ty::Unsupported("Cell".into()),
        Ty::Adt("missing".into()),
    ] {
        assert!(setup(&k, 0, vec![output]).is_err());
    }
    assert!(setup(&k, 1, vec![Ty::Unit, r(r(ty(), true), false)]).is_err());
    assert!(setup(&k, 1, vec![r(ty(), true), ty()]).is_err());
    k.adts[0].needs_drop = true;
    assert!(setup(&k, 1, vec![Ty::Unit, t.clone()]).is_err());
    k.adts[0].needs_drop = false;
    k.adts[0].variants[0].discriminant = "100".into();
    assert!(setup(&k, 1, vec![Ty::Unit, t]).is_err());
}

#[test]
fn fixed_index_loan_remembers_its_original_element() -> Result<()> {
    let array = Ty::Array(Box::new(ty()), 3);
    let size = Ty::Int("usize".into());
    let (mut m, _) = setup(&krate(), 1, vec![Ty::Unit, r(array, true), size.clone()])?;
    let i = p(2, &[]);
    m.write(&i, Value::Scalar(Expr::Int(2), size.clone()))?;
    let loan = m.borrow(&p(1, &[Proj::Deref, Proj::Index(2)]), true)?;
    m.write(&i, Value::Scalar(Expr::Int(0), size))?;
    m.write_ref(&loan, int(7))?;
    assert_eq!(m.index(&m.inputs()[0], Expr::Int(2))?, int(7));
    assert_eq!(m.index(&m.inputs()[0], Expr::Int(0))?.expr()?, Expr::Var(0));
    assert!(m.index(&m.inputs()[0], Expr::Int(3)).is_err());
    Ok(())
}

#[test]
fn constants_are_checked_at_the_actual_target_width() -> Result<()> {
    let (mut m, _) = setup(&krate(), 0, vec![Ty::Unit])?;
    let n = |n: &str| Operand::Const(n.into(), Ty::Int("usize".into()));
    assert_eq!(m.operand(&n("4294967295"))?.expr()?, Expr::Int(4294967295));
    assert!(m.operand(&n("4294967296")).is_err());
    assert!(m.operand(&n("-1")).is_err());
    assert!(m.operand(&Operand::Const("2".into(), Ty::Bool)).is_err());
    Ok(())
}

#[test]
fn symbolic_updates_have_bounded_expansion() -> Result<()> {
    let array = Ty::Array(Box::new(ty()), 16);
    let (mut m, _) = setup(
        &krate(),
        2,
        vec![Ty::Unit, r(array, true), Ty::Int("usize".into())],
    )?;
    let element = p(1, &[Proj::Deref, Proj::Index(2)]);
    for _ in 0..10 {
        let Ok(x) = m.read(&element) else {
            return Ok(());
        };
        if m.write(&element, x).is_err() {
            return Ok(());
        }
    }
    panic!("array expansion was not limited")
}

#[test]
fn retirement_consumes_only_the_current_owner() -> Result<()> {
    let boxed = Ty::Boxed(Box::new(ty()));
    let (mut m, _) = setup(&krate(), 1, vec![Ty::Unit, boxed.clone(), boxed.clone()])?;
    let source = p(1, &[]);
    let dest = p(2, &[]);
    let old = m.clone();
    let loan = m.borrow(&source, false)?;
    let owner = m.operand(&Operand::Move(source.clone()))?;
    assert!(m.retire(&source).is_err());
    assert!(m.deref(&loan).is_err());
    m.write(&dest, owner)?;
    assert!(m.retire(&p(2, &[Proj::Deref])).is_err());
    assert!(m.retire(&p(0, &[])).is_err());
    m.retire(&dest)?;
    assert!(m.read(&dest).is_err());
    assert!(m.retire(&dest).is_err());
    assert_eq!(old.read(&source)?, m.inputs()[0]);
    assert!(setup(&krate(), 1, vec![Ty::Unit, Ty::Tuple(vec![boxed])]).is_err());
    Ok(())
}

#[test]
fn product_selection_rejects_nonplain_or_moved_components() -> Result<()> {
    let mut k = krate();
    k.adts.push(choice());
    let a = Ty::Array(Box::new(Ty::Tuple(vec![ty(), Ty::Adt("Choice".into())])), 3);
    let (mut m, _) = setup(&k, 2, vec![Ty::Unit, a, Ty::Int("usize".into())])?;
    let field = p(1, &[Proj::Index(2), Proj::Field(0)]);
    assert!(m.read(&field).is_err());
    assert!(m.write(&field, int(9)).is_err());
    let partial = Value::Product(Ty::Tuple(vec![ty(), ty()]), vec![int(0), Value::Uninit]);
    assert!(select(&[partial], &Expr::Var(0)).is_err());
    Ok(())
}

#[test]
fn product_width_limits_selector_replication_before_mutation() -> Result<()> {
    let product = Ty::Tuple(vec![ty(); 8]);
    let a = Ty::Array(Box::new(product.clone()), 16);
    let index_ty = Ty::Int("usize".into());
    let (mut m, _) = setup(&krate(), 2, vec![Ty::Unit, a, index_ty.clone()])?;
    let mut index = m.read(&p(2, &[]))?.expr()?;
    for _ in 0..8 {
        index = index.clone().binary(Op::Add, index);
    }
    m.write(&p(2, &[]), Value::Scalar(index, index_ty))?;
    let before = m.read(&p(1, &[]))?;
    let item = p(1, &[Proj::Index(2)]);
    assert!(m.read(&item).is_err());
    assert!(
        m.write(&item, Value::Product(product, vec![int(1); 8]))
            .is_err()
    );
    assert_eq!(m.read(&p(1, &[]))?, before);
    Ok(())
}
