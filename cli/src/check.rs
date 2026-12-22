//! Resolve calls before executing them. A summary is usable only after its
//! defining body and every transitive dependency have succeeded in this run.
use crate::{
    antt, binding,
    cache::Cache,
    diagnostics::{OpenGoal, Report, Status, Trace},
    execute::{self, Registry},
    ir::Problem,
    mir_data::{Body, Crate, Term},
    mode::{Mode, Screening},
    replay,
    smt::{Answer, Solver},
    spec::Specification,
};
use anyhow::{Result, ensure};
mod workspace;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub struct Settings<'a> {
    pub trace: bool,
    pub mode: Mode,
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
        .chain(crate::spec::dependencies(body))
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

struct Query<'a> {
    c: &'a Crate,
    body: &'a Body,
    spec: &'a Specification,
    p: Problem,
    inputs: usize,
    selected: bool,
    answers: Vec<Answer>,
    batch_failures: Option<Vec<usize>>,
}

impl Settings<'_> {
    fn prepare<'a>(
        &self,
        c: &'a Crate,
        reg: &'a Registry<'a>,
        name: &str,
        r: &mut Report,
        selected: bool,
    ) -> Result<Option<Query<'a>>> {
        let (body, spec) = &reg[name];
        let mut flow = self.trace.then(execute::Flow::default);
        let execute::Generated {
            problem: p,
            inputs,
            exit_invariant_goals,
        } = match execute::generate(c, reg, name, self.max_steps, flow.as_mut()) {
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
                return Ok(None);
            }
        };
        let original = self.trace.then(|| p.clone());
        let p = crate::normalize::problem(p)?;
        r.obligations = p.goals.len();
        r.exit_invariant_goals = exit_invariant_goals;
        if let Some(flow) = flow {
            ensure!(flow.paths.len() == p.goals.len(), "missing goal trace");
            r.trace = Some(Box::new(Trace {
                version: 1,
                pointer_width: c.pointer_width,
                body: (*body).clone(),
                inputs,
                problem: original.expect("enabled with flow tracing"),
                normalized: p.clone(),
                flow,
            }));
        }
        ensure!(
            self.cache.is_none() || self.mode == Mode::Fast,
            "solver cache cannot supply a kernel proof"
        );
        if let Some(cache) = &self.cache
            && cache.hit(&p).unwrap_or(false)
        {
            r.cached = true;
            r.set(
                Status::Proven,
                "Reused a successful Z3 check of the identical problem",
            );
            return Ok(None);
        }
        let screen = self.mode != Mode::Strict;
        let (sat, answers) = self.solver.check(&p, screen)?;
        ensure!(
            !screen || answers.len() == p.goals.len(),
            "incomplete solver screening"
        );
        if self.mode == Mode::Hybrid {
            r.screening = Some(Screening::from_answers(&answers));
        }
        match sat {
            Answer::Unsat => {
                r.set(
                    Status::Blocked,
                    "contradictory preconditions, assumptions or input invariants",
                );
                r.code = "PV0006";
                return Ok(None);
            }
            Answer::Unknown => {
                r.set(Status::Unknown, "entry feasibility unchecked");
                return Ok(None);
            }
            Answer::Sat => {}
        }
        Ok(Some(Query {
            c,
            body,
            spec,
            p,
            inputs,
            selected,
            answers,
            batch_failures: None,
        }))
    }

    /// Batching is an optimization only. A timeout, protocol mismatch or
    /// backend error discards the whole batch. No proof is then reused.
    fn batch(&self, queries: &mut [&mut Query<'_>]) {
        if !self.mode.kernel()
            || self.export.is_some()
            || self.against.is_some()
            || queries.len() < 2
        {
            return;
        }
        let problems = queries.iter().map(|q| &q.p).collect::<Vec<_>>();
        let Ok(failures) = antt::batch(&problems, self.antt, self.solver.timeout_ms) else {
            return;
        };
        if failures.len() != problems.len()
            || failures
                .iter()
                .zip(&problems)
                .any(|(ids, p)| ids.iter().any(|&i| i >= p.goals.len()))
        {
            return;
        }
        for (q, ids) in queries.iter_mut().zip(failures) {
            q.batch_failures = Some(ids);
        }
    }

    fn finish(&self, query: Query<'_>, r: &mut Report, features: &[String]) -> Result<()> {
        let Query {
            c,
            body,
            spec: s,
            p,
            inputs,
            selected,
            answers,
            batch_failures,
        } = query;
        let needs_proof = self.mode.needs_proof(&answers);
        if let Some(dir) = self.against.filter(|_| selected) {
            let expected = binding::metadata(c, r, self.source, features)?;
            if let Err(e) = binding::check(dir, &expected, &p) {
                r.set(Status::Blocked, format!("proof binding mismatch: {e:#}"));
                return Ok(());
            }
        }
        let failures = if !needs_proof {
            ensure!(
                batch_failures.is_none() && answers.len() == p.goals.len(),
                "missing or overlapping evidence"
            );
            answers
                .iter()
                .enumerate()
                .filter_map(|(i, v)| (*v != Answer::Unsat).then_some(i))
                .collect::<Vec<_>>()
        } else if let Some(refused) = batch_failures {
            ensure!(
                self.mode.kernel() && self.export.is_none() && self.against.is_none(),
                "invalid proof batch"
            );
            refused
        } else if let Some(dir) = self.against.filter(|_| selected) {
            antt::recheck_against(self.antt, dir, self.solver.timeout_ms, &p)?;
            r.artifact = Some(dir.display().to_string());
            vec![]
        } else {
            antt::prove(
                &p,
                self.antt,
                self.export.filter(|_| selected),
                self.solver.timeout_ms,
            )?
        };
        ensure!(
            failures.iter().all(|i| *i < p.goals.len()),
            "unknown goal index"
        );
        if failures.is_empty() {
            ensure!(needs_proof == self.mode.kernel(), "missing kernel evidence");
            if let Some(dir) = self.export.filter(|_| selected) {
                binding::write(dir, &binding::metadata(c, r, self.source, features)?)?;
                r.artifact = Some(dir.display().to_string());
            }
            r.set(
                Status::Proven,
                if self.mode.kernel() {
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
        // A failing abstract path may choose a callee result which concrete
        // Rust never returns. Try other open goals without repeatedly building
        // the same witness, or attempting an unbounded number of invocations.
        const MODEL_BUDGET: usize = 4;
        let replay = self
            .replay
            .filter(|src| selected || matches!(src, replay::Subject::Standalone { .. }));
        let mut seen = BTreeSet::new();
        let mut candidate = None;
        let mut models = 0;
        let mut limit = false;
        let mut note = None;
        r.span = p.goals[failures[0]].span.clone();
        for index in failures {
            let goal = &p.goals[index];
            r.open_goals.push(OpenGoal {
                index,
                kind: goal.kind.clone(),
                span: goal.span.clone(),
            });
            reasons.push(goal.kind.clone());
            if r.replay.is_some() || (replay.is_none() && candidate.is_some()) {
                continue;
            }
            if models >= MODEL_BUDGET {
                limit = true;
                continue;
            }
            if let Some(values) = self.solver.model(&p, index, answers.get(index).copied())? {
                let mut model = BTreeMap::new();
                for ((key, _), v) in p.vars.iter().take(inputs).zip(values) {
                    model.entry(key.clone()).or_insert(v);
                }
                models += 1;
                if candidate.is_none() {
                    r.span = goal.span.clone();
                    candidate = Some(model.clone());
                }
                if let Some(src) = replay
                    && !goal.kind.starts_with("recursive measure")
                    && !goal.kind.starts_with("loop decreases")
                    && !goal.kind.starts_with("loop measure")
                    && seen.insert(model.clone())
                {
                    match replay::run(src, c, body, s, &model, &self.solver) {
                        Ok(Some(replay)) => {
                            candidate = Some(model);
                            r.span = goal.span.clone();
                            r.replay = Some(replay);
                        }
                        Ok(None) if models == 1 => {
                            note = Some("candidate did not reproduce a contract violation".into())
                        }
                        Err(e) => reasons.push(format!("goal {index} replay unavailable: {e:#}")),
                        Ok(None) => {}
                    }
                }
            }
        }
        r.counterexample = candidate;
        if r.replay.is_some() {
            r.set(Status::Disproven, reasons.join(" · "));
        } else {
            reasons.extend(note);
            if limit {
                reasons.push(format!(
                    "candidate search stopped after {MODEL_BUDGET} models"
                ));
            }
            reasons.push("no confirmed counterexample".into());
            r.set(Status::Unknown, reasons.join(" · "));
        }
        Ok(())
    }
}
