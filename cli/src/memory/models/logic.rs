//! Contract-only observations. Every use that depends on a bounded
//! representation carries an explicit obligation for the missing tail.
use super::{boolean, fallback, map_value, member, method, select};
use crate::{
    ir::{Expr, Op},
    memory::{MAX_VALUE_NODES, Memory, Value, size},
    mir_data::{Crate, Ty},
};
use anyhow::{Context, Result, bail, ensure};

type Observation = (Vec<Expr>, Value);

fn number(e: Expr) -> Value {
    Value::Scalar(e, Ty::Int("mathematical".into()))
}

fn integer(v: &Value) -> Result<Expr> {
    let (key, t) = v.scalar()?;
    ensure!(matches!(t, Ty::Int(_)), "expected integer index or length");
    Ok(key)
}

fn condition(when: Expr, claim: Expr) -> Expr {
    match (when, claim) {
        (Expr::Bool(false), _) | (_, Expr::Bool(true)) => Expr::Bool(true),
        (Expr::Bool(true), claim) => claim,
        (when, claim) => when.negate().binary(Op::Or, claim),
    }
}

/// A left fold would require linear expression depth even for a simple sum.
fn fold(mut terms: Vec<Expr>, op: Op, identity: Expr) -> Result<Expr> {
    fn tree(terms: &mut [Expr], op: Op) -> Expr {
        if let [single] = terms {
            return std::mem::replace(single, Expr::Bool(false));
        }
        let (l, r) = terms.split_at_mut(terms.len() / 2);
        tree(l, op).binary(op, tree(r, op))
    }
    let result = if terms.is_empty() {
        identity
    } else {
        tree(&mut terms, op)
    };
    size(&result, 0)?;
    Ok(result)
}

struct Sequence<'a> {
    item: &'a Ty,
    elements: &'a [Value],
    len: Expr,
    dynamic: bool,
}

impl<'a> Sequence<'a> {
    fn read(v: &'a Value) -> Result<Self> {
        match v {
            Value::Product(Ty::Array(item, n), elements) if elements.len() == *n => Ok(Self {
                item,
                elements,
                len: Expr::Int(*n as i128),
                dynamic: false,
            }),
            Value::Product(Ty::Sequence(item, kind), cells)
                if matches!(kind.as_str(), "slice" | "vec") =>
            {
                let (len, elements) = cells.split_first().context("missing sequence length")?;
                Ok(Self {
                    item,
                    elements,
                    len: len.expr()?,
                    dynamic: true,
                })
            }
            _ => bail!("expected an array, vector or slice"),
        }
    }

    fn active(&self, i: usize) -> Expr {
        Expr::Int(i as i128).binary(Op::Lt, self.len.clone())
    }

    fn valid(&self, i: &Expr) -> Expr {
        let lo = Expr::Int(0).binary(Op::Le, i.clone());
        let hi = i.clone().binary(Op::Lt, self.len.clone());
        match lo {
            Expr::Bool(true) => hi,
            Expr::Bool(false) => Expr::Bool(false),
            _ => lo.binary(Op::And, hi),
        }
    }

    fn represented(&self, i: &Expr) -> Expr {
        if self.dynamic {
            i.clone()
                .binary(Op::Lt, Expr::Int(self.elements.len() as i128))
        } else {
            Expr::Bool(true)
        }
    }

    fn complete(&self) -> Expr {
        self.len
            .clone()
            .binary(Op::Le, Expr::Int(self.elements.len() as i128))
    }

    fn element(&self, i: &Expr) -> Result<Value> {
        ensure!(
            matches!(self.item, Ty::Bool | Ty::Int(_)),
            "expected scalar sequence elements"
        );
        if self.elements.is_empty() {
            // Under a required validity guard this is unreachable. A total
            // get() chooses its fallback instead on the empty domain.
            let empty = if self.item == &Ty::Bool {
                Expr::Bool(false)
            } else {
                Expr::Int(0)
            };
            return Ok(Value::Scalar(empty, self.item.clone()));
        }
        select(self.elements, i)
    }

