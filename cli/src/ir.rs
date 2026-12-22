//! Mathematical verification conditions. Machine ranges are explicit predicates.
//! No Rust identifiers are interpolated into generated proof terms.
use crate::mir_data::Span;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    Int,
    Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Add,
    Sub,
    NatSub,
    Mul,
    Div,
    Rem,
    Eq,
    Lt,
    Le,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Expr {
    Var(usize),
    Int(i128),
    Bool(bool),
    Not(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Ite(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub kind: String,
    pub facts: Vec<Expr>,
    pub claim: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub vars: Vec<(String, Sort)>,
    pub goals: Vec<Goal>,
    pub preconditions: Vec<Expr>,
}

/// The lower bound may be negative and the upper bound may exceed i128::MAX.
/// A width of 128 also means the modulus cannot itself fit in a u128.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineInt {
    pub bits: u8,
    pub min: i128,
    pub max: u128,
}

impl MachineInt {
    pub fn modulus(self) -> Expr {
        if self.bits == 128 {
            Expr::unsigned(u128::MAX).binary(Op::Add, Expr::Int(1))
        } else {
            Expr::unsigned(1u128 << self.bits)
        }
    }

    pub fn literal(self, s: &str) -> Result<Expr> {
        if s.starts_with('-') {
            let v = s.parse::<i128>()?;
            ensure!(v >= self.min, "constant {s} out of range");
            Ok(Expr::Int(v))
        } else {
            let v = s.parse::<u128>()?;
            ensure!(v <= self.max, "constant {s} out of range");
            Ok(Expr::unsigned(v))
        }
    }

    /// SwitchInt uses two's-complement bits even for negative patterns.
    pub fn pattern(self, raw: u128) -> Result<Expr> {
        ensure!(
            self.bits == 128 || raw < (1u128 << self.bits),
            "switch value out of range"
        );
        if self.min < 0 {
            let shift = 128 - self.bits;
            Ok(Expr::Int(((raw << shift) as i128) >> shift))
        } else {
            Ok(Expr::unsigned(raw))
        }
    }
}

pub fn bounds(name: &str, pointer_width: u8) -> Result<MachineInt> {
    let bits = match name {
        "usize" | "isize" => {
            ensure!(
                matches!(pointer_width, 16 | 32 | 64),
                "unsupported pointer width"
            );
            pointer_width
        }
        "i8" | "u8" => 8,
        "i16" | "u16" => 16,
        "i32" | "u32" => 32,
        "i64" | "u64" => 64,
        "i128" | "u128" => 128,
        _ => bail!("unsupported integer type {name}"),
    };
    let max = u128::MAX >> (128 - bits);
    Ok(if name.starts_with('i') {
        MachineInt {
            bits,
            min: !((max >> 1) as i128),
            max: max >> 1,
        }
    } else {
        MachineInt { bits, min: 0, max }
    })
}

impl Expr {
    pub fn decimal(s: &str) -> Result<Self> {
        Ok(if s.starts_with('-') {
            Self::Int(s.parse()?)
        } else {
            Self::unsigned(s.parse()?)
        })
    }

    pub fn unsigned(v: u128) -> Self {
        // Decompose constants above the signed boundary into a sum of
        // representable integers, keeping the proof language unchanged.
        if v <= i128::MAX as u128 {
            Self::Int(v as i128)
        } else {
            Self::Int(i128::MAX)
                .binary(Op::Add, Self::Int(1))
                .binary(Op::Add, Self::Int((v - (1u128 << 127)) as i128))
        }
    }

    pub fn binary(self, op: Op, rhs: Self) -> Self {
        use Op::*;
        match (&self, op, &rhs) {
            (Self::Int(a), Eq, Self::Int(b)) => Self::Bool(a == b),
            (Self::Bool(a), Eq, Self::Bool(b)) => Self::Bool(a == b),
            (Self::Int(a), Lt, Self::Int(b)) => Self::Bool(a < b),
            (Self::Int(a), Le, Self::Int(b)) => Self::Bool(a <= b),
            _ => Self::Binary(op, Box::new(self), Box::new(rhs)),
        }
    }

    pub fn negate(self) -> Self {
        match self {
            Self::Bool(b) => Self::Bool(!b),
            _ => Self::Not(Box::new(self)),
        }
    }

    pub fn ite(self, yes: Self, no: Self) -> Self {
        match self {
            Self::Bool(true) => yes,
            Self::Bool(false) => no,
            _ => Self::Ite(Box::new(self), Box::new(yes), Box::new(no)),
        }
    }

    pub fn sort(&self, vars: &[(String, Sort)]) -> Result<Sort> {
        let mut left = 32768;
        self.check(vars, 0, &mut left)
    }

    fn check(&self, vars: &[(String, Sort)], depth: usize, left: &mut usize) -> Result<Sort> {
        use Sort::*;
        ensure!(depth < 160 && *left > 0, "expression limit exceeded");
        *left -= 1;
        let mut child = |e: &Expr| e.check(vars, depth + 1, left);
        Ok(match self {
            Self::Var(i) => {
                vars.get(*i)
                    .ok_or_else(|| anyhow::anyhow!("unbound variable {i}"))?
                    .1
            }
            Self::Int(_) => Int,
            Self::Bool(_) => Bool,
            Self::Not(x) => {
                ensure!(child(x)? == Bool, "expected boolean");
                Bool
            }
            Self::Binary(op, x, y) => {
                let l = child(x)?;
                ensure!(l == child(y)?, "mismatched operands");
                match op {
                    Op::Eq => Bool,
                    Op::And | Op::Or => {
                        ensure!(l == Bool, "expected boolean operands");
                        Bool
                    }
                    Op::Lt | Op::Le => {
                        ensure!(l == Int, "expected integer comparison");
                        Bool
                    }
                    _ => {
                        ensure!(l == Int, "expected integer operands");
                        Int
                    }
                }
            }
            Self::Ite(c, x, y) => {
                ensure!(child(c)? == Bool, "expected boolean condition");
                let s = child(x)?;
                ensure!(s == child(y)?, "mismatched branches");
                s
            }
        })
    }
}

impl Problem {
    pub fn fresh(&mut self, name: &str, sort: Sort) -> Expr {
        let i = self.vars.len();
        self.vars.push((name.to_string(), sort));
        Expr::Var(i)
    }

    pub fn validate(&self) -> Result<()> {
        let _timer = crate::timing::start("validation");
        ensure!(!self.goals.is_empty(), "missing proof obligations");
        for e in self.preconditions.iter().chain(
            self.goals
                .iter()
                .flat_map(|g| g.facts.iter().chain([&g.claim])),
        ) {
            ensure!(e.sort(&self.vars)? == Sort::Bool, "expected a proposition");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn target_ranges() {
        assert_eq!(bounds("usize", 32).unwrap().max, u32::MAX as u128);
        assert_eq!(bounds("isize", 64).unwrap().min, i64::MIN as i128);
        assert_eq!(bounds("u64", 32).unwrap().max, u64::MAX as u128);
        assert_eq!(bounds("i128", 32).unwrap().min, i128::MIN);
        assert_eq!(bounds("u128", 64).unwrap().max, u128::MAX);
        assert!(bounds("usize", 128).is_err());
        for i in 0..=255 {
            assert_eq!(
                bounds("i8", 32).unwrap().pattern(i).unwrap(),
                Expr::Int((i as i8) as i128)
            );
        }
        assert_eq!(
            bounds("i128", 32).unwrap().pattern(u128::MAX).unwrap(),
            Expr::Int(-1)
        );
        assert!(bounds("u8", 64).unwrap().pattern(256).is_err());
        assert!(
            bounds("i128", 64)
                .unwrap()
                .literal(&u128::MAX.to_string())
                .is_err()
        );
        assert!(bounds("u128", 64).unwrap().literal("-1").is_err());
    }
    #[test]
    fn reject_ill_sorted_proofs() {
        assert!(Problem::default().validate().is_err());
        assert!(Expr::Var(0).sort(&[]).is_err());
        assert!(
            Expr::Int(0)
                .binary(Op::Eq, Expr::Bool(false))
                .sort(&[])
                .is_err()
        );
        assert!(
            Expr::Int(1)
                .ite(Expr::Int(0), Expr::Int(2))
                .sort(&[])
                .is_err()
        );
    }
}
