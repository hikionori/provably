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
        Ty::Int(n) => bounds(n, c.pointer_width)?.bits / 8,
        _ => bail!("unsupported sequence element"),
    };
    let len = fresh(&format!("{name}.len"), Sort::Int);
    let limit = bounds("isize", c.pointer_width)?.max as i128 / i128::from(bytes);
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

// Every subset of {false,true} has exactly one pair of membership
// flags. Values outside the domain are symbolic padding and never observable.
pub(super) fn bool_map(
    c: &Crate,
    ty: &Ty,
    name: &str,
    fresh: &mut impl FnMut(&str, Sort) -> Expr,
    facts: &mut Vec<Expr>,
) -> Result<Value> {
    let Ty::BoolMap(item, kind) = ty else {
        bail!("expected map or set")
    };
    let mut cells = vec![
        boolean(fresh(&format!("{name}.has_false"), Sort::Bool)),
        boolean(fresh(&format!("{name}.has_true"), Sort::Bool)),
    ];
    match (kind.as_str(), item.as_ref()) {
        ("map", Ty::Int(_) | Ty::Bool) => {
            for key in [false, true] {
                cells.push(allocate(c, item, &format!("{name}[{key}]"), fresh, facts)?);
            }
        }
        ("set", Ty::Unit) => (),
        _ => bail!("unsupported bool collection"),
    }
    Ok(Value::Product(ty.clone(), cells))
}

fn map_value(cells: &[Value], key: Expr) -> Result<Expr> {
    let [no, yes] = cells else {
        bail!("invalid bool map cells")
    };
    Ok(key.ite(yes.expr()?, no.expr()?))
}

fn member(ty: &Ty, cells: &[Value], key: &Value) -> Result<Expr> {
    let (k, t) = key.scalar()?;
    ensure!(t == Ty::Bool, "expected bool key");
    let Ty::BoolMap(_, kind) = ty else {
        bail!("expected bool key collection")
    };
    ensure!(
        matches!((kind.as_str(), cells.len()), ("map", 4) | ("set", 2)),
        "invalid map layout"
    );
    map_value(&cells[..2], k)
}

