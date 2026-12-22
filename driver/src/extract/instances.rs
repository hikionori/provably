//! Resolve direct local method calls and produce one body per concrete
//! specialization. No implementation is selected by a source-level name.
use super::*;
use rustc_middle::ty::{GenericArgsRef, Instance, InstanceKind, TypeVisitableExt, TypingEnv};
use std::collections::{HashMap, VecDeque};

const MAX_INSTANCES: usize = 256;

#[derive(Default)]
pub(super) struct Instances<'tcx> {
    queue: VecDeque<(String, Instance<'tcx>)>,
    labels: BTreeMap<String, Instance<'tcx>>,
    realized: HashSet<DefId>,
    failed: HashMap<DefId, String>,
    implemented: HashSet<DefId>,
}

impl Instances<'_> {
    fn fail(&mut self, id: DefId, reason: impl Into<String>) -> String {
        let reason = reason.into();
        self.failed.entry(id).or_insert_with(|| reason.clone());
        reason
    }
}

fn concrete<'tcx>(
    tcx: TyCtxt<'tcx>,
    did: DefId,
    args: GenericArgsRef<'tcx>,
) -> Result<Instance<'tcx>> {
    let instance = Instance::try_resolve(tcx, TypingEnv::fully_monomorphized(), did, args)
        .map_err(|_| "compiler could not resolve instance")?
        .ok_or("unresolved generic instance")?;
    if !matches!(instance.def, InstanceKind::Item(_)) {
        return Err("unsupported virtual dispatch or compiler shim".into());
    }
    Ok(instance)
}

/// The supported argument language is intentionally small. Lifetime arguments
/// are erased just as in code generation and never stand for logical values.
fn arguments<'tcx>(tcx: TyCtxt<'tcx>, inst: Instance<'tcx>) -> Result<(String, Vec<String>)> {
    let mut label = Vec::new();
    let mut ghosts = Vec::new();
    for (i, arg) in inst.args.iter().enumerate() {
        if let Some(t) = arg.as_type() {
            label.push(with_no_trimmed_paths!(with_no_visible_paths!(
                t.to_string()
            )));
        } else if let Some(c) = arg.as_const() {
            let n = c
                .try_to_target_usize(tcx)
                .ok_or("expected a concrete usize argument")?;
            let name = tcx.generics_of(inst.def_id()).param_at(i, tcx).name;
            label.push(n.to_string());
            ghosts.push(format!("provably:ghost({name} = {n})"));
        }
    }
    if label.is_empty() {
        return Err("missing generic arguments".into());
    }
    Ok((label.join(", "), ghosts))
}

impl<'tcx> Context<'tcx> {
    pub(super) fn template(&mut self, did: DefId) -> bool {
        let tcx = self.tcx;
        if tcx.trait_impl_of_assoc(did).is_some()
            && let Some(trait_item) = tcx.trait_item_of(did)
        {
            self.instances.implemented.insert(trait_item);
        }
        tcx.trait_of_assoc(did).is_some() || tcx.generics_of(did).requires_monomorphization(tcx)
    }

    pub(super) fn finish_instances(
        &mut self,
        templates: Vec<LocalDefId>,
        bodies: &mut Vec<Body>,
    ) -> Result<()> {
        if !templates.is_empty() {
            for id in self.tcx.hir_body_owners() {
                if self.tcx.typeck_root_def_id_local(id) == id && self.tcx.has_typeck_results(id) {
                    self.references(id, None);
                }
            }
        }
        while let Some((name, instance)) = self.instances.queue.pop_front() {
            let local = instance.def_id().expect_local();
            self.references(local, Some(instance));
            bodies.push(self.body(local, Some((name, instance))));
        }
        for local in templates {
            let did = local.to_def_id();
            let declared = self.tcx.trait_of_assoc(did).is_some();
            // An abstract trait declaration supplies a specification for
            // each local overriding body. A default body is never implicit.
            let covered = if declared {
                self.instances.implemented.contains(&did)
                    && self.tcx.hir_node_by_def_id(local).body_id().is_none()
            } else {
                self.instances.realized.contains(&did)
            };
            if !covered || self.instances.failed.contains_key(&did) {
                let mut body = self.body(local, None);
                if let Some(reason) = self.instances.failed.get(&did) {
                    body.error = Some(format!("unsupported specialization: {reason}"));
                } else if declared && self.tcx.hir_node_by_def_id(local).body_id().is_none() {
                    body.error = Some("no local implementation of this trait declaration".into());
                }
                bodies.push(body);
            }
        }
        let mut names = BTreeSet::new();
        for b in bodies {
            if !names.insert(b.name.clone()) {
                return Err(format!("duplicate resolved function name {}", b.name));
            }
        }
        Ok(())
    }