    fn prefix_eq(&self, other: &Self, n: &Expr) -> Result<Expr> {
        ensure!(
            self.item == other.item && matches!(self.item, Ty::Bool | Ty::Int(_)),
            "expected equal scalar sequence element types"
        );
        let count = self.elements.len().min(other.elements.len());
        ensure!(
            size(n, 0)? * count <= MAX_VALUE_NODES,
            "symbolic prefix length size limit"
        );
        let terms = self
            .elements
            .iter()
            .zip(other.elements)
            .enumerate()
            .map(|(i, (x, y))| {
                let active = Expr::Int(i as i128).binary(Op::Lt, n.clone());
                Ok(condition(active, x.expr()?.binary(Op::Eq, y.expr()?)))
            })
            .collect::<Result<Vec<_>>>()?;
        fold(terms, Op::And, Expr::Bool(true))
    }

    fn observe(&self, name: &str, args: &'a [Value]) -> Result<Observation> {
        let mut guards = vec![self.complete()];
        let value = match (name, args) {
            ("contains", [x]) => {
                let needle = fallback(x, self.item)?;
                ensure!(
                    size(&needle, 0)? * self.elements.len() <= MAX_VALUE_NODES,
                    "symbolic membership size limit"
                );
                let terms = self
                    .elements
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        Ok(self
                            .active(i)
                            .binary(Op::And, x.expr()?.binary(Op::Eq, needle.clone())))
                    })
                    .collect::<Result<Vec<_>>>()?;
                boolean(fold(terms, Op::Or, Expr::Bool(false))?)
            }
            ("sum", []) => {
                ensure!(
                    matches!(self.item, Ty::Int(_)),
                    "sum requires integer elements"
                );
                let terms = self
                    .elements
                    .iter()
                    .enumerate()
                    .map(|(i, x)| Ok(self.active(i).ite(x.expr()?, Expr::Int(0))))
                    .collect::<Result<Vec<_>>>()?;
                number(fold(terms, Op::Add, Expr::Int(0))?)
            }
            ("ext_eq", [other]) => {
                let right = Self::read(other)?;
                guards.push(right.complete());
                let same_len = self.len.clone().binary(Op::Eq, right.len.clone());
                boolean(same_len.binary(Op::And, self.prefix_eq(&right, &self.len)?))
            }
            ("prefix_eq", [other, n]) => {
                let right = Self::read(other)?;
                let n = integer(n)?;
                let modeled = self.elements.len().min(right.elements.len());
                guards = vec![
                    Expr::Int(0).binary(Op::Le, n.clone()),
                    n.clone().binary(Op::Le, self.len.clone()),
                    n.clone().binary(Op::Le, right.len.clone()),
                    n.clone().binary(Op::Le, Expr::Int(modeled as i128)),
                ];
                boolean(self.prefix_eq(&right, &n)?)
            }
            _ => bail!("unsupported logical sequence operation {name}"),
        };
        Ok((guards, value))
    }
}

fn collection(v: &Value) -> Result<(&Ty, &str, &[Value])> {
    let Value::Product(Ty::BoolMap(item, kind), cells) = v else {
        bail!("expected a boolean map or set")
    };
    ensure!(
        matches!((kind.as_str(), cells.len()), ("map", 4) | ("set", 2)),
        "invalid boolean collection layout"
    );
    Ok((item, kind, cells))
}

fn bool_collection(v: &Value, name: &str, args: &[Value]) -> Result<Value> {
    let (item, kind, cells) = collection(v)?;
    let mut terms = vec![];
    match (kind, name, args) {
        ("map", "contains_value", [needle]) => {
            let needle = fallback(needle, item)?;
            for i in 0..2 {
                let eq = cells[2 + i].expr()?.binary(Op::Eq, needle.clone());
                terms.push(cells[i].expr()?.binary(Op::And, eq));
            }
            Ok(boolean(fold(terms, Op::Or, Expr::Bool(false))?))
        }
        ("map", "sum_values", []) => {
            ensure!(
                matches!(item, Ty::Int(_)),
                "sum_values requires integer values"
            );
            for i in 0..2 {
                terms.push(cells[i].expr()?.ite(cells[2 + i].expr()?, Expr::Int(0)));
            }
            Ok(number(fold(terms, Op::Add, Expr::Int(0))?))
        }
        (_, op, [other]) => {
            let (other_item, other_kind, right) = collection(other)?;
            ensure!(kind == other_kind, "expected collections of the same kind");
            for i in 0..2 {
                let x = cells[i].expr()?;
                let y = right[i].expr()?;
                terms.push(match op {
                    "is_subset" if kind == "set" => condition(x, y),
                    "is_superset" if kind == "set" => condition(y, x),
                    "is_disjoint" if kind == "set" => x.binary(Op::And, y).negate(),
                    "same_keys" if kind == "map" => x.binary(Op::Eq, y),
                    "ext_eq" if kind == "set" => x.binary(Op::Eq, y),
                    "ext_eq" if item == other_item => {
                        let eq = cells[2 + i].expr()?.binary(Op::Eq, right[2 + i].expr()?);
                        x.clone()
                            .binary(Op::Eq, y)
                            .binary(Op::And, condition(x, eq))
                    }
                    _ => bail!("unsupported {kind} relation {op}"),
                });
            }
            Ok(boolean(fold(terms, Op::And, Expr::Bool(true))?))
        }
        _ => bail!("unsupported {kind} observation {name}"),
    }
}

