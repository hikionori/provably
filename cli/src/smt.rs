//! Z3 is an explicit solver, and supplies feasibility checks and candidate
//! inputs even when AnTT is selected. Never interpret solver errors as UNSAT.
use crate::{
    ir::{Expr, Op, Problem, Sort},
    process,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fmt::Write as _,
    io::{Seek, Write},
    path::Path,
    process::Command,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Sat,
    Unsat,
    Unknown,
}

pub struct Solver<'a> {
    pub executable: &'a Path,
    pub timeout_ms: u64,
}

// SMT-LIB div rounds differently from Rust on negative inputs. Divide absolute
// values, restore the sign, and reconstruct the remainder from that quotient.
// Division by zero is totalized ONLY in logic. Rust guards are separate VCs.
const HEADER: &str = "
(set-option :print-success false)
(set-option :random-seed 0)
(define-fun mag ((x Int)) Int (ite (< x 0) (- x) x))
(define-fun quot ((x Int) (y Int)) Int
 (ite (= y 0) 0
  (let ((q (div (mag x) (mag y)))) (ite (= (< x 0) (< y 0)) q (- q)))))
(define-fun residue ((x Int) (y Int)) Int (- x (* y (quot x y))))
(define-fun monus ((x Int) (y Int)) Int (ite (< x y) 0 (- x y)))
";

fn render(out: &mut String, e: &Expr) -> Result<()> {
    ensure!(out.len() < 16 * 1024 * 1024, "SMT expression limit");
    match e {
        Expr::Var(i) => write!(out, "v{i}")?,
        Expr::Bool(b) => write!(out, "{b}")?,
        Expr::Int(n) if *n < 0 => write!(out, "(- {})", n.unsigned_abs())?,
        Expr::Int(n) => write!(out, "{n}")?,
        Expr::Not(child) => {
            out.push_str("(not ");
            render(out, child)?;
            out.push(')');
        }
        Expr::Ite(c, a, b) => {
            out.push_str("(ite");
            for x in [c, a, b] {
                out.push(' ');
                render(out, x)?
            }
            out.push(')');
        }
        Expr::Binary(op, a, b) => {
            let symbol = match op {
                Op::Add => "+",
                Op::Sub => "-",
                Op::NatSub => "monus",
                Op::Mul => "*",
                Op::Div => "quot",
                Op::Rem => "residue",
                Op::Eq => "=",
                Op::Lt => "<",
                Op::Le => "<=",
                Op::And => "and",
                Op::Or => "or",
            };
            write!(out, "({symbol} ")?;
            render(out, a)?;
            out.push(' ');
            render(out, b)?;
            out.push(')');
        }
    }
    Ok(())
}

fn start(p: &Problem) -> Result<String> {
    let mut s = HEADER.to_string();
    for (i, (_, sort)) in p.vars.iter().enumerate() {
        writeln!(s, "(declare-const v{i} {sort:?})")?;
    }
    Ok(s)
}

fn query(s: &mut String, facts: &[Expr], claim: Option<&Expr>) -> Result<()> {
    s.push_str("(push)\n");
    for f in facts {
        s.push_str("(assert ");
        render(s, f)?;
        s.push_str(")\n");
    }
    if let Some(e) = claim {
        s.push_str("(assert (not ");
        render(s, e)?;
        s.push_str("))\n");
    }
    s.push_str("(check-sat)\n");
    Ok(())
}

impl Solver<'_> {
    fn invoke(&self, s: &str) -> Result<String> {
        let mut file = tempfile::tempfile()?;
        file.write_all(s.as_bytes())?;
        file.rewind()?;
        let process_time = crate::timing::start("z3");
        let out = process::run(
            Command::new(self.executable)
                .args(["-in", "-smt2"])
                .stdin(file),
            self.timeout_ms,
        )?;
        drop(process_time);
        let text = String::from_utf8(out.stdout)?;
        ensure!(
            out.status.success() && out.stderr.is_empty(),
            "Z3 error {text} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(text)
    }

    pub fn check(&self, p: &Problem, include_goals: bool) -> Result<(Answer, Vec<Answer>)> {
        p.validate()?;
        let mut s = start(p)?;
        query(&mut s, &p.preconditions, None)?;
        s.push_str("(pop)\n");
        if include_goals {
            for goal in &p.goals {
                query(&mut s, &goal.facts, Some(&goal.claim))?;
                s.push_str("(pop)\n");
            }
        }
        let mut answers = self
            .invoke(&s)?
            .lines()
            .map(|l| match l {
                "sat" => Ok(Answer::Sat),
                "unsat" => Ok(Answer::Unsat),
                "unknown" => Ok(Answer::Unknown),
                _ => bail!("invalid Z3 response {l:?}"),
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            answers.len() == 1 + if include_goals { p.goals.len() } else { 0 },
            "missing Z3 verdict"
        );
        Ok((answers.remove(0), answers))
    }

    /// One eval per line avoids parsing arbitrary SMT model definitions.
    pub fn model(
        &self,
        p: &Problem,
        goal: usize,
        screened: Option<Answer>,
    ) -> Result<Option<Vec<String>>> {
        p.validate()?;
        let g = p.goals.get(goal).context("missing goal")?;
        let mut s = start(p)?;
        query(&mut s, &g.facts, Some(&g.claim))?;
        // Never ask for values after UNSAT. A screening answer from the
        // identical query saves a separate probe. The model response itself
        // must still start with SAT and have exactly one value per variable.
        match screened {
            Some(Answer::Sat) => {}
            Some(Answer::Unsat | Answer::Unknown) => return Ok(None),
            None => match self.invoke(&s)?.trim() {
                "sat" => {}
                "unsat" | "unknown" => return Ok(None),
                other => bail!("invalid Z3 model verdict {other:?}"),
            },
        }
        for i in 0..p.vars.len() {
            writeln!(s, "(eval v{i} :completion true)")?;
        }
        let response = self.invoke(&s)?;
        let mut lines = response.lines();
        ensure!(lines.next() == Some("sat"), "inconsistent solver result");
        let mut values = vec![];
        for (_, sort) in &p.vars {
            let l = lines.next().context("incomplete model")?.trim();
            let value = match sort {
                Sort::Bool => l.parse::<bool>()?.to_string(),
                Sort::Int => {
                    let v = if let Some(n) = l.strip_prefix("(- ").and_then(|s| s.strip_suffix(')'))
                    {
                        format!("-{n}")
                    } else {
                        l.to_owned()
                    };
                    if v.starts_with('-') {
                        v.parse::<i128>()?.to_string()
                    } else {
                        v.parse::<u128>()?.to_string()
                    }
                }
            };
            values.push(value);
        }
        ensure!(lines.next().is_none(), "unexpected model output");
        Ok(Some(values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_numerals_are_portable_smt() {
        let mut s = String::new();
        render(&mut s, &Expr::Int(-7).binary(Op::Rem, Expr::Int(3))).unwrap();
        assert_eq!(s, "(residue (- 7) 3)");
    }
}
