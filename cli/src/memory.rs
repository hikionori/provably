//! Value semantics for plain, finite data in borrow-checked MIR.
//!
//! A reference points to a slot and a projection path. A reborrow captures that
//! address, including the value of an array index *at the time of borrowing*.
//! There is no address arithmetic, identity test, or borrowing into an output.
//! See docs/OWNERSHIP.md for the compiler obligations and limitations.
use crate::{
    ir::{Expr, Op, Sort, bounds},
    mir_data::{Adt, Body, Crate, Op as Operand, Place, Proj, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeSet, sync::Arc};

pub(crate) mod models;
pub use models::model;

const MAX_ARRAY: usize = 256;
const MAX_NODES: usize = 1024;
const MAX_DEPTH: usize = 32;
const MAX_VALUE_NODES: usize = 32_768;

// Limit intermediates before a projected write can copy a large term into
// every array cell. The backend validates sorts separately on the final VC.
fn size(e: &Expr, depth: usize) -> Result<usize> {
    ensure!(depth < 160, "expression depth limit");
    let child = |value| size(value, depth + 1);
    let cost = 1 + match e {
        Expr::Var(_) | Expr::Int(_) | Expr::Bool(_) => 0,
        Expr::Not(x) => child(x)?,
        Expr::Binary(_, x, y) => child(x)? + child(y)?,
        Expr::Ite(c, x, y) => child(c)? + child(x)? + child(y)?,
    };
    ensure!(cost <= MAX_VALUE_NODES, "expression size limit");
    Ok(cost)
}

fn disjoin(terms: &mut [Expr]) -> Expr {
    if let [term] = terms {
        return std::mem::replace(term, Expr::Bool(false));
    }
    let (l, r) = terms.split_at_mut(terms.len() / 2);
    disjoin(l).binary(Op::Or, disjoin(r))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Scalar(Expr, Ty),
    Product(Ty, Vec<Value>),
    /// Logical discriminant and field values indexed by *variant index*.
    /// A symbolic input has arbitrary typed payloads for all variants. Only
    /// the active one is observable in a well-typed, safe match.
    Enum(Ty, Expr, Vec<Vec<Value>>),
    Ref(Address, bool),
    Unit,
    Uninit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    slot: usize,
    path: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    BoxItem,
    /// Created only by an index model that emits length and prefix guards.
    SequenceItem(Expr),
    Field(usize),
    Variant(usize, usize),
    Index(Expr),
}

#[derive(Clone, Debug)]
pub struct Memory {
    types: Arc<[Ty]>,
    /// Original argument bindings. In particular, rebinding a reference
    /// parameter never changes which location its postcondition talks about.
    inputs: Arc<[Value]>,
    /// The first entries correspond to MIR locals. Each reference argument
    /// additionally has its own referent outside the local namespace.
    slots: Vec<Value>,
    pointer_width: u8,
}

fn adt<'a>(krate: &'a Crate, name: &str) -> Result<&'a Adt> {
    let mut defs = krate.adts.iter().filter(|a| a.name == name);
    let a = defs
        .next()
        .with_context(|| format!("unknown type {name}"))?;
    ensure!(defs.next().is_none(), "ambiguous type {name}");
    ensure!(!a.needs_drop, "unsupported destructor for {name}");
    ensure!(
        (a.kind == "struct" && a.variants.len() == 1)
            || (a.kind == "enum" && !a.variants.is_empty()),
        "unsupported {} or uninhabited type {name}",
        a.kind,
    );
    Ok(a)
}

/// All owned library models contain only primitive elements and use the
/// standard Global allocator. No user destructor or callback is modeled.
fn retirable(ty: &Ty) -> bool {
    match ty {
        Ty::Boxed(item) => matches!(item.as_ref(), Ty::Bool | Ty::Int(_)),
        Ty::Sequence(item, kind) => match kind.as_str() {
            "vec" => matches!(item.as_ref(), Ty::Bool | Ty::Int(_)),
            "string" => item.as_ref() == &Ty::Int("u8".into()),
            _ => false,
        },
        _ => false,
    }
}

