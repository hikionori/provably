//! Resolve external scalar calls only within the current Cargo check. Never
//! treat equal package names, source-level paths, or old metadata as evidence
//! that a checked body is the implementation imported by another crate.
use crate::mir_data::{Crate, Ty};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

/// MIR call key in one target to (target index, local body name).
pub type Imports = BTreeMap<String, (usize, String)>;

pub fn resolve(targets: &[(String, Crate)]) -> Result<Vec<Imports>> {
    let mut metadata = BTreeMap::new();
    for (index, (_, krate)) in targets.iter().enumerate() {
        if let Some(path) = &krate.linkage.rmeta {
            ensure!(
                metadata.insert(path, index).is_none(),
                "duplicate Cargo metadata artifact {}",
                path.display()
            );
        }
    }
    let mut result = Vec::new();
    for (caller_index, (_, caller)) in targets.iter().enumerate() {
        let mut imports = Imports::new();
        for (key, import) in &caller.linkage.imports {
            let Some(&index) = metadata.get(&import.rmeta) else {
                // Ordinary external dependency or a different Cargo unit.
                // Unresolved keys stay outside the summary registry.
                continue;
            };
            let callee = &targets[index].1;
            ensure!(
                index != caller_index
                    && !import.svh.is_empty()
                    && import.svh == callee.linkage.svh
                    && caller.target == callee.target
                    && caller.pointer_width == callee.pointer_width
                    && caller.host_target == callee.host_target,
                "compiler identity mismatch for {key}"
            );
            let Some(name) = callee.linkage.exports.get(&import.def_hash) else {
                continue;
            };
            let mut candidates = callee.bodies.iter().filter(|body| body.name == *name);
            let Some(body) = candidates.next() else {
                continue;
            };
            ensure!(
                candidates.next().is_none()
                    && body.locals.get(..=body.args) == Some(import.signature.as_slice())
                    && import
                        .signature
                        .iter()
                        .all(|ty| matches!(ty, Ty::Bool | Ty::Int(_))),
                "compiler signature mismatch for {key}"
            );
            imports.insert(key.clone(), (index, name.clone()));
        }
        result.push(imports);
    }
    Ok(result)
}
