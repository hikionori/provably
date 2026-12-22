//! Replay a concrete scalar witness against newly compiled checked Rust.
//! A modular model alone is not evidence of a failing Rust execution.
use crate::{
    driver,
    ir::{Expr, Goal, Op, Problem, Sort, bounds},
    memory::{Memory, Value, range},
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
    /// An optional regression oracle for these concrete arguments only.
    /// Computed by Z3 independently of the proof backend.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z3_unique_result: Option<String>,
}

fn literal(ty: &Ty, s: &str, width: u8) -> Result<(Expr, String)> {
    Ok(match ty {
        Ty::Bool => (Expr::Bool(s.parse()?), s.to_string()),
        Ty::Int(n) => (bounds(n, width)?.literal(s)?, format!("{s}{n}")),
        _ => bail!("replay requires scalar arguments and return"),
    })
}

/// For a replayed input, look for one well-typed output satisfying all
/// postconditions, then refute every distinct output under the same facts.
/// This query uses no path facts or implementation result from the failed VC.
fn unique_result(scope: &Scope<'_>, entry: &[Expr], solver: &Solver<'_>) -> Result<Option<String>> {
    if scope.spec.ensures.is_empty() {
        return Ok(None);
    }
    let ty = &scope.body.locals[0];
    let sort = match ty {
        Ty::Int(_) => Sort::Int,
        Ty::Bool => Sort::Bool,
        _ => return Ok(None),
    };
    let mut p = Problem {
        preconditions: entry.to_vec(),
        ..Problem::default()
    };
    let output = p.fresh("result", sort);
    let width = scope.krate.pointer_width;
    p.preconditions.push(range(ty, width, output.clone())?);
    let value = Value::Scalar(output.clone(), ty.clone());
    let post = Scope {
        result: Some(&value),
        ..*scope
    };
    p.preconditions
        .extend(post.exit()?.into_iter().map(|(_, e)| e));
    p.goals.push(Goal {
        kind: "regression output".to_string(),
        facts: p.preconditions.clone(),
        claim: Expr::Bool(false),
        span: scope.body.span.clone(),
    });
    let Some(model) = solver.model(&p, 0)? else {
        return Ok(None);
    };
    let [candidate] = model.as_slice() else {
        bail!("expected exactly one regression output")
    };
    let (expr, text) = literal(ty, candidate, width)?;
    p.goals[0].claim = output.binary(Op::Eq, expr);
    let (feasible, alternatives) = solver.check(&p, true)?;
    Ok((feasible == Answer::Sat && alternatives == [Answer::Unsat]).then_some(text))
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
        z3_unique_result: None,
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
    // Undefined logical expressions do not establish a violation of Rust.
    // Check every exit guard before considering any concrete claim.
    let entry_len = p.preconditions.len();
    let (guards, claims): (Vec<_>, Vec<_>) = claims
        .into_iter()
        .partition(|(kind, _)| kind.starts_with("definedness: "));
    if claims.is_empty() {
        return Ok(None);
    }
    p.preconditions.extend(guards.into_iter().map(|(_, e)| e));
    for (kind, claim) in claims {
        p.goals.push(Goal {
            kind,
            claim,
            facts: p.preconditions.clone(),
            span: b.span.clone(),
        });
    }
    let (feasible, answers) = solver.check(&p, true)?;
    if feasible != Answer::Sat || !answers.contains(&Answer::Sat) {
        return Ok(None);
    }
    // An inconclusive or failed optional query cannot invalidate the observed
    // violation or authorize an assertion about the corrected output.
    if let Ok(Some(expected)) = unique_result(&scope, &p.preconditions[..entry_len], solver)
        && replay.value.as_ref() != Some(&expected)
    {
        replay.z3_unique_result = Some(expected);
    }
    Ok(Some(replay))
}