/// Reject unsupported shapes even in an output type or an empty array. A
/// resource budget bounds nested products and malformed cyclic input layouts.
fn validate(krate: &Crate, ty: &Ty, depth: usize, budget: &mut usize) -> Result<()> {
    ensure!(
        depth <= MAX_DEPTH && *budget > 0,
        "aggregate layout exceeds depth or size limit"
    );
    *budget -= 1;
    let mut child = |t: &Ty| validate(krate, t, depth + 1, budget);
    match ty {
        Ty::Bool | Ty::Unit => (),
        Ty::Int(name) => {
            bounds(name, krate.pointer_width)?;
        }
        Ty::Tuple(tys) => {
            for t in tys {
                child(t)?;
            }
        }
        Ty::Array(t, n) => {
            ensure!(*n <= MAX_ARRAY, "array length {n} exceeds {MAX_ARRAY}");
            for _ in 0..(*n).max(1) {
                child(t)?;
            }
        }
        Ty::Adt(name) => {
            let a = adt(krate, name)?;
            ensure!(a.variants.len() <= MAX_ARRAY, "too many variants in {name}");
            let mut discriminants = BTreeSet::new();
            for variant in &a.variants {
                if a.kind == "enum" {
                    let Ty::Int(int) = &a.discriminant_ty else {
                        bail!("non-integer discriminant for {name}");
                    };
                    let tag = &variant.discriminant;
                    bounds(int, krate.pointer_width)?.literal(&variant.discriminant)?;
                    ensure!(
                        discriminants.insert(tag),
                        "invalid or duplicate discriminant in {name}"
                    );
                }
                let mut fields = BTreeSet::new();
                for (field, t) in &variant.fields {
                    ensure!(fields.insert(field), "duplicate field {field} in {name}");
                    child(t)?;
                }
            }
        }
        Ty::Boxed(item) | Ty::Sequence(item, _) if depth == 0 && retirable(ty) => child(item)?,
        Ty::Ref(..) => bail!("unsupported escaping or nested reference"),
        Ty::BoolMap(..) => bail!("map and set require a shared reference argument"),
        Ty::Sequence(..) => bail!("sequences require a supported reference argument"),
        Ty::Boxed(..) => bail!("unsupported owned Box or embedded destructor"),
        Ty::Unsupported(reason) => bail!("unsupported type: {reason}"),
    }
    Ok(())
}

pub fn range(ty: &Ty, ptr: u8, e: Expr) -> Result<Expr> {
    match ty {
        Ty::Bool => Ok(Expr::Bool(true)),
        Ty::Int(name) => {
            let interval = bounds(name, ptr)?;
            Ok(Expr::Int(interval.min)
                .binary(Op::Le, e.clone())
                .binary(Op::And, e.binary(Op::Le, Expr::unsigned(interval.max))))
        }
        _ => bail!("expected scalar range, got {ty:?}"),
    }
}

/// Allocate an arbitrary, well-typed value. No invariant is assumed here.
/// The caller owns validation of invariants at each function boundary.
pub fn fresh_value(
    krate: &Crate,
    ty: &Ty,
    name: &str,
    fresh: &mut impl FnMut(&str, Sort) -> Expr,
    facts: &mut Vec<Expr>,
) -> Result<Value> {
    let mut budget = MAX_NODES;
    validate(krate, ty, 0, &mut budget)?;
    allocate(krate, ty, name, fresh, facts)
}

/// Allocate a top-level pointee at entry or after a modular call. This is
/// separate from constructing owned return values or embedded fields.
pub fn fresh_referent(
    krate: &Crate,
    ty: &Ty,
    name: &str,
    fresh: &mut impl FnMut(&str, Sort) -> Expr,
    facts: &mut Vec<Expr>,
) -> Result<Value> {
    if matches!(ty,Ty::Sequence(_,kind) if matches!(kind.as_str(),"vec"|"slice")) {
        // At a call boundary only explicit postconditions recover facts
        // about the former length, prefix or unchanged elements.
        return models::sequence(krate, ty, name, fresh, facts);
    }
    if let Ty::Boxed(inner) = ty {
        ensure!(
            matches!(inner.as_ref(), Ty::Int(_) | Ty::Bool),
            "unsupported boxed type"
        );
        return Ok(Value::Product(
            ty.clone(),
            vec![fresh_value(krate, inner, name, fresh, facts)?],
        ));
    }
    fresh_value(krate, ty, name, fresh, facts)
}

