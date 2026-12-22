//! Checks specific to concrete aggregate specializations. Payloads use the
//! same compiler layouts as ordinary, nongeneric bodies.
use super::*;

impl<'tcx> Context<'tcx> {
    /// Restrict by-value type arguments to bounded products of scalar data.
    /// Generic MIR can still contain drops for these values. No instance
    /// with user-defined destruction or interior mutability gets this model.
    pub(super) fn structural(&self, ty: &Ty) -> bool {
        fn visit(cx: &Context<'_>, ty: &Ty, depth: u8, remaining: &mut usize) -> bool {
            if depth > 32 || *remaining == 0 {
                return false;
            }
            *remaining -= 1;
            let mut child = |ty: &Ty| visit(cx, ty, depth + 1, remaining);
            match ty {
                Ty::Bool | Ty::Int(_) | Ty::Unit => true,
                Ty::Tuple(items) => items.iter().all(child),
                Ty::Array(t, n) => *n <= 256 && child(t),
                Ty::Adt(id) => cx.adts.get(id).is_some_and(|a| {
                    !a.needs_drop
                        && !a.variants.is_empty()
                        && a.variants
                            .iter()
                            .flat_map(|v| &v.fields)
                            .all(|(_, t)| child(t))
                }),
                _ => false,
            }
        }
        visit(self, ty, 0, &mut 4096)
    }

    pub(super) fn check_products(&self, declared: &[DefId], bodies: &[Body]) -> Result<()> {
        if declared.is_empty() {
            return Ok(());
        }
        let mut names = BTreeSet::new();
        let mut pending: Vec<_> = bodies
            .iter()
            .filter(|b| b.docs.iter().any(|d| d.starts_with("provably:")))
            .flat_map(|b| b.locals.iter().take(b.args + 1))
            .collect();
        let mut concrete = HashSet::new();
        while let Some(t) = pending.pop() {
            match t {
                Ty::Ref(t, _) | Ty::Array(t, _) => pending.push(t),
                Ty::Tuple(ts) => pending.extend(ts),
                Ty::Adt(name) if names.insert(name) => {
                    let Some(layout) = self.adts.get(name) else {
                        continue;
                    };
                    pending.extend(
                        layout
                            .variants
                            .iter()
                            .flat_map(|v| v.fields.iter().map(|(_, t)| t)),
                    );
                    if let Some(tcx_ty) = self.seen.get(name)
                        && let ty::Adt(def, _) = *tcx_ty.kind()
                        && declared.contains(&def.did())
                    {
                        if !self.structural(t) {
                            return Err(format!(
                                "unsupported fields or destructor in invariant type {name}"
                            ));
                        }
                        concrete.insert(def.did());
                    }
                }
                _ => {}
            }
        }
        for &id in declared {
            if !concrete.contains(&id) {
                return Err(format!(
                    "no concrete contract boundary for invariant type {}",
                    self.name(id)
                ));
            }
        }
        Ok(())
    }
}