pub(crate) fn observe(
    c: &Crate,
    receiver: &Value,
    name: &str,
    args: &[Value],
) -> Result<Observation> {
    match receiver {
        Value::Product(Ty::Array(..) | Ty::Sequence(..), _)
            if matches!(name, "contains" | "sum" | "ext_eq" | "prefix_eq") =>
        {
            Sequence::read(receiver)?.observe(name, args)
        }
        Value::Product(Ty::BoolMap(..), _)
            if matches!(
                name,
                "contains_value"
                    | "sum_values"
                    | "is_subset"
                    | "is_superset"
                    | "is_disjoint"
                    | "same_keys"
                    | "ext_eq"
            ) =>
        {
            Ok((vec![], bool_collection(receiver, name, args)?))
        }
        _ => Ok((vec![], method(c, receiver, name, args)?)),
    }
}

pub(crate) fn index(mem: &Memory, receiver: &Value, key: &Value) -> Result<Observation> {
    if matches!(receiver, Value::Product(Ty::BoolMap(..), _)) {
        return get(receiver, key, "unwrap", &[]);
    }
    let seq = Sequence::read(receiver)?;
    let i = integer(key)?;
    if !seq.dynamic && matches!(i,Expr::Int(n) if (0..seq.elements.len() as i128).contains(&n)) {
        return Ok((vec![], mem.index(receiver, i)?));
    }
    if !seq.dynamic && !seq.elements.is_empty() {
        return Ok((vec![seq.valid(&i)], select(seq.elements, &i)?));
    }
    Ok((vec![seq.valid(&i), seq.represented(&i)], seq.element(&i)?))
}

/// A total membership observation never requires observing a padded cell.
/// A fallback observation only needs the prefix when the element is present.
pub(crate) fn get(
    receiver: &Value,
    key: &Value,
    method: &str,
    args: &[Value],
) -> Result<Observation> {
    let (valid, represented, ty, field) =
        if let Value::Product(ty @ Ty::BoolMap(item, kind), cells) = receiver {
            ensure!(kind == "map", "get() on HashSet is not modeled");
            let valid = member(ty, cells, key)?;
            (
                valid,
                Expr::Bool(true),
                item.as_ref(),
                map_value(&cells[2..], key.expr()?)?,
            )
        } else {
            let seq = Sequence::read(receiver)?;
            let i = integer(key)?;
            let valid = seq.valid(&i);
            if method == "is_some" && args.is_empty() {
                return Ok((vec![], boolean(valid)));
            }
            if method == "is_none" && args.is_empty() {
                return Ok((vec![], boolean(valid.negate())));
            }
            (
                valid,
                seq.represented(&i),
                seq.item,
                seq.element(&i)?.expr()?,
            )
        };
    Ok(match (method, args) {
        ("is_some", []) => (vec![], boolean(valid)),
        ("is_none", []) => (vec![], boolean(valid.negate())),
        ("unwrap", []) => (vec![valid, represented], Value::Scalar(field, ty.clone())),
        ("unwrap_or", [default]) => (
            vec![condition(valid.clone(), represented)],
            Value::Scalar(valid.ite(field, fallback(default, ty)?), ty.clone()),
        ),
        _ => bail!("unsupported get() observation"),
    })
}
