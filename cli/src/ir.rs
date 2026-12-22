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

pub fn bounds(name: &str, pointer_width: u8) -> Result<(i128, i128)> {
    let bits = match name {
        "usize" | "isize" => pointer_width,
        "i8" | "u8" => 8,
        "i16" | "u16" => 16,
        "i32" | "u32" => 32,
        "i64" | "u64" => 64,
        _ => bail!("unsupported integer type {name}"),
    };
    ensure!(
        matches!(bits, 8 | 16 | 32 | 64),
        "unsupported target width {bits}"
    );
    Ok(if name.starts_with('i') {
        let half = 1i128 << (bits - 1);
        (-half, half - 1)
    } else {
        (0, (1i128 << bits) - 1)
    })
}

impl Expr {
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
        assert_eq!(bounds("usize", 32).unwrap(), (0, 4294967295));
        assert_eq!(
            bounds("isize", 64).unwrap(),
            (i64::MIN as i128, i64::MAX as i128)
        );
        assert_eq!(bounds("u64", 32).unwrap(), (0, u64::MAX as i128));
        assert!(bounds("u128", 64).is_err());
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
