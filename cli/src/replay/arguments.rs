//! Reconstruct the primitive inputs of a model before compiling a harness.
//! Neither arbitrary Rust expressions nor solver identifiers are accepted as
//! argument text. Render punctuation from the compiler's own product shapes.
use super::literal;
use crate::{
    ir::{Expr, Sort},
    memory::Memory,
    mir_data::{Body, Crate, Ty},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Argument {
    Literal(String),
    Array { array: Vec<Argument> },
    Tuple { tuple: Vec<Argument> },
    Shared { shared: Box<Argument> },
}

impl Argument {
    pub fn rust(&self) -> String {
        let items = |args: &[Argument]| args.iter().map(Self::rust).collect::<Vec<_>>().join(", ");
        match self {
            Self::Literal(s) => s.clone(),
            Self::Array { array } => format!("[{}]", items(array)),
            Self::Tuple { tuple } if tuple.len() == 1 => format!("({},)", tuple[0].rust()),
            Self::Tuple { tuple } => format!("({})", items(tuple)),
            Self::Shared { shared } => format!("&{}", shared.rust()),
        }
    }
}

struct Builder<'a> {
    model: &'a BTreeMap<String, String>,
    width: u8,
    remaining: usize,
    values: BTreeMap<String, (Expr, Sort)>,
}

// Validate the element type of empty arrays too. A zero-length array has
// no concrete input leaves to visit during reconstruction.
fn supported(ty: &Ty, depth: usize) -> bool {
    depth <= 16
        && match ty {
            Ty::Bool | Ty::Int(_) | Ty::Unit => true,
            Ty::Tuple(fields) => fields.iter().all(|t| supported(t, depth + 1)),
            Ty::Array(t, n) => *n <= 256 && supported(t, depth + 1),
            Ty::Ref(t, false) if depth == 0 => supported(t, depth + 1),
            _ => false,
        }
}

impl Builder<'_> {
    fn argument(&mut self, ty: &Ty, name: &str) -> Result<Argument> {
        ensure!(self.remaining > 0, "replay argument size limit exceeded");
        self.remaining -= 1;
        Ok(match ty {
            Ty::Int(_) | Ty::Bool => {
                let raw = self
                    .model
                    .get(name)
                    .with_context(|| format!("missing argument {name}"))?;
                let (expr, typed) = literal(ty, raw, self.width)?;
                let sort = expr.sort(&[])?;
                ensure!(
                    self.values.insert(name.to_owned(), (expr, sort)).is_none(),
                    "duplicate model input {name}"
                );
                Argument::Literal(typed)
            }
            Ty::Tuple(fields) => Argument::Tuple {
                tuple: fields
                    .iter()
                    .enumerate()
                    .map(|(i, field)| self.argument(field, &format!("{name}.{i}")))
                    .collect::<Result<_>>()?,
            },
            Ty::Unit => Argument::Tuple { tuple: vec![] },
            Ty::Array(t, n) => Argument::Array {
                array: (0..*n)
                    .map(|i| self.argument(t, &format!("{name}[{i}]")))
                    .collect::<Result<_>>()?,
            },
            Ty::Ref(t, false) => Argument::Shared {
                shared: Box::new(self.argument(t, name)?),
            },
            _ => bail!("unsupported replay input {name}"),
        })
    }
}

pub(super) fn reconstruct(
    c: &Crate,
    b: &Body,
    model: &BTreeMap<String, String>,
    products: bool,
    domain: &mut Vec<Expr>,
) -> Result<(Vec<Argument>, Memory)> {
    let mut builder = Builder {
        model,
        width: c.pointer_width,
        remaining: 1024,
        values: BTreeMap::new(),
    };
    let mut arguments = vec![];
    for (i, name) in b.arg_names.iter().enumerate() {
        let ty = &b.locals[i + 1];
        ensure!(
            supported(ty, 0),
            "unsupported replay input {name} of type {ty:?}"
        );
        ensure!(
            products || matches!(ty, Ty::Int(_) | Ty::Bool),
            "replay of arrays, tuples and shared inputs requires --replay"
        );
        arguments.push(builder.argument(ty, name)?);
    }
    ensure!(
        model.len() == builder.values.len(),
        "unexpected replay model inputs"
    );
    // Reconstruct the contract memory through the same allocator as symbolic
    // execution. Each input must be consumed exactly once at the expected sort.
    // A missing leaf poisons the reconstruction before any code can be run.
    let mut matched = true;
    let mem = Memory::new(
        c,
        b,
        &mut |name, sort| match builder.values.remove(name) {
            Some((expr, actual)) if actual == sort => expr,
            _ => {
                matched = false;
                Expr::Var(usize::MAX)
            }
        },
        domain,
    )?;
    ensure!(
        matched && builder.values.is_empty(),
        "replay input layout mismatch"
    );
    Ok((arguments, mem))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn byte() -> Ty {
        Ty::Int("u8".into())
    }

    #[test]
    fn exactly_representable_shapes_include_empty_and_singleton_structures() {
        let empty = Ty::Array(Box::new(byte()), 0);
        assert!(supported(&empty, 0));
        assert!(supported(&Ty::Unit, 0));
        let singleton = Argument::Tuple {
            tuple: vec![Argument::Literal("-128i8".into())],
        };
        assert_eq!(singleton.rust(), "(-128i8,)");
        assert_eq!(Argument::Tuple { tuple: vec![] }.rust(), "()");
        assert_eq!(Argument::Array { array: vec![] }.rust(), "[]");
        assert!(!supported(
            &Ty::Array(Box::new(Ty::Adt("Unknown".into())), 0),
            0
        ));
        assert!(!supported(&Ty::Array(Box::new(byte()), 257), 0));
        assert!(!supported(&Ty::Ref(Box::new(byte()), true), 0));
        let borrowed = Ty::Ref(Box::new(byte()), false);
        assert!(supported(&borrowed, 0));
        assert!(!supported(&Ty::Tuple(vec![borrowed]), 0));
        let deep = (0..16).fold(byte(), |ty, _| Ty::Tuple(vec![ty]));
        assert!(supported(&deep, 0));
        assert!(!supported(&Ty::Tuple(vec![deep]), 0));
    }

    #[test]
    fn missing_out_of_range_and_nonliteral_models_cannot_be_rendered() {
        for raw in ["256", "-1", "true", "5+3", "1u8); panic!()", "1.0", ""] {
            let model = BTreeMap::from([("v".to_string(), raw.to_string())]);
            let mut b = Builder {
                model: &model,
                width: 64,
                remaining: 1024,
                values: BTreeMap::new(),
            };
            assert!(b.argument(&byte(), "v").is_err(), "{raw}");
            assert!(b.argument(&byte(), "missing").is_err());
        }
        let model = BTreeMap::from([("data[0]".to_string(), "1".to_string())]);
        let mut b = Builder {
            model: &model,
            width: 64,
            remaining: 2,
            values: BTreeMap::new(),
        };
        let input = b.argument(&Ty::Array(Box::new(byte()), 1), "data").unwrap();
        assert_eq!(input.rust(), "[1u8]");
        assert!(b.argument(&Ty::Unit, "marker").is_err());
        assert!(b.argument(&byte(), "data[0]").is_err());
    }
}