fn allocate(
    krate: &Crate,
    ty: &Ty,
    name: &str,
    fresh: &mut impl FnMut(&str, Sort) -> Expr,
    facts: &mut Vec<Expr>,
) -> Result<Value> {
    Ok(match ty {
        Ty::Unit => Value::Unit,
        Ty::Bool => Value::Scalar(fresh(name, Sort::Bool), Ty::Bool),
        Ty::Int(_) => {
            let e = fresh(name, Sort::Int);
            facts.push(range(ty, krate.pointer_width, e.clone())?);
            Value::Scalar(e, ty.clone())
        }
        Ty::Array(t, n) => Value::Product(
            ty.clone(),
            (0..*n)
                .map(|i| allocate(krate, t, &format!("{name}[{i}]"), fresh, facts))
                .collect::<Result<_>>()?,
        ),
        Ty::Tuple(tys) => Value::Product(
            ty.clone(),
            tys.iter()
                .enumerate()
                .map(|(i, t)| allocate(krate, t, &format!("{name}.{i}"), fresh, facts))
                .collect::<Result<_>>()?,
        ),
        Ty::Adt(id) => {
            let a = adt(krate, id)?;
            let mut variants = vec![];
            for variant in &a.variants {
                let prefix = if a.kind == "struct" {
                    name.to_owned()
                } else {
                    format!("{name}.{}", variant.name)
                };
                let fields = variant
                    .fields
                    .iter()
                    .map(|(field, t)| {
                        allocate(krate, t, &format!("{prefix}.{field}"), fresh, facts)
                    })
                    .collect::<Result<_>>()?;
                variants.push(fields);
            }
            if a.kind == "struct" {
                Value::Product(ty.clone(), variants.pop().context("missing fields")?)
            } else {
                let tag = fresh(&format!("{name}.discriminant"), Sort::Int);
                let mut tags = a
                    .variants
                    .iter()
                    .map(|v| Ok(tag.clone().binary(Op::Eq, Expr::decimal(&v.discriminant)?)))
                    .collect::<Result<Vec<_>>>()?;
                facts.push(disjoin(&mut tags));
                Value::Enum(ty.clone(), tag, variants)
            }
        }
        Ty::Boxed(item) if retirable(ty) => {
            Value::Product(ty.clone(), vec![allocate(krate, item, name, fresh, facts)?])
        }
        Ty::Sequence(..) if retirable(ty) => models::sequence(krate, ty, name, fresh, facts)?,
        Ty::Ref(..) | Ty::Sequence(..) | Ty::BoolMap(..) | Ty::Boxed(..) | Ty::Unsupported(_) => {
            bail!("unsupported value type {ty:?}")
        }
    })
}

impl Value {
    pub fn scalar(&self) -> Result<(Expr, Ty)> {
        match self {
            Self::Scalar(e, ty) => Ok((e.clone(), ty.clone())),
            _ => bail!("expected a scalar value"),
        }
    }

    pub fn expr(&self) -> Result<Expr> {
        Ok(self.scalar()?.0)
    }

    fn owned_ty(&self) -> Result<Ty> {
        Ok(match self {
            Self::Scalar(_, ty) | Self::Product(ty, _) | Self::Enum(ty, ..) => ty.clone(),
            Self::Unit => Ty::Unit,
            Self::Ref(..) => bail!("unsupported reference inside a value"),
            Self::Uninit => bail!("moved or uninitialized value"),
        })
    }

    fn size(&self) -> Result<usize> {
        let field = |sum, v: &Self| Ok::<_, anyhow::Error>(sum + v.size()?);
        let cost = match self {
            Self::Uninit | Self::Unit => 1,
            Self::Scalar(e, _) => size(e, 0)?,
            Self::Product(_, fields) => fields.iter().try_fold(1, field)?,
            Self::Enum(_, tag, variants) => {
                variants.iter().flatten().try_fold(size(tag, 0)?, field)?
            }
            Self::Ref(_, _) => 1,
        };
        ensure!(cost <= MAX_VALUE_NODES, "aggregate expression size limit");
        Ok(cost)
    }

