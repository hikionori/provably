//! Resolve calls before executing them. A summary is usable only after its
//! defining body and every transitive dependency have succeeded in this run.
use crate::{
    antt, binding,
    cache::Cache,
    diagnostics::{Report, Status},
    execute::{self, Registry},
    mir_data::{Body, Crate, Term},
    replay,
    smt::{Answer, Solver},
    spec::Specification,
};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub struct Settings<'a> {
    pub backend: &'a str,
    pub solver: Solver<'a>,
    pub antt: &'a Path,
    pub max_steps: usize,
    pub source: Option<&'a str>,
    pub replay: Option<replay::Subject<'a>>,
    pub cache: Option<Cache>,
    pub export: Option<&'a Path>,
    pub against: Option<&'a Path>,
}

fn dependencies(body: &Body) -> BTreeSet<String> {
    body.blocks
        .iter()
        .filter_map(|bb| match &bb.term {
            Term::Call(name, ..) if name != execute::PANIC => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn tool_error(r: &mut Report, e: anyhow::Error) {
    let message = format!("{e:#}");
    let status = if message.contains("timed out") || message.contains("limit exceeded") {
        Status::Unknown
    } else if message.contains("unsupported") {
        Status::Unsupported
    } else if message.contains("cannot run") || message.contains("cannot locate") {
        Status::Blocked
    } else {
        Status::InternalError
    };
    r.set(status, message);
}

impl Settings<'_> {
    fn prove(
        &self,
        c: &Crate,
        reg: &Registry<'_>,
        name: &str,
        r: &mut Report,
        export: bool,
    ) -> Result<()> {
        let (body, s) = &reg[name];
        let (p, inputs) = match execute::generate(c, reg, name, self.max_steps) {
            Ok(p) => p,
            Err(e) => {
                let reason = format!("{e:#}");
                r.set(
                    if reason.contains("limit exceeded") {
                        Status::Unknown
                    } else {
                        Status::Unsupported
                    },
                    reason,
                );
                return Ok(());
            }
        };
        r.obligations = p.goals.len();
        if let Some(cache) = &self.cache
            && cache.hit(&p).unwrap_or(false)
        {
            r.cached = true;
            r.set(
                Status::Proven,
                "Reused a successful Z3 check of the identical problem",
            );
            return Ok(());
        }
        let (sat, answers) = self.solver.check(&p, self.backend == "z3")?;
        match sat {
            Answer::Unsat => {
                r.set(
                    Status::Blocked,
                    "contradictory preconditions, assumptions or input invariants",
                );
                r.code = "PV0006";
                return Ok(());
            }
            Answer::Unknown => {
                r.set(Status::Unknown, "entry feasibility unchecked");
                return Ok(());
            }
            Answer::Sat => {}
        }
        let failures = if let Some(dir) = self.against.filter(|_| export) {
            let expected = binding::metadata(c, r, self.source)?;
            if let Err(e) = binding::check(dir, &expected, &p) {
                r.set(Status::Blocked, format!("proof binding mismatch: {e:#}"));
                return Ok(());
            }
            antt::recheck(self.antt, dir, self.solver.timeout_ms)?;
            r.artifact = Some(dir.display().to_string());
            vec![]
        } else if self.backend == "antt" {
            antt::prove(
                &p,
                self.antt,
                self.export.filter(|_| export),
                self.solver.timeout_ms,
            )?
        } else {
            answers
                .iter()
                .enumerate()
                .filter_map(|(i, v)| (*v != Answer::Unsat).then_some(i))
                .collect::<Vec<_>>()
        };
        if failures.is_empty() {
            if let Some(dir) = self.export.filter(|_| export) {
                binding::write(dir, &binding::metadata(c, r, self.source)?)?;
                r.artifact = Some(dir.display().to_string());
            }
            r.set(
                Status::Proven,
                if self.backend == "antt" {
                    "AnTT and antt-core accepted every goal"
                } else {
                    "Z3 refuted every negated goal"
                },
            );
            if let Some(cache) = &self.cache
                && let Err(e) = cache.store(&p)
            {
                eprintln!("cache write skipped: {e:#}")
            }
            return Ok(());
        }
        let mut reasons = vec![];
        let mut status = Status::Unknown;
        r.span = p.goals[failures[0]].span.clone();
        for index in failures {
            let goal = &p.goals[index];
            reasons.push(goal.kind.clone());
            if r.counterexample.is_some() || answers.get(index) == Some(&Answer::Unknown) {
                continue;
            }
            if let Some(values) = self.solver.model(&p, index)? {
                let mut model = BTreeMap::new();
                for ((key, _), v) in p.vars.iter().take(inputs).zip(values) {
                    model.entry(key.clone()).or_insert(v);
                }
                r.span = goal.span.clone();
                if let Some(src) = self.replay
                    && !goal.kind.starts_with("recursive measure")
                    && !goal.kind.starts_with("loop decreases")
                    && !goal.kind.starts_with("loop measure")
                {
                    match replay::run(src, c, body, s, &model, &self.solver) {
                        Ok(Some(replay)) => {
                            status = Status::Disproven;
                            r.replay = Some(replay)
                        }
                        Ok(None) => {
                            reasons.push("candidate did not reproduce a contract violation".into())
                        }
                        Err(e) => reasons.push(format!("replay unavailable: {e:#}")),
                    }
                }
                r.counterexample = Some(model);
            }
        }
        if status == Status::Unknown {
            reasons.push("no confirmed counterexample".into())
        }
        r.set(status, reasons.join(" · "));
        Ok(())
    }

    pub fn verify(&self, c: &Crate, prefix: &str, selection: Option<&str>) -> Result<Vec<Report>> {
        let mut bodies = BTreeMap::new();
        for b in &c.bodies {
            ensure!(
                bodies.insert(b.name.as_str(), b).is_none(),
                "duplicate function identity {}",
                b.name
            );
        }
        let mut wanted: BTreeSet<_> = bodies
            .iter()
            .filter(|(name, b)| match selection {
                Some(s) => **name == s,
                None => b.docs.iter().any(|d| d.starts_with("provably:")),
            })
            .map(|(name, _)| name.to_string())
            .collect();
        let mut queue = wanted.iter().cloned().collect::<Vec<_>>();
        while let Some(name) = queue.pop() {
            for d in dependencies(bodies[name.as_str()]) {
                if bodies.contains_key(d.as_str()) && wanted.insert(d.clone()) {
                    queue.push(d)
                }
            }
        }
        ensure!(
            !wanted.is_empty(),
            "no annotated functions in selected target {prefix}"
        );
        let mut registry = Registry::new();
        let mut reports = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for name in wanted {
            let b = bodies[name.as_str()];
            let mut r = Report::new(format!("{prefix}{name}"), b.span.clone(), self.backend);
            let mut deps = dependencies(b);
            r.dependencies = deps.iter().map(|d| format!("{prefix}{d}")).collect();
            match Specification::extract(c, b) {
                Err(e) => {
                    r.set(Status::Unsupported, format!("{e:#}"));
                    reports.insert(name, r);
                }
                Ok(s) => {
                    if s.decreases.len() == 1 {
                        deps.remove(&name);
                    }
                    r.assumptions = s.requires.iter().chain(&s.assumes).cloned().collect();
                    r.specification = s.clone();
                    registry.insert(name.clone(), (b, s));
                    pending.insert(name, (deps, r));
                }
            }
        }
        while !pending.is_empty() {
            let mut ready = vec![];
            for (name, (deps, _)) in &pending {
                if deps.iter().all(|d| !pending.contains_key(d)) {
                    ready.push(name.clone())
                }
            }
            if ready.is_empty() {
                for (name, (_, mut r)) in pending {
                    r.set(
                        Status::Blocked,
                        "recursive dependency cycle or dependency on a cycle",
                    );
                    reports.insert(name, r);
                }
                break;
            }
            let batch = ready
                .into_iter()
                .map(|n| {
                    let (deps, r) = pending.remove(&n).unwrap();
                    (n, deps, r)
                })
                .collect::<Vec<_>>();
            let finished = batch
                .into_par_iter()
                .map(|(name, deps, mut r)| {
                    if let Some(dep) = deps
                        .iter()
                        .find(|d| reports.get(*d).is_none_or(|r| r.status != Status::Proven))
                    {
                        r.set(
                            Status::Blocked,
                            format!("unsupported or unverified callee {dep}"),
                        );
                    } else if let Err(e) = self.prove(
                        c,
                        &registry,
                        &name,
                        &mut r,
                        selection.is_none_or(|s| s == name),
                    ) {
                        tool_error(&mut r, e);
                    }
                    (name, r)
                })
                .collect::<Vec<_>>();
            reports.extend(finished);
        }
        Ok(c.bodies
            .iter()
            .filter_map(|b| reports.remove(&b.name))
            .collect())
    }
}
