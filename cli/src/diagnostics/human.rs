//! Human explanations of verification evidence. Only the caller selects
//! a verdict. Rendering a candidate must never promote it to a witness.
use super::{Report, Status, Trace};
use crate::ir::{Expr, Op};
use std::fmt::{self, Display, Formatter};

fn suggestion(r: &Report) -> &'static str {
    let message = &r.message;
    match r.status {
        Status::Proven => "",
        Status::Disproven if r.replay.as_ref().is_some_and(|w| w.outcome == "panic") => {
            "Check the operation at this location for the replayed inputs. Handle the boundary before executing it."
        }
        Status::Disproven => {
            "Follow the branch taken for these inputs and compare its return value with the postcondition."
        }
        Status::Unknown if message.contains("definedness:") => {
            "The contract may be undefined. Check evaluation order and guard division, remainder or indexing before use."
        }
        Status::Unknown if message.contains("timed out") => {
            "The time limit expired. Retry with a larger --timeout-ms."
        }
        Status::Unknown if message.contains("step limit") || message.contains("path limit") => {
            "The symbolic execution budget ran out. Inspect the control flow or increase --max-steps."
        }
        Status::Unknown if message.contains("loop ") || message.contains("recursive measure") => {
            "Check the invariant at entry and after each update. Every back edge or recursive call must decrease its measure."
        }
        Status::Unknown if r.counterexample.is_some() => {
            "The model may describe an abstract path or call. Check the inputs in a Rust test. Use --replay only on trusted code."
        }
        Status::Unknown => {
            "The proof is incomplete. Use --verbose to inspect the path facts and remaining claims."
        }
        Status::Unsupported
            if ["f16", "f32", "f64", "f128"]
                .iter()
                .any(|ty| message.contains(&format!("type: {ty}"))) =>
        {
            "Floating-point rounding, infinities and NaNs are outside the integer model."
        }
        Status::Unsupported
            if message.contains("no annotated functions")
                || message.contains("missing #[provably::ensures") =>
        {
            "Select an annotated target or add a postcondition to the function you want to verify."
        }
        Status::Unsupported if message.contains("mask") => {
            "Only the documented constant-mask operations are modeled. See docs/BITS.md."
        }
        Status::Unsupported => {
            "Check docs/SUPPORTED_RUST.md for the accepted syntax, types and operations."
        }
        Status::Blocked if r.code == "PV0006" => {
            "No input satisfies all entry conditions. Check the type ranges, preconditions, invariants and trusted assumptions together."
        }
        Status::Blocked if message.contains("callee") => {
            "Verify the named callee first. Include its package when checking a workspace. An unverified contract cannot justify this call."
        }
        Status::Blocked if message.contains("binding mismatch") => {
            "Compare the selected source and contract with the saved proof. Generate fresh evidence for this revision."
        }
        Status::Blocked if message.contains("cycle") => {
            "Only direct recursion with a proved decrease is supported. Check the dependency list for a cycle."
        }
        Status::Blocked | Status::InternalError => {
            "Run cargo provably doctor and check the selected tools. This result provides no proof."
        }
    }
}

pub(super) fn failure(r: &Report) {
    if let Some(model) = &r.counterexample {
        let inputs = model
            .iter()
            .map(|(k, v)| format!("{k} = {v}"))
            .collect::<Vec<_>>()
            .join(", ");
        let inputs = if inputs.is_empty() {
            "(no scalar inputs)"
        } else {
            &inputs
        };
        if let Some(witness) = &r.replay {
            eprintln!("  Replayed inputs · {inputs}");
            if let Some(value) = &witness.value {
                eprintln!("  Compiled Rust returned {value} and violated a postcondition.");
            } else {
                eprintln!("  Compiled Rust panicked.");
            }
            if let Some(expected) = &witness.z3_unique_result {
                eprintln!(
                    "  The only return value satisfying the contract for these inputs is {expected} (Z3)."
                );
            }
        } else {
            eprintln!("  Unconfirmed candidate · {inputs}");
        }
    }
    eprintln!("  {}", suggestion(r));
}

/// Variable numbers disambiguate repeated source names at calls and joins.
struct Formula<'a>(&'a Expr);

impl Display for Formula<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        match self.0 {
            Expr::Var(i) => write!(out, "v{i}"),
            Expr::Int(n) => write!(out, "{n}"),
            Expr::Bool(b) => write!(out, "{b}"),
            Expr::Not(e) => write!(out, "!({})", Self(e)),
            Expr::Ite(c, a, b) => write!(out, "(if {} then {} else {})", Self(c), Self(a), Self(b)),
            Expr::Binary(op, a, b) => {
                let symbol = match op {
                    Op::Add => "+",
                    Op::Sub => "-",
                    Op::NatSub => "nat_sub",
                    Op::Mul => "*",
                    Op::Div => "quot",
                    Op::Rem => "rem",
                    Op::Eq => "==",
                    Op::Lt => "<",
                    Op::Le => "<=",
                    Op::And => "&&",
                    Op::Or => "||",
                };
                if matches!(op, Op::NatSub | Op::Div | Op::Rem) {
                    write!(out, "{symbol}({}, {})", Self(a), Self(b))
                } else {
                    write!(out, "({} {symbol} {})", Self(a), Self(b))
                }
            }
        }
    }
}

pub(super) fn obligations(r: &Report, trace: &Trace) {
    let p = &trace.normalized;
    eprintln!(
        "  Normalized obligations for {} · {}-bit target",
        r.function, trace.pointer_width
    );
    for (i, (name, sort)) in p.vars.iter().enumerate() {
        let role = if i < trace.inputs {
            "input"
        } else {
            "symbolic"
        };
        eprintln!("    v{i} = {name} ({role}, {sort:?})");
    }
    for (i, (g, path)) in p.goals.iter().zip(&trace.flow.paths).enumerate() {
        let tag = if r.open_goals.iter().any(|item| item.index == i) {
            "open "
        } else {
            ""
        };
        let blocks = path
            .iter()
            .map(|bb| format!("bb{bb}"))
            .collect::<Vec<_>>()
            .join(" → ");
        let location = if blocks.is_empty() { "entry" } else { &blocks };
        eprintln!(
            "    {tag}goal {i} · {} · {}:{}:{} · {location}",
            g.kind, g.span.file, g.span.line, g.span.column
        );
        for fact in &g.facts {
            eprintln!("      given {}", Formula(fact));
        }
        eprintln!("      show  {}", Formula(&g.claim));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_truncation_and_mathematical_subtraction() {
        for (op, expected) in [
            (Op::Sub, "(v0 - 1)"),
            (Op::NatSub, "nat_sub(v0, 1)"),
            (Op::Div, "quot(v0, 1)"),
            (Op::Rem, "rem(v0, 1)"),
        ] {
            let e = Expr::Binary(op, Box::new(Expr::Var(0)), Box::new(Expr::Int(1)));
            assert_eq!(Formula(&e).to_string(), expected);
        }
    }
}