    fn initialized(&self) -> Result<()> {
        match self {
            Self::Uninit => bail!("read of moved or uninitialized value"),
            Self::Product(_, fields) => fields.iter().try_for_each(Self::initialized),
            Self::Enum(_, _, variants) => variants.iter().flatten().try_for_each(Self::initialized),
            _ => Ok(()),
        }
    }

    /// The frontend gives MIR operands in declaration order after evaluating
    /// their source expressions. Never reorder them by names in a literal.
    pub fn aggregate(krate: &Crate, ty: &Ty, kind: &str, fields: Vec<Self>) -> Result<Self> {
        let mut budget = MAX_NODES;
        validate(krate, ty, 0, &mut budget)?;
        let check = |types: &[Ty]| -> Result<()> {
            ensure!(types.len() == fields.len(), "wrong aggregate arity");
            for (field, expected) in fields.iter().zip(types) {
                ensure!(
                    field.owned_ty()? == *expected,
                    "aggregate field type mismatch"
                );
            }
            Ok(())
        };
        match ty {
            Ty::Tuple(tys) if kind == "tuple" => check(tys)?,
            Ty::Unit if kind == "tuple" && fields.is_empty() => return Ok(Self::Unit),
            Ty::Array(t, n) if kind == "array" => check(&vec![*t.clone(); *n])?,
            Ty::Adt(name) => {
                let a = adt(krate, name)?;
                let i = kind
                    .strip_prefix("adt:")
                    .context("expected ADT aggregate")?
                    .parse::<usize>()?;
                let variant = a.variants.get(i).context("invalid variant index")?;
                check(
                    &variant
                        .fields
                        .iter()
                        .map(|(_, t)| t.clone())
                        .collect::<Vec<_>>(),
                )?;
                if a.kind == "enum" {
                    let mut payloads = vec![vec![]; a.variants.len()];
                    payloads[i] = fields;
                    return Ok(Self::Enum(
                        ty.clone(),
                        Expr::decimal(&variant.discriminant)?,
                        payloads,
                    ));
                }
            }
            _ => bail!("unsupported aggregate {kind} for {ty:?}"),
        }
        Ok(Self::Product(ty.clone(), fields))
    }
}

impl Memory {
    pub fn new(
        krate: &Crate,
        body: &Body,
        fresh: &mut impl FnMut(&str, Sort) -> Expr,
        facts: &mut Vec<Expr>,
    ) -> Result<Self> {
        ensure!(
            body.args == body.arg_names.len() && body.args < body.locals.len(),
            "inconsistent argument metadata"
        );
        let mut budget = MAX_NODES;
        validate(krate, &body.locals[0], 0, &mut budget).context("unsupported return type")?;
        let mut slots = vec![Value::Uninit; body.locals.len()];
        if body.locals[0] == Ty::Unit {
            slots[0] = Value::Unit;
        }
        for (i, name) in body.arg_names.iter().enumerate() {
            let ty = &body.locals[i + 1];
            slots[i + 1] = if let Ty::Ref(t, mutable) = ty {
                let slot = slots.len();
                let v = if let Ty::Sequence(_, kind) = t.as_ref() {
                    ensure!(
                        !mutable || matches!(kind.as_str(), "vec" | "slice"),
                        "unsupported mutable sequence"
                    );
                    models::sequence(krate, t, name, fresh, facts)?
                } else if matches!(t.as_ref(), Ty::BoolMap(..)) {
                    ensure!(!mutable, "unsupported mutable map or set");
                    models::bool_map(krate, t, name, fresh, facts)?
                } else {
                    fresh_referent(krate, t, name, fresh, facts)?
                };
                slots.push(v);
                Value::Ref(Address { slot, path: vec![] }, *mutable)
            } else {
                fresh_value(krate, ty, name, fresh, facts)?
            };
        }
        Ok(Self {
            types: body.locals.as_slice().into(),
            inputs: slots[1..1 + body.args].into(),
            slots,
            pointer_width: krate.pointer_width,
        })
    }

    pub fn inputs(&self) -> &[Value] {
        &self.inputs
    }

