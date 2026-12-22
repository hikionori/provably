//! Keep external definitions disjoint from the local namespace. Rustc's
//! metadata for a checked dependency supplies the definition and crate hashes.
use crate::mir_data::{Body, Import, Linkage, Ty};
use rustc_hir::{
    def::DefKind,
    def_id::{DefId, LOCAL_CRATE},
};
use rustc_middle::ty::TyCtxt;

pub struct Capture(Linkage);

fn eligible(tcx: TyCtxt<'_>, did: DefId) -> bool {
    tcx.def_kind(did) == DefKind::Fn
        && tcx.visibility(did).is_public()
        && tcx.generics_of(did).count() == 0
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
            || !eligible(tcx, did)
            || !body
                .locals
                .get(..=body.args)
                .is_some_and(|sig| sig.iter().all(|t| matches!(t, Ty::Bool | Ty::Int(_))))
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
        if self.0.svh.is_empty() || !eligible(tcx, did) {
            return Ok(path);
        }
        let Some(rmeta) = &tcx.used_crate_source(did.krate).rmeta else {
            return Ok(path);
        };
        let sig = tcx
            .fn_sig(did)
            .instantiate_identity()
            .skip_norm_wip()
            .skip_binder();
        let mut signature = Vec::new();
        for t in std::iter::once(sig.output()).chain(sig.inputs().iter().copied()) {
            signature.push(if t.is_bool() {
                Ty::Bool
            } else if t.is_integral() {
                Ty::Int(t.to_string())
            } else {
                return Ok(path);
            });
        }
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
