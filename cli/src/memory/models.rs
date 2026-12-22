//! Shared sequence observations. Length is symbolic over the Rust allocation
//! range. Each modeled access must also prove that its index is represented.
use super::{Memory, Value, adt, allocate, select};
use crate::{
    ir::{Expr, Op, Sort, bounds},
    mir_data::{Crate, Op as Operand, Ty},
};
use anyhow::{Context, Result, bail, ensure};

const PREFIX: usize = 16;

pub(super) fn sequence(
    c: &Crate,
    ty: &Ty,
    name: &str,
    fresh: &mut impl FnMut(&str, Sort) -> Expr,
    facts: &mut Vec<Expr>,
) -> Result<Value> {
    let Ty::Sequence(item, kind) = ty else {
        bail!("expected sequence")
    };
    let bytes = match item.as_ref() {
        Ty::Bool => 1,
        Ty::Int(n) => {
            let (lo, hi) = bounds(n, c.pointer_width)?;
            (hi - lo + 1).ilog2() / 8
        }
        _ => bail!("unsupported sequence element"),
    };
    let len = fresh(&format!("{name}.len"), Sort::Int);
    let limit = bounds("isize", c.pointer_width)?.1 / i128::from(bytes);
    facts.push(Expr::Int(0).binary(Op::Le, len.clone()));
    facts.push(len.clone().binary(Op::Le, Expr::Int(limit)));
    let mut values = vec![Value::Scalar(len, Ty::Int("usize".into()))];
    match kind.as_str() {
        "vec" | "slice" => {
            for i in 0..PREFIX {
                values.push(allocate(c, item, &format!("{name}[{i}]"), fresh, facts)?);
            }
        }
        "string" | "str" if item.as_ref() == &Ty::Int("u8".into()) => (),
        _ => bail!("unsupported sequence kind"),
    }
    Ok(Value::Product(ty.clone(), values))
}

pub fn model(
    c: &Crate,
    mem: &mut Memory,
    kind: &str,
    operands: &[Operand],
    guards: &mut Vec<(String, Expr)>,
) -> Result<Value> {
    let args = operands
        .iter()
        .map(|o| mem.operand(o))
        .collect::<Result<Vec<_>>>()?;
    let receiver = mem.deref(args.first().context("missing receiver")?)?;
    if matches!(kind, "box_ref" | "box_mut") {
        let [Value::Ref(addr, mutable)] = args.as_slice() else {
            bail!("expected borrowed Box")
        };
        ensure!(
            *mutable == (kind == "box_mut") && matches!(receiver, Value::Product(Ty::Boxed(_), _)),
            "invalid Box projection"
        );
        let mut address = addr.clone();
        address.path.push(super::Step::BoxItem);
        return Ok(Value::Ref(address, *mutable));
    }
    if matches!(kind, "index" | "index_ref") {
        let Value::Product(Ty::Sequence(_, seq), values) = receiver else {
            bail!("expected sequence receiver")
        };
        ensure!(
            matches!(seq.as_str(), "vec" | "slice"),
            "expected slice or vector"
        );
        let (len, items) = values.split_first().context("missing sequence length")?;
        let [Value::Ref(_, false), index] = args.as_slice() else {
            bail!("expected shared receiver and index")
        };
        let (i, t) = index.scalar()?;
        ensure!(t == Ty::Int("usize".into()), "expected usize index");
        guards.push((
            "index out of bounds".into(),
            i.clone().binary(Op::Lt, len.expr()?),
        ));
        guards.push((
            "index outside modeled sequence prefix".into(),
            i.clone().binary(Op::Lt, Expr::Int(items.len() as i128)),
        ));
        let value = if let Expr::Int(n) = i
            && let Ok(idx) = usize::try_from(n)
            && let Some(v) = items.get(idx)
        {
            v.clone()
        } else {
            select(items, &i)?
        };
        if kind == "index_ref" {
            // Only shared collections are admitted, so a snapshot remains
            // equal to the element for the full lifetime of this reference.
            let slot = mem.slots.len();
            mem.slots.push(value);
            return Ok(Value::Ref(super::Address { slot, path: vec![] }, false));
        }
        return Ok(value);
    }
    method(c, &receiver, kind, &args[1..])
}