    pub fn place_ty(&self, krate: &Crate, p: &Place) -> Result<Ty> {
        let mut t = self.types.get(p.local).context("invalid local")?;
        let mut projections = p.projection.iter();
        while let Some(proj) = projections.next() {
            t = match (proj, t) {
                (Proj::Deref, Ty::Ref(inner, _)) => inner,
                (Proj::Index(_), Ty::Array(inner, _)) => inner,
                (Proj::Field(i), Ty::Tuple(fields)) => {
                    fields.get(*i).context("invalid tuple field")?
                }
                (Proj::Field(_) | Proj::Downcast(_), Ty::Adt(id)) => {
                    let a = adt(krate, id)?;
                    let (variant, field) = match proj {
                        Proj::Downcast(i) => {
                            let Some(Proj::Field(f)) = projections.next() else {
                                bail!("expected field after downcast")
                            };
                            (*i, *f)
                        }
                        Proj::Field(f) if a.variants.len() == 1 => (0, *f),
                        _ => bail!("expected downcast before enum field"),
                    };
                    &a.variants
                        .get(variant)
                        .and_then(|v| v.fields.get(field))
                        .context("invalid variant or field")?
                        .1
                }
                _ => bail!("unsupported projection {proj:?} on {t:?}"),
            }
        }
        Ok(t.clone())
    }

    fn resolve(&self, p: &Place, writable: bool) -> Result<Address> {
        ensure!(p.local < self.types.len(), "invalid MIR local");
        let mut addr = Address {
            slot: p.local,
            path: vec![],
        };
        let mut projections = p.projection.iter();
        while let Some(proj) = projections.next() {
            match proj {
                Proj::Deref => {
                    let Value::Ref(target, mutable) = self.load(&addr)? else {
                        bail!("dereference of non-reference")
                    };
                    ensure!(!writable || mutable, "write through shared reference");
                    addr = target;
                }
                Proj::Field(i) => addr.path.push(Step::Field(*i)),
                Proj::Downcast(variant) => {
                    let Some(Proj::Field(field)) = projections.next() else {
                        bail!("expected field after downcast")
                    };
                    addr.path.push(Step::Variant(*variant, *field));
                }
                Proj::Index(local) => {
                    ensure!(*local < self.types.len(), "invalid index local");
                    let (i, ty) = self.slots[*local].scalar()?;
                    ensure!(ty == Ty::Int("usize".into()), "expected a usize index");
                    addr.path.push(Step::Index(i));
                }
            }
        }
        Ok(addr)
    }

    fn load(&self, addr: &Address) -> Result<Value> {
        let mut v = self.slots.get(addr.slot).context("invalid reference")?;
        for (n, step) in addr.path.iter().enumerate() {
            v = match (step, v) {
                (Step::BoxItem, Value::Product(Ty::Boxed(_), items)) => items.first(),
                (Step::SequenceItem(i), Value::Product(Ty::Sequence(_, kind), cells))
                    if matches!(kind.as_str(), "slice" | "vec") =>
                {
                    ensure!(
                        n + 1 == addr.path.len(),
                        "unsupported nested sequence index"
                    );
                    let (_, items) = cells.split_first().context("missing sequence length")?;
                    return select(items, i);
                }
                (Step::Field(i), Value::Product(Ty::Tuple(_) | Ty::Adt(_), values)) => {
                    values.get(*i)
                }
                (Step::Field(i), Value::Enum(_, _, variants)) => {
                    ensure!(variants.len() == 1, "expected downcast before enum field");
                    variants[0].get(*i)
                }
                (Step::Variant(k, i), Value::Enum(_, _, variants)) => {
                    variants.get(*k).and_then(|fields| fields.get(*i))
                }
                (Step::Index(Expr::Int(i)), Value::Product(Ty::Array(..), fields)) => {
                    fields.get(usize::try_from(*i)?)
                }
                (Step::Index(i), Value::Product(Ty::Array(..), fields)) => {
                    ensure!(n + 1 == addr.path.len(), "unsupported nested dynamic index");
                    return select(fields, i);
                }
                _ => bail!("invalid projection or moved place"),
            }
            .context("invalid variant, field or array index")?;
        }
        v.initialized()?;
        Ok(v.clone())
    }

    pub fn read(&self, p: &Place) -> Result<Value> {
        self.load(&self.resolve(p, false)?)
    }

