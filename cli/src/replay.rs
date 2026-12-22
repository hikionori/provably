//! Replay a concrete scalar witness against newly compiled checked Rust.
//! A modular model alone is not evidence of a failing Rust execution.
use crate::{
    driver,
    ir::{Expr, Goal, Problem, bounds},
    memory::{Memory, Value},
    mir_data::{Body, Crate, Ty},
    process,
    smt::{Answer, Solver},
    spec::{Scope, Specification},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, fs, process::Command};

#[derive(Debug, Serialize)]
pub struct Replay {
    pub arguments: Vec<String>,
    pub outcome: &'static str,
    pub value: Option<String>,
}

fn literal(ty: &Ty, s: &str, width: u8) -> Result<(Expr, String)> {
    Ok(match ty {
        Ty::Bool => (Expr::Bool(s.parse()?), s.to_string()),
        Ty::Int(n) => (bounds(n, width)?.literal(s)?, format!("{s}{n}")),
        _ => bail!("replay requires scalar arguments and return"),
    })
}

#[derive(Clone, Copy)]
pub enum Subject<'a> {
    Standalone(&'a str),
    Cargo(&'a crate::project::Options),
}

pub fn run(
    subject: Subject<'_>,
    c: &Crate,
    b: &Body,
    s: &Specification,
    model: &BTreeMap<String, String>,
    solver: &Solver<'_>,
) -> Result<Option<Replay>> {
    ensure!(
        matches!(b.locals[0], Ty::Bool | Ty::Int(_)),
        "replay requires a scalar free function"
    );
    let mut arguments = vec![];
    let mut values = BTreeMap::new();
    for (i, name) in b.arg_names.iter().enumerate() {
        ensure!(
            matches!(b.locals[i + 1], Ty::Int(_) | Ty::Bool),
            "replay requires scalar inputs, {name} has type {:?}",
            b.locals[i + 1]
        );
        let (e, lit) = literal(
            &b.locals[i + 1],
            model.get(name).context("missing argument")?,
            c.pointer_width,
        )?;
        arguments.push(lit);
        values.insert(name.to_owned(), e);
    }
    let tmp = tempfile::tempdir()?;
    let mut rustc = Command::new("rustup");
    rustc.current_dir(tmp.path()).args([
        "run",
        driver::TOOLCHAIN,
        "rustc",
        "--edition=2024",
        "-Coverflow-checks=yes",
    ]);
    let (src, callable) = match subject {
        Subject::Standalone(src) => {
            ensure!(
                !b.name.contains("::") && b.name != "main",
                "standalone replay requires a root free function"
            );
            // Rustc drops raw identifier prefixes from definition paths.
            let name = b.name.strip_prefix("r#").unwrap_or(&b.name);
            (src, format!("r#{name}"))
        }
        Subject::Cargo(options) => (
            "",
            crate::cargo_replay::link(options, c, b, &mut rustc, tmp.path(), solver.timeout_ms)?,
        ),
    };
    let main = format!(
        r#"
fn main() {{
    match ::std::panic::catch_unwind(|| {}({})) {{
        Ok(v) => ::std::println!("{{}}", v),
        Err(_) => ::std::println!("panic"),
    }}
}}"#,
        callable,
        arguments.join(", ")
    );
    fs::write(tmp.path().join("replay.rs"), format!("{src}\n{main}"))?;
    let build = process::run(rustc.args(["replay.rs", "-o", "replay"]), solver.timeout_ms)?;
    ensure!(
        build.status.success(),
        "Rust replay failed to compile: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let out = process::run(
        Command::new(tmp.path().join("replay")).current_dir(tmp.path()),
        solver.timeout_ms,
    )?;
    ensure!(
        out.status.success(),
        "Rust replay did not terminate normally"
    );
    let text = std::str::from_utf8(&out.stdout)?.trim();
    let mut p = Problem::default();
    let mem = Memory::new(
        c,
        b,
        &mut |name, _| values[name].clone(),
        &mut p.preconditions,
    )?;
    let scope = Scope {
        krate: c,
        body: b,
        spec: s,
        args: mem.inputs(),
        old: &mem,
        now: &mem,
        result: None,
    };
    p.preconditions
        .extend(scope.entry()?.into_iter().map(|(_, e)| e));
    let mut replay = Replay {
        arguments,
        outcome: "panic",
        value: None,
    };
    let claims = if text == "panic" {
        vec![("panic".to_owned(), Expr::Bool(false))]
    } else {
        let (e, v) = literal(&b.locals[0], text, c.pointer_width)?;
        replay.outcome = "value";
        replay.value = Some(v);
        let result = Value::Scalar(e, b.locals[0].clone());
        Scope {
            result: Some(&result),
            ..scope
        }
        .exit()?
    };
    for (kind, claim) in claims {
        p.goals.push(Goal {
            kind,
            claim,
            facts: p.preconditions.clone(),
            span: b.span.clone(),
        });
    }
    let (feasible, answers) = solver.check(&p, true)?;
    Ok((feasible == Answer::Sat && answers.contains(&Answer::Sat)).then_some(replay))
}
