//! Resolve external calls only within the current Cargo check. Never
//! treat equal package names, source-level paths, or old metadata as evidence
//! that a checked body is the implementation imported by another crate.
use crate::mir_data::{Crate, Ty};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

/// MIR call key in one target to (target index, local body name).
pub type Imports = BTreeMap<String, (usize, String)>;

/// The caller's memory model can interpret these types without consulting
/// the defining crate's private layouts. Never accept a reference result or
/// a reference nested inside an argument.
fn structural(signature: &[Ty]) -> bool {
    fn value(t: &Ty, depth: usize) -> bool {
        depth <= 32
            && match t {
                Ty::Unit | Ty::Bool | Ty::Int(_) => true,
                Ty::Tuple(fields) => fields.iter().all(|t| value(t, depth + 1)),
                Ty::Array(t, _) => value(t, depth + 1),
                _ => false,
            }
    }
    let Some((result, args)) = signature.split_first() else {
        return false;
    };
    value(result, 0)
        && args.iter().all(|t| match t {
            Ty::Ref(inner, _) => value(inner, 1),
            _ => value(t, 0),
        })
}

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
                    && structural(&import.signature),
                "compiler signature mismatch for {key}"
            );
            imports.insert(key.clone(), (index, name.clone()));
        }
        result.push(imports);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_top_level_input_loans_and_builtin_values_can_cross_crates() {
        let pair = Ty::Tuple(vec![Ty::Int("i16".into()), Ty::Bool]);
        let array = Ty::Array(Box::new(pair.clone()), 4);
        let borrowed = Ty::Ref(Box::new(array.clone()), true);
        assert!(structural(&[Ty::Unit, borrowed.clone()]));
        assert!(structural(&[array, Ty::Ref(Box::new(pair), false)]));
        for unsupported in [
            Ty::Adt("Token".into()),
            Ty::Tuple(vec![borrowed.clone()]),
            Ty::Ref(Box::new(borrowed.clone()), false),
            Ty::Sequence(Box::new(Ty::Bool), "vec".into()),
            Ty::Unsupported("unknown".into()),
        ] {
            assert!(!structural(&[Ty::Bool, unsupported.clone()]));
            assert!(!structural(&[unsupported, Ty::Bool]));
        }
        assert!(!structural(&[borrowed]));
    }
}