    pub fn write(&mut self, p: &Place, v: Value) -> Result<()> {
        let addr = self.resolve(p, true)?;
        if p.projection.is_empty() {
            let actual = match &v {
                Value::Ref(target, mutable) => {
                    Ty::Ref(Box::new(self.load(target)?.owned_ty()?), *mutable)
                }
                _ => v.owned_ty()?,
            };
            ensure!(
                self.types[p.local] == actual,
                "assignment to _{} expected {:?}, got {actual:?}",
                p.local,
                self.types[p.local]
            );
        }
        ensure!(
            p.projection.is_empty() || !matches!(v, Value::Ref(..)),
            "unsupported embedded reference"
        );
        self.store(&addr, v)
    }

    fn store(&mut self, addr: &Address, new: Value) -> Result<()> {
        let mut v = self.slots.get_mut(addr.slot).context("invalid reference")?;
        for (n, step) in addr.path.iter().enumerate() {
            v = match (step, v) {
                (Step::BoxItem, Value::Product(Ty::Boxed(_), items)) => items.first_mut(),
                (Step::SequenceItem(i), Value::Product(Ty::Sequence(_, kind), cells))
                    if matches!(kind.as_str(), "vec" | "slice") =>
                {
                    ensure!(
                        n + 1 == addr.path.len(),
                        "unsupported nested sequence index"
                    );
                    let (_, items) = cells.split_first_mut().context("missing sequence length")?;
                    update(items, i, new)?;
                    self.slots[addr.slot].size()?;
                    return Ok(());
                }
                (Step::Field(i), Value::Product(Ty::Tuple(_) | Ty::Adt(_), fields)) => {
                    fields.get_mut(*i)
                }
                (Step::Field(i), Value::Enum(_, _, variants)) => {
                    ensure!(variants.len() == 1, "expected downcast before enum field");
                    variants[0].get_mut(*i)
                }
                (Step::Variant(k, i), Value::Enum(_, _, variants)) => {
                    variants.get_mut(*k).and_then(|fields| fields.get_mut(*i))
                }
                (Step::Index(Expr::Int(i)), Value::Product(Ty::Array(..), fields)) => {
                    fields.get_mut(usize::try_from(*i)?)
                }
                (Step::Index(i), Value::Product(Ty::Array(..), fields)) => {
                    ensure!(n + 1 == addr.path.len(), "unsupported nested dynamic index");
                    update(fields, i, new)?;
                    self.slots[addr.slot].size()?;
                    return Ok(());
                }
                _ => bail!("invalid write projection or moved place"),
            }
            .context("invalid variant, field or array index")?;
        }
        if !matches!(new, Value::Uninit | Value::Ref(..)) && !matches!(v, Value::Uninit) {
            ensure!(new.owned_ty()? == v.owned_ty()?, "write type mismatch");
        }
        *v = new;
        self.slots[addr.slot].size()?;
        Ok(())
    }

    pub fn borrow(&self, p: &Place, mutable: bool) -> Result<Value> {
        let addr = self.resolve(p, mutable)?;
        self.load(&addr)?.owned_ty()?;
        Ok(Value::Ref(addr, mutable))
    }

    /// Dereference one supported loan. Owned values already denote themselves.
    pub fn deref(&self, value: &Value) -> Result<Value> {
        if let Value::Ref(addr, _) = value {
            self.load(addr)
        } else {
            value.initialized()?;
            Ok(value.clone())
        }
    }

    pub fn write_ref(&mut self, value: &Value, new: Value) -> Result<()> {
        let Value::Ref(addr, true) = value else {
            bail!("expected mutable reference");
        };
        ensure!(
            self.load(addr)?.owned_ty()? == new.owned_ty()?,
            "poststate type mismatch"
        );
        self.store(addr, new)
    }

    /// A modeled drop only consumes an initialized top-level owner. Rust's
    /// borrow checker ensures no loan can observe it after its lifetime.
    pub fn retire(&mut self, p: &Place) -> Result<()> {
        ensure!(
            p.projection.is_empty() && p.local != 0,
            "unsupported projected or return-place drop"
        );
        let ty = self.types.get(p.local).context("invalid drop local")?;
        ensure!(retirable(ty), "unsupported destructor for {ty:?}");
        ensure!(self.read(p)?.owned_ty()? == *ty, "invalid drop type");
        self.slots[p.local] = Value::Uninit;
        Ok(())
    }