fn fallback(default: &Value, ty: &Ty) -> Result<Expr> {
    let (e, t) = default.scalar()?;
    ensure!(
        matches!((&t, ty), (Ty::Int(_), Ty::Int(_)) | (Ty::Bool, Ty::Bool)),
        "invalid fallback type"
    );
    Ok(e)
}

fn boolean(e: Expr) -> Value {
    Value::Scalar(e, Ty::Bool)
}

/// Pure, total observations have the same interpretation in MIR and clauses.
pub(crate) fn method(c: &Crate, receiver: &Value, name: &str, args: &[Value]) -> Result<Value> {
    match (receiver, name, args) {
        (Value::Product(Ty::Array(_, n), _), "len", []) => Ok(Value::Scalar(
            Expr::Int(*n as i128),
            Ty::Int("usize".into()),
        )),
        (Value::Product(Ty::Array(_, n), _), "is_empty", []) => Ok(boolean(Expr::Bool(*n == 0))),
        (Value::Product(Ty::Sequence(..), values), "len" | "is_empty", []) => {
            let len = values.first().context("missing sequence length")?;
            if name == "len" {
                Ok(len.clone())
            } else {
                Ok(boolean(len.expr()?.binary(Op::Eq, Expr::Int(0))))
            }
        }
        (Value::Enum(Ty::Adt(id), tag, payloads), op, args) => {
            let option = id.starts_with("core::option::Option<");
            let result = id.starts_with("core::result::Result<");
            let variant = match (op, args) {
                ("is_some", []) | ("unwrap_or", [_]) if option => "Some",
                ("is_none", []) if option => "None",
                ("is_ok", []) | ("unwrap_or", [_]) if result => "Ok",
                ("is_err", []) if result => "Err",
                _ => bail!("unsupported enum method {op}"),
            };
            let (index, shape) = adt(c, id)?
                .variants
                .iter()
                .enumerate()
                .find(|(_, v)| v.name == variant)
                .context("missing enum variant")?;
            let hit = tag
                .clone()
                .binary(Op::Eq, Expr::Int(shape.discriminant.parse()?));
            if let [default] = args {
                let ty = &shape.fields.first().context("missing variant field")?.1;
                let otherwise = fallback(default, ty)?;
                let output = if hit == Expr::Bool(false) {
                    otherwise
                } else {
                    let field = payloads
                        .get(index)
                        .and_then(|f| f.first())
                        .context("missing variant payload")?;
                    hit.ite(field.expr()?, otherwise)
                };
                Ok(Value::Scalar(output, ty.clone()))
            } else {
                Ok(boolean(hit))
            }
        }
        _ => bail!("unsupported model method {name}"),
    }
}

/// A total logical observation. An inactive cell is never read as a value
/// of the sequence, even though the symbolic input has a padded prefix.
pub(crate) fn get(receiver: &Value, index: Expr, method: &str, args: &[Value]) -> Result<Value> {
    let Value::Product(Ty::Sequence(item, kind), values) = receiver else {
        bail!("expected slice or vector")
    };
    ensure!(
        matches!(kind.as_str(), "vec" | "slice"),
        "unsupported byte access on text"
    );
    let (len, items) = values.split_first().context("missing sequence length")?;
    let valid = Expr::Int(0)
        .binary(Op::Le, index.clone())
        .binary(Op::And, index.clone().binary(Op::Lt, len.expr()?));
    Ok(match (method, args) {
        ("is_some", []) => boolean(valid),
        ("is_none", []) => boolean(valid.negate()),
        ("unwrap_or", [default]) => {
            let Expr::Int(i) = index else {
                bail!("expected a literal or finite quantifier index")
            };
            let field = items
                .get(usize::try_from(i)?)
                .context("specification index outside modeled sequence prefix")?;
            Value::Scalar(
                valid.ite(field.expr()?, fallback(default, item)?),
                *item.clone(),
            )
        }
        _ => bail!("unsupported get() observation"),
    })
}
