//! Symbolic execution of a small, acyclic subset of rustc's textual MIR.
//! An overflow assertion creates a proof obligation before its success edge.
use crate::contract::Contract;
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::collections::HashMap;

#[derive(Clone)]
enum Value {
    Nat(String),
    Branch(String, String),
    Checked(String, String),
}

#[derive(Clone)]
struct State {
    locals: HashMap<String, Value>,
    facts: Vec<String>,
    seen: Vec<usize>,
}

impl State {
    fn operand(&self, s: &str, c: &Contract) -> Result<String> {
        if let Some(n) = s
            .strip_prefix("const ")
            .and_then(|n| n.strip_suffix(&format!("_{}", c.ty)))
        {
            let n = n.parse::<u64>()?;
            ensure!(n <= c.max, "literal out of range");
            return Ok(n.to_string());
        }
        let place = s
            .strip_prefix("copy ")
            .or_else(|| s.strip_prefix("move "))
            .context("expected copy, move or literal")?;
        if let Some(t) = place
            .strip_prefix('(')
            .and_then(|p| p.strip_suffix(&format!(".0: {})", c.ty)))
            && let Some(Value::Checked(v, _)) = self.locals.get(t)
        {
            return Ok(v.clone());
        }
        match self.locals.get(place) {
            Some(Value::Nat(v)) => Ok(v.clone()),
            _ => bail!("unsupported operand {s}"),
        }
    }
}

pub struct Goal {
    pub kind: String,
    pub facts: Vec<String>,
    pub claim: String,
}

fn blocks<'a>(c: &Contract, mir: &'a str) -> Result<Vec<Vec<&'a str>>> {
    let args = (1..=c.args.len())
        .map(|i| format!("_{i}: {}", c.ty))
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = mir
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .peekable();
    let header = format!("fn {}({args}) -> {} {{", c.name, c.ty);
    ensure!(
        lines.next() == Some(header.as_str()),
        "unexpected MIR signature"
    );
    while let Some(&l) = lines.peek() {
        if l.starts_with("bb") {
            break;
        }
        if let Some((_, ty)) = l.strip_prefix("let ").and_then(|v| v.split_once(": ")) {
            ensure!(
                ty == format!("{};", c.ty) || ty == "bool;" || ty == format!("({}, bool);", c.ty),
                "unsupported local type {ty}"
            );
        } else {
            ensure!(
                l.starts_with("debug ") || l.starts_with("scope ") || l == "}",
                "unsupported MIR declaration {l}"
            );
        }
        lines.next();
    }
    let mut blocks = vec![];
    while let Some(l) = lines.next() {
        if l == "}" {
            ensure!(lines.next().is_none(), "unexpected extra MIR");
            return Ok(blocks);
        }
        ensure!(
            l == format!("bb{}: {{", blocks.len()),
            "unexpected block {l}"
        );
        blocks.push(lines.by_ref().take_while(|l| *l != "}").collect());
    }
    bail!("incomplete MIR")
}

pub fn execute(c: &Contract, mir: &str) -> Result<Vec<Goal>> {
    let blocks = blocks(c, mir)?;
    let mut initial = State {
        locals: HashMap::new(),
        facts: vec![],
        seen: vec![],
    };
    for i in 0..c.args.len() {
        initial
            .locals
            .insert(format!("_{}", i + 1), Value::Nat(format!("x{i}")));
        initial.facts.push(format!("x{i} ≤ {}", c.max));
    }
    initial.facts.extend(c.assumptions.clone());
    let mut work = vec![(0usize, initial)];
    let mut goals = vec![];
    let mut steps = 0;
    let binary = Regex::new(r"^(AddWithOverflow|SubWithOverflow|Le|Lt|Ge|Gt)\((.+), (.+)\)$")?;
    let switch =
        Regex::new(r"^switchInt\((?:copy|move) (_\d+)\) -> \[0: bb(\d+), otherwise: bb(\d+)\];$")?;
    let assertion = Regex::new(
        r#"^assert\(!move \((_[0-9]+)\.1: bool\), "attempt to compute .*", .*\) -> \[success: bb(\d+), unwind continue\];$"#,
    )?;
    while let Some((bb, mut state)) = work.pop() {
        steps += 1;
        ensure!(
            steps <= 512 && !state.seen.contains(&bb),
            "cycle or path limit"
        );
        state.seen.push(bb);
        let (end, body) = blocks
            .get(bb)
            .and_then(|b| b.split_last())
            .context("missing block or terminator")?;
        let mut pending = None;
        for line in body {
            ensure!(pending.is_none(), "expected immediate overflow assertion");
            let (dst, rhs) = line
                .strip_suffix(';')
                .and_then(|s| s.split_once(" = "))
                .context("unsupported statement")?;
            let v = if let Some(m) = binary.captures(rhs) {
                let a = state.operand(&m[2], c)?;
                let b = state.operand(&m[3], c)?;
                ensure!(a.len() + b.len() < 8192, "expression limit");
                match &m[1] {
                    "AddWithOverflow" | "SubWithOverflow" => {
                        pending = Some(dst);
                        if &m[1] == "AddWithOverflow" {
                            Value::Checked(format!("({a} + {b})"), format!("{a} + {b} ≤ {}", c.max))
                        } else {
                            Value::Checked(format!("({a} - {b})"), format!("{b} ≤ {a}"))
                        }
                    }
                    op => {
                        let (l, r) = if op.starts_with('G') { (b, a) } else { (a, b) };
                        if op.ends_with('e') {
                            Value::Branch(format!("{l} ≤ {r}"), format!("{r} < {l}"))
                        } else {
                            Value::Branch(format!("{l} < {r}"), format!("{r} ≤ {l}"))
                        }
                    }
                }
            } else {
                Value::Nat(state.operand(rhs, c)?)
            };
            state.locals.insert(dst.into(), v);
        }
        if let Some(dst) = pending {
            let m = assertion
                .captures(end)
                .context("expected checked arithmetic")?;
            ensure!(&m[1] == dst, "assertion references wrong temporary");
            let Some(Value::Checked(_, claim)) = state.locals.get(dst) else {
                bail!("missing operand")
            };
            goals.push(Goal {
                kind: format!("bb{bb} arithmetic safety"),
                facts: state.facts.clone(),
                claim: claim.clone(),
            });
            work.push((m[2].parse()?, state));
        } else if let Some(m) = switch.captures(end) {
            let Some(Value::Branch(yes, no)) = state.locals.get(&m[1]).cloned() else {
                bail!("non-comparison branch")
            };
            let mut other = state.clone();
            other.facts.push(no);
            state.facts.push(yes);
            work.push((m[2].parse()?, other));
            work.push((m[3].parse()?, state));
        } else if let Some(to) = end
            .strip_prefix("goto -> bb")
            .and_then(|s| s.strip_suffix(';'))
        {
            work.push((to.parse()?, state));
        } else if *end == "return;" {
            let Some(Value::Nat(result)) = state.locals.get("_0") else {
                bail!("missing return value")
            };
            for (i, e) in c.claims.iter().enumerate() {
                goals.push(Goal {
                    kind: format!("bb{bb} ensures #{}", i + 1),
                    facts: state.facts.clone(),
                    claim: c.comparison(e, Some(result))?,
                });
            }
        } else {
            bail!("unsupported MIR terminator {end}")
        }
    }
    ensure!(!goals.is_empty(), "no obligations");
    Ok(goals)
}