    pub fn operand(&mut self, op: &Operand) -> Result<Value> {
        match op {
            Operand::Copy(p) => self.read(p),
            Operand::Move(p) => {
                let addr = self.resolve(p, true)?;
                let v = self.load(&addr)?;
                self.store(&addr, Value::Uninit)?;
                Ok(v)
            }
            Operand::Const(s, ty @ Ty::Int(name)) => Ok(Value::Scalar(
                bounds(name, self.pointer_width)?.literal(s)?,
                ty.clone(),
            )),
            Operand::Const(s, Ty::Bool) => Ok(Value::Scalar(Expr::Bool(s.parse()?), Ty::Bool)),
            Operand::Const(s, Ty::Unit) if s == "()" => Ok(Value::Unit),
            Operand::Const(_, ty) => bail!("unsupported constant type {ty:?}"),
        }
    }

    pub fn discriminant(&self, krate: &Crate, p: &Place) -> Result<Value> {
        let Value::Enum(Ty::Adt(name), tag, _) = self.read(p)? else {
            bail!("expected enum discriminant")
        };
        Ok(Value::Scalar(
            tag,
            adt(krate, &name)?.discriminant_ty.clone(),
        ))
    }

    pub fn field(&self, krate: &Crate, value: &Value, name: &str) -> Result<Value> {
        let Value::Product(ty, fields) = self.deref(value)? else {
            bail!("expected a tuple or struct")
        };
        let i = match ty {
            Ty::Tuple(_) => name.parse::<usize>().context("expected tuple index")?,
            Ty::Adt(id) => adt(krate, &id)?.variants[0]
                .fields
                .iter()
                .position(|(n, _)| n == name)
                .with_context(|| format!("unknown field {name} in {id}"))?,
            _ => bail!("expected a tuple or struct"),
        };
        fields.get(i).cloned().context("invalid field")
    }

    /// Specification indexing requires a separate bounds check by the caller.
    pub fn index(&self, v: &Value, i: Expr) -> Result<Value> {
        let Value::Product(Ty::Array(..), values) = self.deref(v)? else {
            bail!("expected fixed array, use .get(i).unwrap_or(default) on a slice or vector")
        };
        if let Expr::Int(n) = i {
            values
                .get(usize::try_from(n)?)
                .cloned()
                .context("invalid array index")
        } else {
            select(&values, &i)
        }
    }
}

/// Write exactly one selected scalar, preserving every other element.
fn update(fields: &mut [Value], i: &Expr, new: Value) -> Result<()> {
    ensure!(!fields.is_empty(), "index of empty product");
    let (rhs, ty) = new.scalar()?;
    let cost = size(&rhs, 1)? + size(i, 2)? + 3;
    ensure!(
        fields.len() * cost <= MAX_VALUE_NODES,
        "symbolic update size limit"
    );
    for (j, old) in fields.iter_mut().enumerate() {
        let (previous, t) = old.scalar()?;
        ensure!(ty == t, "array element type mismatch");
        let hit = i.clone().binary(Op::Eq, Expr::Int(j as i128));
        *old = Value::Scalar(hit.ite(rhs.clone(), previous), t);
    }
    Ok(())
}

/// Balanced selection keeps expression depth logarithmic in the array size.
/// Only used after a MIR bounds assertion, or an equivalent spec check.
fn select(values: &[Value], index: &Expr) -> Result<Value> {
    fn tree(values: &[Value], offset: usize, index: &Expr) -> Result<(Expr, Ty)> {
        if let [value] = values {
            return value.scalar();
        }
        let middle = values.len() / 2;
        let (a, b) = values.split_at(middle);
        let (left, ty) = tree(a, offset, index)?;
        let (right, other) = tree(b, offset + middle, index)?;
        ensure!(ty == other, "array element type mismatch");
        let first = index
            .clone()
            .binary(Op::Lt, Expr::Int((offset + middle) as i128));
        Ok((first.ite(left, right), ty))
    }
    ensure!(!values.is_empty(), "index of empty array");
    ensure!(
        values.len() * (3 + size(index, 0)?) <= MAX_VALUE_NODES,
        "symbolic array read size limit"
    );
    let (e, ty) = tree(values, 0, index)?;
    size(&e, 0)?;
    Ok(Value::Scalar(e, ty))
}

#[cfg(test)]
mod tests;
