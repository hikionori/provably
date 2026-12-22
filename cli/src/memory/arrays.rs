//! Exact scalar and product selection in a finite array. Bounds come from
//! MIR assertions or explicit definedness checks in a contract. A symbolic
//! write merges leaves at the selected paths and preserves every sibling.
use super::{Expr, MAX_NODES, MAX_VALUE_NODES, Op, Step, Ty, Value, size};
use anyhow::{Context, Result, bail, ensure};

/// Count the scalar leaves that need a copy of each branch condition.
/// Dynamic projection deliberately excludes loans, discriminants, partially
/// moved values and owners whose shape is a library abstraction.
fn width(value: &Value) -> Result<usize> {
    match value {
        Value::Unit => Ok(0),
        Value::Scalar(_, Ty::Bool | Ty::Int(_)) => Ok(1),
        Value::Product(Ty::Tuple(_) | Ty::Adt(_) | Ty::Array(..), fields) => {
            fields.iter().try_fold(0, |sum, f| Ok(sum + width(f)?))
        }
        _ => bail!("unsupported dynamic index into a non-plain value"),
    }
}

fn merge(condition: &Expr, left: Value, right: Value) -> Result<Value> {
    Ok(match (left, right) {
        (Value::Scalar(x, t), Value::Scalar(y, u)) if t == u => {
            Value::Scalar(condition.clone().ite(x, y), t)
        }
        (Value::Unit, Value::Unit) => Value::Unit,
        (Value::Product(t, xs), Value::Product(u, ys)) if t == u && xs.len() == ys.len() => {
            Value::Product(
                t,
                xs.into_iter()
                    .zip(ys)
                    .map(|(x, y)| merge(condition, x, y))
                    .collect::<Result<_>>()?,
            )
        }
        _ => bail!("inconsistent array element layout"),
    })
}

/// A balanced tree keeps expression depth logarithmic in the array size.
pub(super) fn select(values: &[Value], index: &Expr) -> Result<Value> {
    fn tree(values: &[Value], offset: usize, index: &Expr) -> Result<Value> {
        if let [value] = values {
            return Ok(value.clone());
        }
        let middle = values.len() / 2;
        let (a, b) = values.split_at(middle);
        let first = index
            .clone()
            .binary(Op::Lt, Expr::Int((offset + middle) as i128));
        merge(
            &first,
            tree(a, offset, index)?,
            tree(b, offset + middle, index)?,
        )
    }
    let first = values.first().context("index of empty array")?;
    let leaves = width(first)?;
    let mut budget = (values.len() - 1)
        .saturating_mul(leaves)
        .saturating_mul(3 + size(index, 0)?);
    for v in values {
        ensure!(width(v)? == leaves, "inconsistent array shape");
        budget = budget.saturating_add(v.size()?);
        ensure!(budget <= MAX_VALUE_NODES, "symbolic array read size limit");
    }
    let result = tree(values, 0, index)?;
    result.size()?;
    Ok(result)
}

/// A target stores only references to the captured indices until expansion
/// has been checked. For a nested array, all applicable equalities must hold.
struct Target<'v, 'i> {
    value: &'v mut Value,
    equalities: Vec<(&'i Expr, usize)>,
}

fn locate<'v, 'i>(
    value: &'v mut Value,
    path: &'i [Step],
    equalities: &mut Vec<(&'i Expr, usize)>,
    targets: &mut Vec<Target<'v, 'i>>,
) -> Result<()> {
    let Some((next, tail)) = path.split_first() else {
        ensure!(
            targets.len() < MAX_NODES,
            "symbolic array update target limit"
        );
        targets.push(Target {
            value,
            equalities: equalities.clone(),
        });
        return Ok(());
    };
    match (next, value) {
        (Step::Field(i), Value::Product(Ty::Tuple(_) | Ty::Adt(_), fields)) => locate(
            fields.get_mut(*i).context("invalid field in array write")?,
            tail,
            equalities,
            targets,
        ),
        (Step::Index(Expr::Int(i)), Value::Product(Ty::Array(..), fields)) => locate(
            fields
                .get_mut(usize::try_from(*i)?)
                .context("invalid nested array index")?,
            tail,
            equalities,
            targets,
        ),
        (Step::Index(i), Value::Product(Ty::Array(..), fields)) => {
            ensure!(!fields.is_empty(), "index of empty nested array");
            for (j, field) in fields.iter_mut().enumerate() {
                equalities.push((i, j));
                locate(field, tail, equalities, targets)?;
                equalities.pop();
            }
            Ok(())
        }
        _ => bail!("unsupported projection after dynamic array index"),
    }
}

pub(super) fn update(fields: &mut [Value], index: &Expr, path: &[Step], new: Value) -> Result<()> {
    ensure!(!fields.is_empty(), "index of empty product");
    let mut targets = vec![];
    for (j, field) in fields.iter_mut().enumerate() {
        width(field)?;
        locate(field, path, &mut vec![(index, j)], &mut targets)?;
    }
    let leaves = width(&new)?;
    let ty = new.owned_ty()?;
    let mut budget = targets.len().saturating_mul(new.size()?);
    for target in &targets {
        ensure!(
            target.value.owned_ty()? == ty,
            "array element type mismatch"
        );
        budget = budget.saturating_add(target.value.size()?);
        for (expr, _) in &target.equalities {
            budget = budget.saturating_add(leaves.saturating_mul(size(expr, 2)? + 3));
            ensure!(budget <= MAX_VALUE_NODES, "symbolic update size limit");
        }
    }
    for target in targets {
        let hit = target
            .equalities
            .into_iter()
            .map(|(i, j)| i.clone().binary(Op::Eq, Expr::Int(j as i128)))
            .reduce(|a, b| a.binary(Op::And, b))
            .context("missing array selector")?;
        let old = std::mem::replace(target.value, Value::Uninit);
        *target.value = merge(&hit, new.clone(), old)?;
    }
    Ok(())
}
