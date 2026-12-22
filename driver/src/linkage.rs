//! Keep external definitions disjoint from the local namespace. Rustc's
//! metadata for a checked dependency supplies the definition and crate hashes.
use crate::mir_data::{Body, Import, Linkage, Ty};
use rustc_hir::{
    def::DefKind,
    def_id::{DefId, LOCAL_CRATE},
};
use rustc_middle::ty::{self, TyCtxt};

pub struct Capture(Linkage);

/// Structural values have identical meaning in every selected crate. Exclude
/// named layouts and references inside values, including escaping borrows.
fn value<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>, depth: usize) -> Option<Ty> {
    if depth > 32 {
        return None;
    }
    Some(match *t.kind() {
        ty::Bool => Ty::Bool,
        ty::Int(_) | ty::Uint(_) => Ty::Int(t.to_string()),
        ty::Tuple(ts) if ts.is_empty() => Ty::Unit,
        ty::Tuple(ts) => Ty::Tuple(
            ts.iter()
                .map(|t| value(tcx, t, depth + 1))
                .collect::<Option<_>>()?,
        ),
        ty::Array(elem, n) => Ty::Array(
            Box::new(value(tcx, elem, depth + 1)?),
            usize::try_from(n.try_to_target_usize(tcx)?).ok()?,
        ),
        _ => return None,
    })
}

fn signature(tcx: TyCtxt<'_>, did: DefId) -> Option<Vec<Ty>> {
    if tcx.def_kind(did) != DefKind::Fn
        || !tcx.visibility(did).is_public()
        || tcx.generics_of(did).count() != 0
    {
        return None;
    }
    let sig = tcx
        .fn_sig(did)
        .instantiate_identity()
        .skip_norm_wip()
        .skip_binder();
    if sig.c_variadic() {
        return None;
    }
    let mut types = vec![value(tcx, sig.output(), 0)?];
    for t in sig.inputs() {
        types.push(match *t.kind() {
            ty::Ref(_, inner, mutability) => {
                Ty::Ref(Box::new(value(tcx, inner, 1)?), mutability.is_mut())
            }
            _ => value(tcx, *t, 0)?,
        });
    }
    Some(types)
}

impl Capture {
    pub fn new(tcx: TyCtxt<'_>, cargo: bool) -> Self {
        let mut link = Linkage::default();
        if cargo {
            link.svh = tcx.crate_hash(LOCAL_CRATE).to_hex();
        }
        Self(link)
    }

    pub fn export(&mut self, tcx: TyCtxt<'_>, did: DefId, body: &Body) -> Result<(), String> {
        if self.0.svh.is_empty()
            || !signature(tcx, did).is_some_and(|sig| body.locals.get(..=body.args) == Some(&sig))
        {
            return Ok(());
        }
        let hash = tcx.def_path_hash(did).0.to_hex();
        if self.0.exports.insert(hash, body.name.clone()).is_some() {
            return Err("ambiguous exported definition hash".into());
        }
        Ok(())
    }

    pub fn callee(&mut self, tcx: TyCtxt<'_>, did: DefId, path: String) -> Result<String, String> {
        if self.0.svh.is_empty() {
            return Ok(path);
        }
        let Some(rmeta) = &tcx.used_crate_source(did.krate).rmeta else {
            return Ok(path);
        };
        let Some(signature) = signature(tcx, did) else {
            return Ok(path);
        };
        let def_hash = tcx.def_path_hash(did).0.to_hex();
        let key = format!("::<workspace>::{def_hash}{path}");
        let info = Import {
            rmeta: rmeta.canonicalize().map_err(|e| e.to_string())?,
            svh: tcx.crate_hash(did.krate).to_hex(),
            def_hash,
            signature,
        };
        let entry = self
            .0
            .imports
            .entry(key.clone())
            .or_insert_with(|| info.clone());
        if entry != &info {
            return Err("ambiguous imported definition hash".into());
        }
        Ok(key)
    }

    pub fn finish(self) -> Linkage {
        self.0
    }
}
