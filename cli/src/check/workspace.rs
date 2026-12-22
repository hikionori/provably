//! A report is identified by its compiler capture and its local definition.
//! Keep import resolution separate from human names. An unbound edge still
//! appears in diagnostics and has no corresponding successful report.
use super::{Settings, dependencies, tool_error};
use crate::{
    diagnostics::{Report, Status},
    execute::Registry,
    mir_data::{Body, Crate},
    project::linkage,
    spec::Specification,
};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

type Key = (usize, String);
type Targets = [(String, Crate)];

struct Graph<'a> {
    targets: &'a Targets,
    imports: Vec<linkage::Imports>,
    bodies: BTreeMap<Key, &'a Body>,
}

impl<'a> Graph<'a> {
    fn new(targets: &'a Targets) -> Result<Self> {
        let imports = linkage::resolve(targets)?;
        ensure!(imports.len() == targets.len(), "incomplete target linkage");
        let mut bodies = BTreeMap::new();
        let mut identities = BTreeSet::new();
        for (i, (prefix, c)) in targets.iter().enumerate() {
            for b in &c.bodies {
                let id = format!("{prefix}{}", b.name);
                ensure!(
                    identities.insert(id.clone()),
                    "duplicate function identity {id}"
                );
                ensure!(!imports[i].contains_key(&b.name), "ambiguous import {id}");
                bodies.insert((i, b.name.clone()), b);
            }
        }
        Ok(Self {
            targets,
            imports,
            bodies,
        })
    }

    fn label(&self, (i, name): &Key) -> String {
        format!("{}{name}", self.targets[*i].0)
    }

    fn edges(&self, key: &Key) -> BTreeSet<Key> {
        dependencies(self.bodies[key])
            .into_iter()
            .map(|name| {
                self.imports[key.0]
                    .get(&name)
                    .cloned()
                    .unwrap_or((key.0, name))
            })
            .collect()
    }

    fn roots(&self, selected: &[(usize, Option<&str>)]) -> BTreeSet<Key> {
        let mut roots = BTreeSet::new();
        for &(i, filter) in selected {
            for b in &self.targets[i].1.bodies {
                if match filter {
                    Some(name) => b.name == name,
                    None => b.docs.iter().any(|d| d.starts_with("provably:")),
                } {
                    roots.insert((i, b.name.clone()));
                }
            }
        }
        roots
    }

    fn reachable(&self, roots: &BTreeSet<Key>) -> BTreeSet<Key> {
        let mut wanted = roots.clone();
        let mut queue = roots.iter().cloned().collect::<Vec<_>>();
        while let Some(key) = queue.pop() {
            for dep in self.edges(&key) {
                if self.bodies.contains_key(&dep) && wanted.insert(dep.clone()) {
                    queue.push(dep);
                }
            }
        }
        wanted
    }
}

impl Settings<'_> {
    pub fn verify(
        &self,
        targets: &Targets,
        features: &[Vec<String>],
        selected: &[(usize, Option<&str>)],
    ) -> Result<Vec<Vec<Report>>> {
        ensure!(features.len() == targets.len(), "missing target features");
        let graph = Graph::new(targets)?;
        let roots = graph.roots(selected);
        let mut registries = vec![Registry::new(); targets.len()];
        let mut reports = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for key in graph.reachable(&roots) {
            let b = graph.bodies[&key];
            let mut r = Report::new(graph.label(&key), b.span.clone(), self.mode);
            let mut deps = graph.edges(&key);
            r.dependencies = deps.iter().map(|d| graph.label(d)).collect();
            match Specification::extract(&targets[key.0].1, b) {
                Err(e) => {
                    r.set(Status::Unsupported, format!("{e:#}"));
                    reports.insert(key, r);
                }
                Ok(s) => {
                    if s.decreases.len() == 1 {
                        deps.remove(&key);
                    }
                    r.assumptions = s.requires.iter().chain(&s.assumes).cloned().collect();
                    r.specification = s.clone();
                    registries[key.0].insert(key.1.clone(), (b, s));
                    pending.insert(key, (deps, r));
                }
            }
        }

        // Share summaries only under the exact call keys assigned by the
        // compiler. The scheduling gate below still requires a proof from
        // this run before any summary can reach symbolic execution.
        for (i, links) in graph.imports.iter().enumerate() {
            for (call, (callee, id)) in links {
                if let Some(summary) = registries[*callee].get(id).cloned() {
                    ensure!(
                        registries[i].insert(call.clone(), summary).is_none(),
                        "duplicate workspace call {call}"
                    );
                }
            }
        }
        while !pending.is_empty() {
            let ready = pending
                .iter()
                .filter(|(_, (deps, _))| deps.iter().all(|d| !pending.contains_key(d)))
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>();
            if ready.is_empty() {
                for (key, (_, mut r)) in pending {
                    r.set(
                        Status::Blocked,
                        "recursive dependency cycle or dependency on a cycle",
                    );
                    reports.insert(key, r);
                }
                break;
            }
            // Keep memory bounded even for a workspace with thousands of
            // peer functions. No member can depend on another ready member.
            for group in ready.chunks(48) {
                let tasks = group
                    .iter()
                    .map(|key| {
                        let (deps, r) = pending.remove(key).unwrap();
                        (key.clone(), deps, r)
                    })
                    .collect::<Vec<_>>();
                let mut prepared = tasks
                    .into_par_iter()
                    .map(|(key, deps, mut r)| {
                        let query = if let Some(dep) = deps
                            .iter()
                            .find(|d| reports.get(*d).is_none_or(|r| r.status != Status::Proven))
                        {
                            r.set(
                                Status::Blocked,
                                format!("unsupported or unverified callee {}", graph.label(dep)),
                            );
                            None
                        } else {
                            match self.prepare(
                                &targets[key.0].1,
                                &registries[key.0],
                                &key.1,
                                &mut r,
                                roots.contains(&key),
                            ) {
                                Ok(query) => query,
                                Err(e) => {
                                    tool_error(&mut r, e);
                                    None
                                }
                            }
                        };
                        (key, r, query)
                    })
                    .collect::<Vec<_>>();
                self.batch(
                    &mut prepared
                        .iter_mut()
                        .filter_map(|(_, _, q)| q.as_mut())
                        .filter(|q| self.mode.needs_proof(&q.answers))
                        .collect::<Vec<_>>(),
                );
                let finished = prepared
                    .into_par_iter()
                    .map(|(key, mut r, query)| {
                        if let Some(query) = query
                            && let Err(e) = self.finish(query, &mut r, &features[key.0])
                        {
                            tool_error(&mut r, e);
                        }
                        (key, r)
                    })
                    .collect::<Vec<_>>();
                reports.extend(finished);
            }
        }
        ensure!(
            roots.iter().all(|k| reports.contains_key(k)),
            "missing selected verification result"
        );
        let rows = targets
            .iter()
            .enumerate()
            .map(|(i, (_, c))| {
                c.bodies
                    .iter()
                    .filter_map(|b| reports.remove(&(i, b.name.clone())))
                    .collect()
            })
            .collect();
        ensure!(reports.is_empty(), "unreported dependency results");
        Ok(rows)
    }
}