    /// Include concrete function references from typed HIR. This supplements
    /// MIR discovery when an unverified caller is rejected before lowering,
    /// takes a function pointer, or uses the callee inside a closure. The
    /// caller itself gains no proof from discovering that reference.
    fn references(&mut self, id: LocalDefId, parent: Option<Instance<'tcx>>) {
        let tcx = self.tcx;
        let table = tcx.typeck(id);
        let mut record = |did: DefId, args: GenericArgsRef<'tcx>| {
            if !did.is_local()
                || !self.functions.contains(&did)
                || !(tcx.generics_of(did).requires_monomorphization(tcx)
                    || tcx.trait_of_assoc(did).is_some())
                || (parent.is_none() && args.has_non_region_param())
            {
                return;
            }
            if args.len() != tcx.generics_of(did).count()
                || args.has_escaping_bound_vars()
                || args.has_infer()
                || args.has_placeholders()
            {
                self.instances.fail(did, "unresolved type arguments");
                return;
            }
            let bound = ty::EarlyBinder::bind(tcx, args);
            let env = TypingEnv::fully_monomorphized();
            let normalized = match parent {
                Some(inst) => {
                    inst.try_instantiate_mir_and_normalize_erasing_regions(tcx, env, bound)
                }
                None => tcx.try_normalize_erasing_regions(env, bound.instantiate_identity()),
            };
            if let Ok(concrete) = normalized
                && !concrete.has_non_region_param()
            {
                let _ = self.callee(did, concrete);
            } else {
                self.instances.fail(did, "unresolved type arguments");
            }
        };
        for (_, t) in table.node_types().items_in_stable_order() {
            if let ty::FnDef(did, binder) = *t.kind()
                && let Some(args) = binder.no_bound_vars()
            {
                record(did, args);
            }
        }
        for (local_id, resolved) in table.type_dependent_defs().items_in_stable_order() {
            if let Ok((DefKind::AssocFn, did)) = resolved
                && let Some(args) = table.node_args_opt(rustc_hir::HirId {
                    owner: table.hir_owner,
                    local_id,
                })
            {
                record(*did, args);
            }
        }
    }

    // Discover concrete calls before lowering statements. Otherwise an
    // unsupported operation in an unannotated caller could hide a requested
    // specialization later in its MIR. Lowering reports each call's own error.
    pub(super) fn discover(&mut self, body: &mir::Body<'tcx>) {
        for block in body.basic_blocks.iter() {
            if let TerminatorKind::Call { func, .. } = &block.terminator().kind
                && let ty::FnDef(did, binder) = *func.ty(&body.local_decls, self.tcx).kind()
                && did.is_local()
                && self.functions.contains(&did)
                && let Some(args) = binder.no_bound_vars()
            {
                let _ = self.callee(did, args);
            }
        }
    }

    pub(super) fn callee(&mut self, did: DefId, args: GenericArgsRef<'tcx>) -> Result<String> {
        let tcx = self.tcx;
        let from_trait = tcx.trait_of_assoc(did).is_some();
        if !did.is_local() {
            return if from_trait || tcx.trait_impl_of_assoc(did).is_some() {
                Err(format!(
                    "unsupported external trait dispatch to {}",
                    self.name(did)
                ))
            } else {
                self.links.callee(tcx, did, self.name(did))
            };
        }
        if !self.functions.contains(&did) {
            return Err("unregistered local callable".into());
        }
        if !from_trait && !tcx.generics_of(did).requires_monomorphization(tcx) {
            return Ok(self.name(did));
        }
        let instance = concrete(tcx, did, args).map_err(|e| self.instances.fail(did, e))?;
        let actual = instance.def_id();
        if !actual.is_local()
            || !self.functions.contains(&actual)
            || (from_trait && tcx.trait_item_of(actual) != Some(did))
            || (!from_trait && actual != did)
        {
            return Err(self.instances.fail(
                did,
                "unsupported trait default, external implementation or indirect dispatch",
            ));
        }
        if !tcx.generics_of(actual).requires_monomorphization(tcx) {
            return Ok(self.name(actual));
        }
        for t in instance.args.types() {
            let lowered = self.ty(t);
            if !self.structural(&lowered) {
                return Err(self
                    .instances
                    .fail(actual, format!("unsupported generic type argument {t}")));
            }
        }
        let (args, _) = arguments(tcx, instance).map_err(|e| self.instances.fail(actual, e))?;
        let label = if tcx.opt_associated_item(actual).is_some() {
            with_no_trimmed_paths!(with_no_visible_paths!(
                tcx.def_path_str_with_args(actual, instance.args)
            ))
        } else {
            format!("{}::<{args}>", self.name(actual))
        };
        if let Some(prev) = self.instances.labels.get(&label) {
            if *prev != instance {
                return Err(self
                    .instances
                    .fail(actual, format!("ambiguous specialization {label}")));
            }
        } else {
            if self.instances.labels.len() >= MAX_INSTANCES {
                return Err(self
                    .instances
                    .fail(actual, "generic specialization limit exceeded"));
            }
            self.instances.labels.insert(label.clone(), instance);
            self.instances.queue.push_back((label.clone(), instance));
            self.instances.realized.insert(actual);
        }
        Ok(label)
    }

    pub(super) fn inherit(
        &self,
        did: DefId,
        body: &mut Body,
        instance: Option<Instance<'tcx>>,
    ) -> Result<()> {
        let tcx = self.tcx;
        if tcx.trait_impl_of_assoc(did).is_some() {
            let declaration = tcx
                .trait_item_of(did)
                .ok_or("missing implemented trait item")?;
            if !declaration.is_local() {
                return Err("unsupported external trait implementation".into());
            }
            let inherited = self.docs(declaration);
            let annotated = inherited.iter().any(|d| d.starts_with("provably:"));
            let shadows_spec = annotated
                && (body.docs.iter().any(|d| d.starts_with("provably:ghost("))
                    || instance
                        .is_some_and(|inst| inst.args.iter().any(|a| a.as_const().is_some())));
            for doc in &mut body.docs {
                // Extra requirements must hold on the entire inherited domain.
                // They become proof goals, never assumptions at call sites.
                if let Some(expr) = doc.strip_prefix("provably:requires(") {
                    *doc = format!("provably:hint({expr}");
                }
            }
            body.docs.extend(inherited);
            if shadows_spec {
                return Err(
                    "implementation ghosts cannot extend an inherited contract's scope".into(),
                );
            }
            if body.docs.iter().any(|d| d.starts_with("provably:assumes(")) {
                return Err("assumptions on trait methods are unsupported".into());
            }
            let names = |d| {
                tcx.fn_arg_idents(d)
                    .iter()
                    .map(|i| i.map(|id| id.name))
                    .collect::<Vec<_>>()
            };
            if annotated && names(did) != names(declaration) {
                return Err("argument names differ from the inherited contract".into());
            }
        }
        if let Some(inst) = instance
            && body.docs.iter().any(|d| d.starts_with("provably:"))
        {
            body.docs.extend(arguments(tcx, inst)?.1);
        }
        Ok(())
    }

    pub(super) fn has_input_invariant(&self, t: &Ty, seen: &mut BTreeSet<String>) -> bool {
        match t {
            Ty::Adt(name) if seen.insert(name.clone()) => self.adts.get(name).is_some_and(|a| {
                a.docs.iter().any(|s| s.starts_with("provably:invariant("))
                    || a.variants
                        .iter()
                        .flat_map(|v| v.fields.iter())
                        .any(|(_, t)| self.has_input_invariant(t, seen))
            }),
            Ty::Tuple(ts) => ts.iter().any(|t| self.has_input_invariant(t, seen)),
            Ty::Array(t, _)
            | Ty::Ref(t, _)
            | Ty::Sequence(t, _)
            | Ty::BoolMap(t, _)
            | Ty::Boxed(t) => self.has_input_invariant(t, seen),
            _ => false,
        }
    }

    /// Standard trait operators survive monomorphization as calls. Accept
    /// only the compiler's language items on matching primitive operands.
    pub(super) fn primitive(
        &mut self,
        body: &mir::Body<'tcx>,
        term: &TerminatorKind<'tcx>,
    ) -> Result<Option<Rvalue>> {
        let TerminatorKind::Call {
            func,
            args,
            destination,
            target: Some(_),
            ..
        } = term
        else {
            return Ok(None);
        };
        let Some((did, params)) = func.const_fn_def() else {
            return Ok(None);
        };
        let tcx = self.tcx;
        let Some(trait_id) = tcx.trait_of_assoc(did) else {
            return Ok(None);
        };
        if did.is_local() || tcx.crate_name(did.krate).as_str() != "core" {
            return Ok(None);
        }
        let Some(lang) = tcx.as_lang_item(trait_id) else {
            return Ok(None);
        };
        let [lhs, rhs] = args.as_ref() else {
            return Ok(None);
        };
        let input = lhs.node.ty(&body.local_decls, tcx);
        let output = destination.ty(&body.local_decls, tcx).ty;
        if input != rhs.node.ty(&body.local_decls, tcx) {
            return Ok(None);
        }
        let method = tcx.item_name(did);
        let (op, borrowed) = match (lang, method.as_str()) {
            (LangItem::Add, "add") => ("Add", false),
            (LangItem::Sub, "sub") => ("Sub", false),
            (LangItem::Mul, "mul") => ("Mul", false),
            (LangItem::Div, "div") => ("Div", false),
            (LangItem::Rem, "rem") => ("Rem", false),
            (LangItem::PartialEq, "eq") => ("Eq", true),
            (LangItem::PartialEq, "ne") => ("Ne", true),
            (LangItem::PartialOrd, "lt") => ("Lt", true),
            (LangItem::PartialOrd, "le") => ("Le", true),
            (LangItem::PartialOrd, "gt") => ("Gt", true),
            (LangItem::PartialOrd, "ge") => ("Ge", true),
            _ => return Ok(None),
        };
        if borrowed {
            if !output.is_bool()
                || !matches!(*input.kind(),ty::Ref(_,t,m) if !m.is_mut() && (t.is_integral() || t.is_bool() && lang==LangItem::PartialEq))
            {
                return Ok(None);
            }
        } else if !input.is_integral() || output != input {
            return Ok(None);
        }
        let actual = concrete(tcx, did, params)?.def_id();
        if actual.is_local()
            || tcx.crate_name(actual.krate).as_str() != "core"
            || tcx.trait_item_of(actual) != Some(did)
        {
            return Err("unsupported primitive operator implementation".into());
        }
        let mut lower = |o: &Operand<'tcx>| {
            if borrowed {
                let (Operand::Copy(p) | Operand::Move(p)) = o else {
                    return Err("unsupported reference operand".into());
                };
                let mut p = place(*p)?;
                p.projection.push(Proj::Deref);
                Ok(Op::Copy(p))
            } else {
                self.operand(o)
            }
        };
        Ok(Some(Rvalue::Binary(
            op.into(),
            lower(&lhs.node)?,
            lower(&rhs.node)?,
        )))
    }
}
