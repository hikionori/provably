//! Pure results and poststates for nonallocating collection updates.
//! The sidecar emits the actual write as a dereference assignment, making
//! effects visible to both borrow tracking and loop analysis.
use super::{adt, boolean, map_value, member, select};
use crate::{
    ir::{Expr, Op},
    memory::{Memory, Value},
    mir_data::{Crate, Op as Operand, Ty},
};
use anyhow::{Context, Result, bail, ensure};

fn option(c: &Crate, ty: &Ty, present: Expr, value: Value) -> Result<Value> {
    let Ty::Adt(name) = ty else {
        bail!("expected Option result")
    };
    let shape = adt(c, name)?;
    ensure!(
        name.starts_with("core::option::Option<")
            && shape.kind == "enum"
            && shape.variants.len() == 2,
        "expected compiler Option layout"
    );
    let index = |key: &str| {
        shape
            .variants
            .iter()
            .position(|v| v.name == key)
            .context("missing Option variant")
    };
    let some = index("Some")?;
    let none = index("None")?;
    let [(_, item)] = shape.variants[some].fields.as_slice() else {
        bail!("malformed Option payload")
    };
    ensure!(
        shape.variants[none].fields.is_empty() && *item == value.owned_ty()?,
        "Option payload mismatch"
    );
    let tag = present.ite(
        Expr::decimal(&shape.variants[some].discriminant)?,
        Expr::decimal(&shape.variants[none].discriminant)?,
    );
    let mut variants = vec![vec![], vec![]];
    variants[some].push(value);
    Ok(Value::Enum(ty.clone(), tag, variants))
}

pub fn model_typed(
    c: &Crate,
    mem: &mut Memory,
    dest: &Ty,
    kind: &str,
    operands: &[Operand],
    guards: &mut Vec<(String, Expr)>,
) -> Result<Value> {
    if !matches!(
        kind,
        "take_last" | "take_key" | "cleared" | "truncated" | "popped" | "removed" | "finish_mut"
    ) {
        return super::model(c, mem, kind, operands, guards);
    }
    let args = operands
        .iter()
        .map(|op| mem.operand(op))
        .collect::<Result<Vec<_>>>()?;
    let [loan @ Value::Ref(_, true), rest @ ..] = args.as_slice() else {
        bail!("expected mutable collection loan")
    };
    let Value::Product(ty, mut cells) = mem.deref(loan)? else {
        bail!("expected a collection")
    };
    if kind == "finish_mut" {
        ensure!(
            matches!(operands.first(), Some(Operand::Move(_))),
            "expected consumed collection loan"
        );
        return match rest {
            [] if dest == &Ty::Unit => Ok(Value::Unit),
            [v] if v.owned_ty()? == *dest => Ok(v.clone()),
            _ => bail!("invalid collection return"),
        };
    }
    match &ty {
        Ty::Sequence(item, name) => {
            let (len, items) = cells.split_first_mut().context("missing sequence length")?;
            let n = len.expr()?;
            let new_length = match (kind, name.as_str(), rest) {
                ("cleared", "vec" | "string", []) => Expr::Int(0),
                ("truncated", "vec", [limit]) => {
                    let (bound, t) = limit.scalar()?;
                    ensure!(
                        t == Ty::Int("usize".into()),
                        "expected usize truncation limit"
                    );
                    n.clone().binary(Op::Le, bound.clone()).ite(n, bound)
                }
                ("popped", "vec", []) => n.binary(Op::NatSub, Expr::Int(1)),
                ("take_last", "vec", []) => {
                    guards.push((
                        "pop outside modeled sequence prefix".into(),
                        n.clone().binary(Op::Le, Expr::Int(items.len() as i128)),
                    ));
                    let present = Expr::Int(0).binary(Op::Lt, n.clone());
                    let last = select(items, &n.binary(Op::NatSub, Expr::Int(1)))?;
                    ensure!(last.owned_ty()? == **item, "invalid vector element type");
                    return option(c, dest, present, last);
                }
                _ => bail!("unsupported sequence update"),
            };
            *len = Value::Scalar(new_length, Ty::Int("usize".into()));
        }
        Ty::BoolMap(item, name) => {
            ensure!(
                matches!((name.as_str(), cells.len()), ("map", 4) | ("set", 2)),
                "invalid boolean collection layout"
            );
            match (kind, rest) {
                ("cleared", []) => {
                    cells[0] = boolean(Expr::Bool(false));
                    cells[1] = boolean(Expr::Bool(false));
                }
                ("take_key" | "removed", [k @ Value::Ref(_, false)]) => {
                    let key = mem.deref(k)?;
                    let hit = member(&ty, &cells, &key)?;
                    let bit = key.expr()?;
                    if kind == "take_key" {
                        if name == "set" {
                            ensure!(dest == &Ty::Bool, "expected bool set result");
                            return Ok(boolean(hit));
                        }
                        let value = Value::Scalar(map_value(&cells[2..], bit)?, *item.clone());
                        return option(c, dest, hit, value);
                    }
                    cells[0] = boolean(cells[0].expr()?.binary(Op::And, bit.clone()));
                    cells[1] = boolean(cells[1].expr()?.binary(Op::And, bit.negate()));
                }
                _ => bail!("unsupported map or set update"),
            }
        }
        _ => bail!("expected a supported mutable collection"),
    }
    ensure!(&ty == dest, "collection poststate type mismatch");
    Ok(Value::Product(ty, cells))
}