pub fn model(
    c: &Crate,
    mem: &mut Memory,
    kind: &str,
    operands: &[Operand],
    guards: &mut Vec<(String, Expr)>,
) -> Result<Value> {
    if kind == "mem_drop" {
        let [Operand::Move(owner)] = operands else {
            bail!("drop requires a moved owner")
        };
        mem.retire(owner)?;
        return Ok(Value::Unit);
    }
    let args = operands
        .iter()
        .map(|o| mem.operand(o))
        .collect::<Result<Vec<_>>>()?;
    let receiver = mem.deref(args.first().context("missing receiver")?)?;
    if kind == "unwrap" {
        ensure!(
            args.len() == 1 && matches!(args[0], Value::Enum(..)),
            "unwrap expects a single owned enum"
        );
        let (valid, payload) = unwrap(c, &receiver)?;
        guards.push(("unwrap on None or Err".into(), valid));
        return Ok(payload);
    }
    if matches!(kind, "contains" | "contains_key" | "map_index") {
        let [Value::Ref(_, false), key @ Value::Ref(_, false)] = args.as_slice() else {
            bail!("expected shared collection and key references")
        };
        let key = mem.deref(key)?;
        if kind != "map_index" {
            return method(c, &receiver, kind, &[key]);
        }
        let Value::Product(ty @ Ty::BoolMap(item, name), cells) = &receiver else {
            bail!("expected map receiver")
        };
        ensure!(name == "map", "expected map");
        guards.push(("map key absent".into(), member(ty, cells, &key)?));
        let value = Value::Scalar(map_value(&cells[2..], key.expr()?)?, *item.clone());
        let slot = mem.slots.len();
        mem.slots.push(value);
        return Ok(Value::Ref(super::Address { slot, path: vec![] }, false));
    }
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
    if matches!(kind, "index" | "index_ref" | "index_mut") {
        let Value::Product(Ty::Sequence(_, seq), values) = receiver else {
            bail!("expected sequence receiver")
        };
        ensure!(
            matches!(seq.as_str(), "vec" | "slice"),
            "expected slice or vector"
        );
        let (len, items) = values.split_first().context("missing sequence length")?;
        let [Value::Ref(addr, mutable), index] = args.as_slice() else {
            bail!("expected borrowed receiver and index")
        };
        ensure!(kind != "index_mut" || *mutable, "invalid sequence loan");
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
        if kind == "index" {
            return select(items, &i);
        }
        // Capture the index at borrow time. Subsequent writes through this
        // reference affect the lender, even if the index variable changes.
        let mut address = addr.clone();
        address.path.push(super::Step::SequenceItem(i));
        return Ok(Value::Ref(address, kind == "index_mut"));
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

/// The first result is a mandatory definedness condition. Inactive payloads
/// of constructed values have no storage. A typed placeholder makes it
/// possible to diagnose the failed guard even on a statically absent value.
pub(crate) fn unwrap(c: &Crate, receiver: &Value) -> Result<(Expr, Value)> {
    let Value::Enum(Ty::Adt(id), tag, payloads) = receiver else {
        bail!("expected Option or Result")
    };
    let variant = if id.starts_with("core::option::Option<") {
        "Some"
    } else if id.starts_with("core::result::Result<") {
        "Ok"
    } else {
        bail!("unsupported unwrap receiver")
    };
    let layout = adt(c, id)?;
    ensure!(
        layout
            .variants
            .iter()
            .flat_map(|v| &v.fields)
            .all(|(_, ty)| matches!(ty, Ty::Bool | Ty::Int(_))),
        "unwrap requires scalar payloads"
    );
    let (i, shape) = layout
        .variants
        .iter()
        .enumerate()
        .find(|(_, v)| v.name == variant)
        .context("missing success variant")?;
    let [(_, ty)] = shape.fields.as_slice() else {
        bail!("invalid success variant")
    };
    let hit = tag
        .clone()
        .binary(Op::Eq, Expr::decimal(&shape.discriminant)?);
    let payload = if hit == Expr::Bool(false) {
        Value::Scalar(
            if ty == &Ty::Bool {
                Expr::Bool(false)
            } else {
                Expr::Int(0)
            },
            ty.clone(),
        )
    } else {
        payloads
            .get(i)
            .and_then(|fields| fields.first())
            .context("missing success payload")?
            .clone()
    };
    ensure!(payload.owned_ty()? == *ty, "wrong success payload type");
    Ok((hit, payload))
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
        (Value::Product(ty @ Ty::BoolMap(_, kind), cells), op, [key])
            if matches!(
                (kind.as_str(), op),
                ("set", "contains") | ("map", "contains_key")
            ) =>
        {
            Ok(boolean(member(ty, cells, key)?))
        }
        (Value::Product(Ty::BoolMap(..), cells), "len" | "is_empty", []) => {
            let [no, yes, ..] = cells.as_slice() else {
                bail!("invalid map layout")
            };
            if name == "is_empty" {
                return Ok(boolean(no.expr()?.binary(Op::Or, yes.expr()?).negate()));
            }
            let indicator =
                |v: &Value| -> Result<Expr> { Ok(v.expr()?.ite(Expr::Int(1), Expr::Int(0))) };
            Ok(Value::Scalar(
                indicator(no)?.binary(Op::Add, indicator(yes)?),
                Ty::Int("usize".into()),
            ))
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
                .binary(Op::Eq, Expr::decimal(&shape.discriminant)?);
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
    if let Value::Product(ty @ Ty::BoolMap(item, kind), cells) = receiver {
        ensure!(kind == "map", "get() on HashSet is not modeled");
        let valid = member(ty, cells, &boolean(index.clone()))?;
        return Ok(match (method, args) {
            ("is_some", []) => boolean(valid),
            ("is_none", []) => boolean(valid.negate()),
            ("unwrap_or", [default]) => Value::Scalar(
                valid.ite(map_value(&cells[2..], index)?, fallback(default, item)?),
                *item.clone(),
            ),
            _ => bail!("unsupported map observation"),
        });
    }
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
