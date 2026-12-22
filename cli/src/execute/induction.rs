//! Cut each natural loop at its header. Prove initiation in every entry state,
//! forget the modified values and prove one *arbitrary* iteration. Each back
//! edge must re-establish all invariants and descend in the natural numbers.
use super::{Function, State, local};
use crate::{
    ir::{Expr, Op, Problem, Sort},
    memory::{fresh_referent, fresh_value},
    mir_data::{Body, Op as Operand, Proj, Rvalue, Term, Ty},
    spec::{Checked, Scope},
};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Loop {
    pub header: usize,
    pub members: BTreeSet<usize>,
    modified: BTreeSet<usize>,
    mutated_inputs: BTreeSet<usize>,
    invariants: Vec<String>,
    decreases: String,
}

#[derive(Clone)]
pub(super) struct Iteration {
    before: Expr,
    pub(super) mutated_inputs: BTreeSet<usize>,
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

/// Iterative DFS records each edge to an active ancestor. Reconstruct
/// natural loops by closing the back-edge sources under predecessors up
/// to the header. Reaching entry on that reverse walk without encountering
/// the header witnesses a path around the proposed induction cut.
fn loops(b: &Body) -> Result<Vec<(usize, BTreeSet<usize>)>> {
    let edges = graph(b)?;
    ensure!(!edges.is_empty(), "missing control flow");
    let mut color = vec![0; edges.len()];
    let mut latches = BTreeMap::<usize, Vec<usize>>::new();
    let mut stack = vec![(0, 0)];
    color[0] = 1;
    while let Some((v, index)) = stack.pop() {
        let Some(&next) = edges[v].get(index) else {
            color[v] = 2;
            continue;
        };
        stack.push((v, index + 1));
        match color[next] {
            0 => {
                color[next] = 1;
                stack.push((next, 0));
            }
            1 => {
                latches.entry(next).or_default().push(v);
                ensure!(latches.len() <= 32, "loop header limit exceeded");
            }
            _ => {}
        }
    }
    let mut predecessors = vec![vec![]; edges.len()];
    for (i, next) in edges.iter().enumerate().filter(|(i, _)| color[*i] != 0) {
        for &n in next {
            predecessors[n].push(i)
        }
    }
    let mut result = Vec::<(usize, BTreeSet<usize>)>::new();
    for (h, mut stack) in latches {
        let mut members = BTreeSet::from([h]);
        while let Some(i) = stack.pop() {
            if members.insert(i) {
                ensure!(i != 0, "unsupported loop with multiple entries");
                stack.extend_from_slice(&predecessors[i]);
            }
        }
        for (_, other) in &result {
            ensure!(
                members.is_disjoint(other)
                    || (members != *other
                        && (members.is_subset(other) || other.is_subset(&members))),
                "unsupported overlapping loops"
            );
        }
        result.push((h, members));
    }
    result.sort_by_key(|(h, _)| {
        let span = &b.blocks[*h].span;
        (span.line, span.column, *h)
    });
    Ok(result)
}

/// Multiple loop sites must be explicit. A typo in a selector must never
/// discard an annotation. Single-loop functions keep the original syntax.
fn distribute(clauses: &[String], count: usize) -> Result<Vec<Vec<String>>> {
    let mut result = vec![vec![]; count];
    for clause in clauses {
        if let syn::Expr::Call(call) = syn::parse_str(clause)?
            && matches!(&*call.func,syn::Expr::Path(p) if p.qself.is_none() && p.path.is_ident("at_loop"))
        {
            ensure!(call.args.len() == 2, "expected at_loop(index, expression)");
            let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Int(n),
                ..
            }) = &call.args[0]
            else {
                bail!("expected an unsigned loop index")
            };
            ensure!(n.suffix().is_empty(), "expected an unsuffixed loop index");
            let id: usize = n.base10_parse()?;
            result
                .get_mut(id)
                .with_context(|| format!("unknown loop index {id}, found {count} loops"))?
                .push(call.args[1].to_token_stream().to_string());
        } else {
            ensure!(
                count == 1,
                "multiple loops require at_loop(index, expression) annotations"
            );
            result[0].push(clause.clone())
        }
    }
    Ok(result)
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
    pub fn analyze(f: &Function<'_>) -> Result<BTreeMap<usize, Self>> {
        let b = f.b;
        let recursive = b
            .blocks
            .iter()
            .any(|bb| matches!(&bb.term,Term::Call(n,..) if n==&b.name));
        let sites = loops(b)?;
        if sites.is_empty() {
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
            return Ok(BTreeMap::new());
        }
        ensure!(
            !recursive,
            "unsupported recursion and loops in one function"
        );
        let clauses = distribute(&f.s.loop_invariants, sites.len())?;
        let measures = distribute(&f.s.decreases, sites.len())?;
        let mut result = BTreeMap::new();
        for (((h, members), invariants), measures) in sites.into_iter().zip(clauses).zip(measures) {
            result.insert(h, Self::site(f, h, members, invariants, measures)?);
        }
        Ok(result)
    }

    fn site(
        f: &Function<'_>,
        h: usize,
        members: BTreeSet<usize>,
        mut invariants: Vec<String>,
        measures: Vec<String>,
    ) -> Result<Self> {
        let b = f.b;
        let mut modified = BTreeSet::new();
        let mut mutated_inputs = BTreeSet::new();
        let mut mutable_call = false;
        let mut write = |dest: &crate::mir_data::Place| -> Result<()> {
            if dest.projection.contains(&Proj::Deref) {
                ensure!(
                    dest.local > 0
                        && dest.local <= b.args
                        && matches!(b.locals[dest.local], Ty::Ref(_, true))
                        && matches!(&dest.projection[..], [Proj::Deref, rest @ ..] if !rest.contains(&Proj::Deref)),
                    "unsupported loop mutation through a temporary or nested loan"
                );
                mutated_inputs.insert(dest.local);
            } else {
                modified.insert(dest.local);
            }
            Ok(())
        };
        for &i in &members {
            let bb = &b.blocks[i];
            match &bb.term {
                Term::Call(name, _, dest, Some(_)) => {
                    let (callee, _) = f.registry.get(name).context("unresolved loop call")?;
                    ensure!(
                        callee.locals[..=callee.args].iter().all(|t| matches!(
                            t,
                            Ty::Int(_)
                                | Ty::Bool
                                | Ty::Unit
                                | Ty::Ref(..)
                                | Ty::Tuple(_)
                                | Ty::Array(..)
                                | Ty::Adt(_)
                        )),
                        "unsupported ownership transfer in loop"
                    );
                    mutable_call |= callee.locals[1..=callee.args]
                        .iter()
                        .any(|ty| matches!(ty, Ty::Ref(_, true)));
                    write(dest)?;
                }
                Term::Drop(..) | Term::Call(..) => {
                    bail!("unsupported drop or diverging call in loop")
                }
                _ => {}
            }
            for a in &bb.assigns {
                ensure!(
                    !matches!(&a.value, Rvalue::Model(kind, _) if kind == "mem_drop"),
                    "unsupported explicit drop in a loop"
                );
                write(&a.dest)?;
            }
        }
        if mutable_call {
            // A temporary may choose among several inputs on different
            // paths. Forget all potential lenders, even for a field write.
            // Execution additionally checks the exact slot at each call.
            mutated_inputs
                .extend((1..=b.args).filter(|i| matches!(b.locals[*i], Ty::Ref(_, true))));
        }
        ensure!(
            modified.is_disjoint(&mutated_inputs),
            "unsupported rebinding of a loop loan"
        );
        ensure!(measures.len() <= 1, "expected one loop termination measure");
        let decreases = if let Some(measure) = measures.into_iter().next() {
            measure
        } else if let Some((inv, m)) = infer(b, h) {
            if invariants.is_empty() {
                invariants.push(inv)
            }
            m
        } else {
            bail!("unsupported loop: provide #[decreases(...)] and #[loop_invariant(...)]")
        };
        Ok(Self {
            header: h,
            members,
            modified,
            mutated_inputs,
            invariants,
            decreases,
        })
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
        let phase = if st.iterations.contains_key(&self.header) {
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
        if let Some(iteration) = st.iterations.get(&self.header) {
            let before = &iteration.before;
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
        for &i in &self.mutated_inputs {
            let reference = st.mem.read(&local(i))?;
            ensure!(
                reference == f.entry.inputs()[i - 1],
                "unsupported rebound loop reference"
            );
            let Ty::Ref(ty, true) = &f.b.locals[i] else {
                bail!("expected mutable loop input")
            };
            let value = fresh_referent(
                f.c,
                ty,
                &format!("loop.*_{i}"),
                &mut |n, t| p.fresh(n, t),
                &mut st.facts,
            )?;
            st.mem.write_ref(&reference, value)?;
        }
        let (assumed, measure) = self.evaluate(f, st, p)?;
        // Both the invariant and its definedness are established initially
        // and on every back edge. The same holds for the measure's domain.
        for clause in assumed {
            st.facts.extend(clause.guards);
            st.facts.push(clause.value);
        }
        st.facts.extend(measure.guards);
        st.iterations.insert(
            self.header,
            Iteration {
                before: measure.value,
                mutated_inputs: self.mutated_inputs.clone(),
            },
        );
        Ok(false)
    }
}
