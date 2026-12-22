//! Cut one natural loop at its header. Prove initiation in every entry state,
//! forget the modified values and prove one *arbitrary* iteration. Each back
//! edge must re-establish all invariants and descend in the natural numbers.
use super::{Function, State, local};
use crate::{
    ir::{Expr, Op, Problem, Sort},
    memory::fresh_value,
    mir_data::{Body, Op as Operand, Proj, Rvalue, Term, Ty},
    spec::{Checked, Scope},
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Loop {
    pub header: usize,
    modified: BTreeSet<usize>,
    invariants: Vec<String>,
    decreases: String,
}

fn reach(graph: &[Vec<usize>], start: usize) -> BTreeSet<usize> {
    let mut stack = vec![start];
    let mut seen = BTreeSet::new();
    while let Some(v) = stack.pop() {
        if seen.insert(v) {
            stack.extend_from_slice(&graph[v]);
        }
    }
    seen
}

fn graph(b: &Body) -> Result<Vec<Vec<usize>>> {
    let mut edges = vec![];
    for bb in &b.blocks {
        let next = match &bb.term {
            Term::Goto(n)
            | Term::Assert(_, _, _, n)
            | Term::Call(_, _, _, Some(n))
            | Term::Drop(_, n) => vec![*n],
            Term::Switch(_, arms, other) => arms.iter().map(|(_, n)| *n).chain([*other]).collect(),
            _ => vec![],
        };
        ensure!(
            next.iter().all(|n| *n < b.blocks.len()),
            "invalid successor"
        );
        edges.push(next);
    }
    Ok(edges)
}

fn header(edges: &[Vec<usize>]) -> Result<Option<usize>> {
    ensure!(!edges.is_empty(), "missing control flow");
    let mut color = vec![0; edges.len()];
    let mut found = None;
    let mut stack = vec![(0, false)];
    while let Some((v, exit)) = stack.pop() {
        if exit {
            color[v] = 2;
            continue;
        }
        match color[v] {
            0 => {
                color[v] = 1;
                stack.push((v, true));
                stack.extend(edges[v].iter().map(|n| (*n, false)));
            }
            1 => {
                ensure!(
                    found.is_none_or(|h| h == v),
                    "unsupported multiple loop headers"
                );
                found = Some(v);
            }
            _ => {}
        }
    }
    Ok(found)
}

// Candidates are hints only. Initiation, preservation and strict descent are
// proved with the same engine as explicit annotations.
fn infer(b: &Body, h: usize) -> Option<(String, String)> {
    let mut names = BTreeMap::new();
    for (i, n) in b.local_names.iter().enumerate() {
        if let Some(n) = n {
            names.insert(i, n.clone());
        }
    }
    let get = |op: &Operand, map: &BTreeMap<usize, String>| match op {
        Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => {
            map.get(&p.local).cloned()
        }
        Operand::Const(n, Ty::Int(_)) => Some(n.clone()),
        _ => None,
    };
    for a in &b.blocks[h].assigns {
        if !a.dest.projection.is_empty() {
            continue;
        }
        match &a.value {
            Rvalue::Use(op) => {
                if let Some(name) = get(op, &names) {
                    names.insert(a.dest.local, name);
                }
            }
            Rvalue::Binary(op, x, y) if op == "Lt" || op == "Gt" => {
                let (lo, hi) = if op == "Lt" { (x, y) } else { (y, x) };
                let l = get(lo, &names)?;
                let r = get(hi, &names)?;
                return Some((format!("{l} <= {r}"), format!("math_sub({r},{l})")));
            }
            _ => {}
        }
    }
    None
}

impl Loop {
    pub fn analyze(f: &Function<'_>) -> Result<Option<Self>> {
        let b = f.b;
        let recursive = b
            .blocks
            .iter()
            .any(|bb| matches!(&bb.term,Term::Call(n,..) if n==&b.name));
        let edges = graph(b)?;
        let Some(h) = header(&edges)? else {
            ensure!(
                f.s.loop_invariants.is_empty(),
                "loop invariant without a loop"
            );
            if recursive {
                ensure!(
                    f.s.decreases.len() == 1,
                    "recursive calls require one decreases measure"
                );
            } else {
                ensure!(
                    f.s.decreases.is_empty(),
                    "decreases without recursion or a loop"
                );
            }
            return Ok(None);
        };
        ensure!(
            !recursive,
            "unsupported recursion and loops in one function"
        );
        let mut rev = vec![vec![]; edges.len()];
        for (i, next) in edges.iter().enumerate() {
            for n in next {
                rev[*n].push(i)
            }
        }
        let members = reach(&edges, h)
            .intersection(&reach(&rev, h))
            .copied()
            .collect::<BTreeSet<_>>();
        let mut modified = BTreeSet::new();
        for &i in &members {
            ensure!(
                i == h || (i != 0 && rev[i].iter().all(|n| members.contains(n))),
                "unsupported loop with multiple entries"
            );
            let bb = &b.blocks[i];
            ensure!(
                !matches!(&bb.term, Term::Call(..) | Term::Drop(..)),
                "unsupported call or drop in a loop"
            );
            for a in &bb.assigns {
                ensure!(
                    !matches!(&a.value, Rvalue::Model(kind, _) if kind == "mem_drop"),
                    "unsupported explicit drop in a loop"
                );
                ensure!(
                    !a.dest.projection.contains(&Proj::Deref),
                    "unsupported write through a loan in loop"
                );
                modified.insert(a.dest.local);
            }
        }
        ensure!(
            f.s.decreases.len() <= 1,
            "expected one loop termination measure"
        );
        let mut invariants = f.s.loop_invariants.clone();
        let decreases = if let Some(measure) = f.s.decreases.first() {
            measure.clone()
        } else if let Some((inv, m)) = infer(b, h) {
            if invariants.is_empty() {
                invariants.push(inv)
            }
            m
        } else {
            bail!("unsupported loop: provide #[decreases(...)] and #[loop_invariant(...)]")
        };
        Ok(Some(Self {
            header: h,
            modified,
            invariants,
            decreases,
        }))
    }

    fn evaluate(
        &self,
        f: &Function<'_>,
        st: &State,
        p: &Problem,
    ) -> Result<(Vec<Checked>, Checked)> {
        let scope = Scope {
            krate: f.c,
            body: f.b,
            spec: f.s,
            args: f.entry.inputs(),
            old: &f.entry,
            now: &st.mem,
            result: None,
        };
        let inv = self
            .invariants
            .iter()
            .map(|i| scope.loop_expr(i))
            .collect::<Result<Vec<_>>>()?;
        for claim in &inv {
            ensure!(
                claim.value.sort(&p.vars)? == Sort::Bool,
                "expected boolean invariant"
            )
        }
        let measure = scope.loop_expr(&self.decreases)?;
        ensure!(
            measure.value.sort(&p.vars)? == Sort::Int,
            "expected integer loop measure"
        );
        Ok((inv, measure))
    }

    /// true ends the current path at a proved back edge.
    pub fn cut(&self, f: &Function<'_>, st: &mut State, p: &mut Problem) -> Result<bool> {
        let span = &f.b.blocks[self.header].span;
        let (inv, after) = self.evaluate(f, st, p)?;
        let phase = if st.measure.is_some() {
            "preservation"
        } else {
            "initiation"
        };
        for (i, claim) in inv.into_iter().enumerate() {
            for (kind, e) in claim.clauses(format!("loop {phase}: {}", self.invariants[i])) {
                st.goal(p, span, kind, e)?;
            }
        }
        for g in after.guards {
            st.goal(p, span, format!("definedness: loop measure {phase}"), g)?;
        }
        if let Some(before) = &st.measure {
            st.goal(
                p,
                span,
                "loop measure nonnegative".into(),
                Expr::Int(0).binary(Op::Le, before.clone()),
            )?;
            st.goal(
                p,
                span,
                format!("loop decreases: {}", self.decreases),
                after.value.binary(Op::Lt, before.clone()),
            )?;
            return Ok(true);
        }
        for &i in &self.modified {
            let ty = f.b.locals.get(i).context("invalid modified local")?;
            if matches!(ty, Ty::Ref(..)) {
                ensure!(
                    st.mem.read(&local(i)).is_err(),
                    "unsupported loop-carried reference"
                );
                continue;
            }
            let v = fresh_value(
                f.c,
                ty,
                &format!("loop._{i}"),
                &mut |n, t| p.fresh(n, t),
                &mut st.facts,
            )?;
            st.mem.write(&local(i), v)?;
        }
        let (assumed, measure) = self.evaluate(f, st, p)?;
        // Both the invariant and its definedness are established initially
        // and on every back edge. The same holds for the measure's domain.
        for clause in assumed {
            st.facts.extend(clause.guards);
            st.facts.push(clause.value);
        }
        st.facts.extend(measure.guards);
        st.measure = Some(measure.value);
        Ok(false)
    }
}
