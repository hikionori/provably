//! Translate rustc's typed MIR. Never recover semantics from pretty-printed MIR.
extern crate rustc_ast;
use rustc_ast::{
    token::Delimiter,
    tokenstream::{TokenStream, TokenTree},
};
mod instances;
mod products;
use crate::{mir_data::*, model, range};
use rustc_hir::{
    AttrArgs, Attribute, BlockCheckMode, PatKind,
    attrs::lang_items::LangItem,
    def::DefKind,
    def_id::{DefId, LOCAL_CRATE, LocalDefId},
    intravisit::{self, Visitor},
};
use rustc_middle::{
    mir::{self, Operand, ProjectionElem, StatementKind, TerminatorKind},
    ty::{
        self, TyCtxt,
        print::{with_no_trimmed_paths, with_no_visible_paths},
    },
};
use rustc_span::FileName;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::absolute,
};

type Result<T> = std::result::Result<T, String>;

/// Rustc encloses interpolated macro expressions in invisible groups.
/// Reify these before printing so `2 * $e` for `$e = 1 + 1` still means 4.
fn explicit_groups(tokens: &TokenStream) -> TokenStream {
    TokenStream::new(
        tokens
            .iter()
            .map(|tree| match tree {
                TokenTree::Delimited(span, spacing, delim, inner) => {
                    let delim = match delim {
                        Delimiter::Invisible(_) => Delimiter::Parenthesis,
                        _ => *delim,
                    };
                    TokenTree::Delimited(*span, *spacing, delim, explicit_groups(inner))
                }
                TokenTree::Token(..) => tree.clone(),
            })
            .collect(),
    )
}

pub fn krate(tcx: TyCtxt<'_>, cargo: bool) -> Result<Crate> {
    if rustc_interface::util::rustc_version_str() != Some("1.99.0-nightly (d453bdd8f 2026-08-14)") {
        return Err("compiler adapter requires nightly-2026-08-15".into());
    }
    let opts = &tcx.sess.opts.unstable_opts;
    if !tcx.sess.overflow_checks()
        || tcx.sess.mir_opt_level() != 0
        || opts.unsound_mir_opts
        || !opts.mir_enable_passes.is_empty()
        || opts.inline_mir == Some(true)
    {
        return Err("require overflow checks, -Zmir-opt-level=0 and default MIR passes".into());
    }
    let source = tcx.sess.io.input.opt_path().ok_or("missing crate root")?;
    let source = absolute(source)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let mut cx = Context {
        tcx,
        adts: BTreeMap::new(),
        instances: instances::Instances::default(),
        links: crate::linkage::Capture::new(tcx, cargo),
        seen: BTreeMap::new(),
        functions: tcx
            .hir_crate_items(())
            .definitions()
            .map(LocalDefId::to_def_id)
            .filter(|&id| matches!(tcx.def_kind(id), DefKind::Fn | DefKind::AssocFn))
            .collect(),
    };
    let mut bodies = Vec::new();
    let mut templates = Vec::new();
    let mut products = Vec::new();
    for local in tcx.hir_crate_items(()).definitions() {
        let did = local.to_def_id();
        if cargo {
            cx.check_marker_origin(local)?;
        }
        match tcx.def_kind(did) {
            DefKind::Fn | DefKind::AssocFn => {
                if cx.template(did) {
                    templates.push(local);
                } else {
                    let body = cx.body(local, None);
                    cx.links.export(tcx, did, &body)?;
                    bodies.push(body);
                }
            }
            DefKind::Struct | DefKind::Enum | DefKind::Union => {
                if cx.docs(did).iter().any(|doc| {
                    doc.starts_with("provably:") && !doc.starts_with("provably:invariant(")
                }) {
                    return Err(format!(
                        "unsupported function contract on type {}",
                        cx.name(did)
                    ));
                }
                if tcx.generics_of(did).requires_monomorphization(tcx) {
                    if cx.marked(did) {
                        products.push(did);
                    }
                } else if !matches!(
                    cx.ty(tcx.type_of(did).instantiate_identity().skip_norm_wip()),
                    Ty::Adt(_)
                ) && cx.marked(did)
                {
                    return Err(format!("contract on unsupported type {}", cx.name(did)));
                }
                for variant in tcx.adt_def(did).variants().iter() {
                    if variant.def_id != did && cx.marked(variant.def_id)
                        || variant.fields.iter().any(|f| cx.marked(f.did))
                    {
                        return Err(format!("contract on field or variant in {}", cx.name(did)));
                    }
                }
            }
            _ if cx.marked(did) => {
                return Err(format!("unsupported contract target {}", cx.name(did)));
            }
            _ => {}
        }
    }
    cx.finish_instances(templates, &mut bodies)?;
    cx.check_products(&products, &bodies)?;
    Ok(Crate {
        version: VERSION,
        source,
        name: tcx.crate_name(LOCAL_CRATE).to_string(),
        pointer_width: tcx.data_layout.pointer_size().bits() as u8,
        target: tcx.sess.opts.target_triple.tuple().to_string(),
        host_target: tcx.sess.target == tcx.sess.host,
        linkage: cx.links.finish(),
        bodies,
        adts: cx.adts.into_values().collect(),
    })
}

struct Context<'tcx> {
    tcx: TyCtxt<'tcx>,
    functions: HashSet<DefId>,
    instances: instances::Instances<'tcx>,
    links: crate::linkage::Capture,
    adts: BTreeMap<String, Adt>,
    seen: BTreeMap<String, ty::Ty<'tcx>>,
}

#[derive(Default)]
struct HirInfo {
    has_unsafe: bool,
    bindings: BTreeMap<String, usize>,
}
impl<'v> Visitor<'v> for HirInfo {
    fn visit_block(&mut self, block: &'v rustc_hir::Block<'v>) {
        if matches!(block.rules, BlockCheckMode::UnsafeBlock(_)) {
            self.has_unsafe = true;
        }
        intravisit::walk_block(self, block)
    }

    fn visit_pat(&mut self, p: &'v rustc_hir::Pat<'v>) {
        if let PatKind::Binding(_, _, ident, _) = p.kind {
            *self.bindings.entry(ident.name.to_string()).or_default() += 1;
        }
        intravisit::walk_pat(self, p)
    }
}

impl HirInfo {
    /// Debug names aid invariant lookup. They never determine variable identity
    /// during execution. Count HIR bindings too, in case rustc removes a shadow.
    fn names(&self, body: &mir::Body<'_>) -> Vec<Option<String>> {
        let mut by_name = BTreeMap::new();
        let mut by_place = vec![0; body.local_decls.len()];
        let mut names = vec![None; body.local_decls.len()];
        for info in &body.var_debug_info {
            *by_name.entry(info.name.to_string()).or_insert(0) += 1;
            if let mir::VarDebugInfoContents::Place(p) = info.value {
                by_place[p.local.as_usize()] += 1;
            }
        }
        for info in &body.var_debug_info {
            let name = info.name.to_string();
            if let mir::VarDebugInfoContents::Place(p) = info.value
                && info.composite.is_none()
                && p.projection.is_empty()
                && by_place[p.local.as_usize()] == 1
                && by_name[&name] == 1
                && self.bindings.get(&name) == Some(&1)
            {
                names[p.local.as_usize()] = Some(name);
            }
        }
        names
    }
}

impl<'tcx> Context<'tcx> {
    // Cargo markers carry macro expansion provenance, even when the user
    // renames the imported macro. Plain rustdoc metadata must never create
    // a precondition that narrows the proof domain.
    fn check_marker_origin(&self, local: LocalDefId) -> Result<()> {
        let tcx = self.tcx;
        for attr in tcx.hir_attrs(tcx.local_def_id_to_hir_id(local)) {
            if let Some(doc) = attr.doc_str()
                && let Some(text) = doc.as_str().strip_prefix("provably:")
            {
                let origin = attr.span().ctxt().outer_expn_data();
                if let Some((kind, _)) = text.split_once('(')
                    && let Some(id) = origin.macro_def_id
                    && !id.is_local()
                    && matches!(tcx.def_kind(id), DefKind::Macro(_))
                    && tcx.crate_name(id.krate).as_str() == "provably_macros"
                    && tcx
                        .opt_item_name(id)
                        .is_some_and(|name| name.as_str() == kind)
                {
                    continue;
                }
                let s = self.span(attr.span());
                return Err(format!(
                    "{}:{}:{}: unsupported reserved documentation prefix provably: (expected a Provably attribute)",
                    s.file, s.line, s.column
                ));
            }
        }
        Ok(())
    }

    fn name(&self, id: DefId) -> String {
        let path = with_no_trimmed_paths!(with_no_visible_paths!(self.tcx.def_path_str(id)));
        if id.is_local() {
            path
        } else {
            format!("::{path}")
        }
    }

    fn marked(&self, did: DefId) -> bool {
        self.docs(did).iter().any(|s| s.starts_with("provably:"))
    }

    fn docs(&self, did: DefId) -> Vec<String> {
        if let Some(local) = did.as_local() {
            self.tcx
                .hir_attrs(self.tcx.local_def_id_to_hir_id(local))
                .iter()
                .filter_map(|a| match a {
                    // #[derive(Verify)] registers this helper. Read the tokens
                    // kept by rustc, including cfg_attr and expansion effects.
                    Attribute::Unparsed(item) if item.path.to_string() == "invariant" => {
                        let args = match &item.args {
                            AttrArgs::Delimited(d) => {
                                rustc_ast_pretty::pprust::tts_to_string(&explicit_groups(&d.tokens))
                            }
                            _ => String::new(), // The contract parser rejects an empty expression.
                        };
                        Some(format!("provably:invariant({args})"))
                    }
                    _ => a.doc_str().map(|s| s.to_string()),
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    fn span(&self, span: rustc_span::Span) -> Span {
        let span = span.source_callsite();
        let map = self.tcx.sess.source_map();
        let lo = map.lookup_char_pos(span.lo());
        let hi = map.lookup_char_pos(span.hi());
        let file = match &lo.file.name {
            FileName::Real(real) => real
                .local_path()
                .and_then(|p| absolute(p).ok())
                .map(|p| p.to_string_lossy().into_owned()),
            _ => None,
        }
        .unwrap_or_else(|| lo.file.name.prefer_local_unconditionally().to_string());
        Span {
            file,
            line: lo.line,
            column: lo.col.0 + 1,
            end_line: hi.line,
            end_column: hi.col.0 + 1,
        }
    }

    fn body(&mut self, local: LocalDefId, instance: Option<(String, ty::Instance<'tcx>)>) -> Body {
        let tcx = self.tcx;
        let did = local.to_def_id();
        let mut body = Body {
            name: instance
                .as_ref()
                .map_or_else(|| self.name(did), |(name, _)| name.clone()),
            docs: self.docs(did),
            span: self.span(tcx.def_span(did)),
            args: 0,
            arg_names: vec![],
            local_names: vec![],
            locals: vec![],
            blocks: vec![],
            error: None,
        };
        let instance = instance.map(|(_, inst)| inst);
        body.error = self
            .inherit(did, &mut body, instance)
            .and_then(|_| self.translate(local, &mut body, instance))
            .err();
        body
    }

    fn translate(
        &mut self,
        local: LocalDefId,
        body: &mut Body,
        instance: Option<ty::Instance<'tcx>>,
    ) -> Result<()> {
        let tcx = self.tcx;
        let did = local.to_def_id();
        let node = tcx.hir_node_by_def_id(local);
        let hir = tcx.hir_body(node.body_id().ok_or("no local function body")?);
        body.args = hir.params.len();
        body.arg_names = tcx
            .fn_arg_idents(did)
            .iter()
            .map(|i| i.map(|id| id.name.to_string()).unwrap_or_default())
            .collect();
        if hir.params.iter().any(|p| {
            !matches!(&p.pat.kind, PatKind::Binding(mode,_,_,None) if mode.0 == rustc_hir::ByRef::No)
        }) {
            return Err("unsupported parameter pattern".into());
        }
        let sig = node.fn_sig().ok_or("missing function signature")?;
        let mut info = HirInfo::default();
        info.visit_body(hir);
        if sig.header.is_unsafe() || info.has_unsafe {
            return Err("unsafe functions and blocks are unsupported".into());
        }
        if sig.header.is_async() || sig.decl.c_variadic() {
            return Err("async and variadic functions are unsupported".into());
        }
        if tcx.trait_of_assoc(did).is_some() {
            return Err("unsupported trait default method".into());
        }
        let mono;
        let mir = if let Some(inst) = instance {
            let original = tcx.instance_mir(inst.def).clone();
            mono = inst
                .try_instantiate_mir_and_normalize_erasing_regions(
                    tcx,
                    ty::TypingEnv::fully_monomorphized(),
                    ty::EarlyBinder::bind(tcx, original),
                )
                .map_err(|_| "unable to normalize concrete MIR")?;
            &mono
        } else if tcx.generics_of(did).requires_monomorphization(tcx) {
            return Err("generic template has no supported concrete instance or an unsupported specialization".into());
        } else {
            tcx.optimized_mir(did)
        };
        if mir.arg_count != body.args || body.arg_names.len() != body.args {
            return Err("compiler argument count mismatch".into());
        }
        self.discover(mir);
        body.locals = mir.local_decls.iter().map(|d| self.ty(d.ty)).collect();
        if tcx.trait_impl_of_assoc(did).is_some()
            && body.locals[1..=body.args]
                .iter()
                .any(|t| self.has_input_invariant(t, &mut BTreeSet::new()))
        {
            return Err("input invariants may strengthen trait preconditions".into());
        }
        body.local_names = info.names(mir);
        let mut ranges = range::Expansion::new(tcx, mir);
        let mut metadata = model::slices::Metadata::new(tcx, mir);
        for block in mir.basic_blocks.iter() {
            body.blocks.push(self.block(
                mir,
                block,
                &mut ranges,
                &mut metadata,
                instance.is_some(),
            )?);
        }
        ranges.finish(body);
        model::lower(body)
    }

    fn ty(&mut self, t: ty::Ty<'tcx>) -> Ty {
        let tcx = self.tcx;
        if let Some(sequence) = model::ty(tcx, t) {
            return sequence;
        }
        match *t.kind() {
            ty::Bool => Ty::Bool,
            ty::Uint(_) | ty::Int(_) => Ty::Int(t.to_string()),
            ty::Tuple(types) if types.is_empty() => Ty::Unit,
            ty::Tuple(types) => Ty::Tuple(types.iter().map(|t| self.ty(t)).collect()),
            ty::Array(elem, n) => match n
                .try_to_target_usize(tcx)
                .and_then(|v| usize::try_from(v).ok())
            {
                Some(len) => Ty::Array(Box::new(self.ty(elem)), len),
                None => Ty::Unsupported(t.to_string()),
            },
            ty::Ref(_, to, m) => Ty::Ref(Box::new(self.ty(to)), m.is_mut()),
            ty::Adt(def, args) if def.is_struct() || def.is_enum() => {
                let did = def.did();
                let is_option = tcx.is_lang_item(did, LangItem::Option);
                let is_result = tcx
                    .lang_items()
                    .result_ok_variant()
                    .is_some_and(|ok| tcx.parent(ok) == did);
                if !(did.is_local() || is_option || is_result || range::supported(tcx, t))
                    || def.is_unsafe_cell()
                    || !t.is_freeze(tcx, ty::TypingEnv::fully_monomorphized())
                {
                    return Ty::Unsupported(t.to_string());
                }
                let name = with_no_trimmed_paths!(with_no_visible_paths!(t.to_string()));
                // Logical contracts use these canonical names. A same-spelled
                // user module must not acquire the standard library's model.
                if did.is_local()
                    && matches!(
                        name.split('<').next(),
                        Some(
                            "core::option::Option"
                                | "core::result::Result"
                                | "core::ops::range::Range"
                                | "core::ops::range::RangeInclusive"
                        )
                    )
                {
                    return Ty::Unsupported(format!("reserved standard type name {name}"));
                }
                if let Some(prev) = self.seen.get(&name) {
                    return if prev == &t {
                        Ty::Adt(name)
                    } else {
                        Ty::Unsupported(name)
                    };
                }
                self.seen.insert(name.clone(), t);
                let mut variants = Vec::new();
                for (idx, v) in def.variants().iter_enumerated() {
                    let discriminant = if def.is_enum() {
                        def.discriminant_for_variant(tcx, idx).to_string()
                    } else {
                        "0".to_owned()
                    };
                    let fields = v
                        .fields
                        .iter()
                        .map(|f| (f.name.to_string(), self.field_type(f, args)))
                        .collect();
                    variants.push(Variant {
                        name: v.name.to_string(),
                        fields,
                        discriminant,
                    });
                }
                let discriminant_ty = self.ty(t.discriminant_ty(tcx));
                self.adts.insert(
                    name.clone(),
                    Adt {
                        name: name.clone(),
                        docs: self.docs(did),
                        needs_drop: t.needs_drop(tcx, ty::TypingEnv::fully_monomorphized()),
                        kind: if def.is_enum() { "enum" } else { "struct" }.into(),
                        discriminant_ty,
                        variants,
                    },
                );
                Ty::Adt(name)
            }
            _ => Ty::Unsupported(t.to_string()),
        }
    }

    fn field_type(&mut self, f: &ty::FieldDef, args: ty::GenericArgsRef<'tcx>) -> Ty {
        let tcx = self.tcx;
        let Ok(t) = tcx
            .try_normalize_erasing_regions(ty::TypingEnv::fully_monomorphized(), f.ty(tcx, args))
        else {
            return Ty::Unsupported("unresolved field type".into());
        };
        // The value model rejects references within aggregates. Stop before
        // expanding their pointees. For example Node<T> can contain
        // &Node<Option<T>>, which never repeats a concrete layout.
        if t.walk().any(|a| a.as_type().is_some_and(|t| t.is_ref())) {
            return Ty::Unsupported("reference inside an aggregate field".into());
        }
        self.ty(t)
    }

    fn operand(&mut self, o: &Operand<'tcx>) -> Result<Op> {
        match o {
            Operand::Copy(p) => Ok(Op::Copy(place(*p)?)),
            Operand::Move(p) => Ok(Op::Move(place(*p)?)),
            Operand::Constant(c) => {
                let t = c.const_.ty();
                if t.is_unit() {
                    return Ok(Op::Const("()".into(), Ty::Unit));
                }
                if !t.is_integral() && !t.is_bool() {
                    return Err(format!("unsupported constant type {t}"));
                }
                let int = c
                    .const_
                    .try_eval_scalar_int(self.tcx, ty::TypingEnv::fully_monomorphized())
                    .ok_or_else(|| format!("unresolved constant {c:?}"))?;
                let s = if t.is_bool() {
                    bool::try_from(int)
                        .map_err(|_| "invalid bool constant")?
                        .to_string()
                } else if t.is_signed() {
                    int.to_int(int.size()).to_string()
                } else {
                    int.to_bits(int.size()).to_string()
                };
                Ok(Op::Const(s, self.ty(t)))
            }
            Operand::RuntimeChecks(r) => {
                Ok(Op::Const(r.value(self.tcx.sess).to_string(), Ty::Bool))
            }
        }
    }

    fn rvalue(&mut self, mir: &mir::Body<'tcx>, r: &mir::Rvalue<'tcx>) -> Result<Rvalue> {
        use mir::{AggregateKind, BorrowKind, CastKind, Rvalue as R};
        let slice = |t: ty::Ty<'tcx>| {
            matches!(*t.kind(),
                ty::Ref(_,elem,_) if matches!(elem.kind(),ty::Slice(_))
                    && matches!(model::ty(self.tcx,elem),Some(Ty::Sequence(_,kind)) if kind=="slice")
            )
        };
        Ok(match r {
            R::Use(Operand::Copy(p), _)
                if let [ProjectionElem::Deref, ProjectionElem::Index(i)] =
                    p.projection.as_ref()
                    && slice(mir.local_decls[p.local].ty) =>
            {
                let local = |l: mir::Local| {
                    Op::Copy(Place {
                        local: l.as_usize(),
                        projection: Vec::new(),
                    })
                };
                Rvalue::Model("index".into(), vec![local(p.local), local(*i)])
            }
            R::Use(op, _) => Rvalue::Use(self.operand(op)?),
            R::BinaryOp(op, values) => Rvalue::Binary(
                binary(*op)?.into(),
                self.operand(&values.0)?,
                self.operand(&values.1)?,
            ),
            R::UnaryOp(mir::UnOp::Neg, v) => Rvalue::Unary("Neg".into(), self.operand(v)?),
            R::UnaryOp(mir::UnOp::Not, v) => Rvalue::Unary("Not".into(), self.operand(v)?),
            R::UnaryOp(mir::UnOp::PtrMetadata, v) if slice(v.ty(&mir.local_decls, self.tcx)) => {
                Rvalue::Model("len".into(), vec![self.operand(v)?])
            }
            R::Cast(CastKind::IntToInt, op, to) => Rvalue::Cast(self.operand(op)?, self.ty(*to)),
            R::Aggregate(kind, values) => {
                let tag = match &**kind {
                    AggregateKind::Tuple => "tuple".into(),
                    AggregateKind::Array(_) => "array".into(),
                    AggregateKind::Adt(_, idx, _, _, None) => format!("adt:{}", idx.as_usize()),
                    _ => return Err(format!("unsupported aggregate {kind:?}")),
                };
                Rvalue::Aggregate(
                    tag,
                    values
                        .iter()
                        .map(|v| self.operand(v))
                        .collect::<Result<_>>()?,
                )
            }
            R::Repeat(op, n) if !matches!(op, Operand::Move(_)) => {
                let n = n
                    .try_to_target_usize(self.tcx)
                    .filter(|n| *n <= 256)
                    .ok_or("unsupported array repeat count")?;
                Rvalue::Aggregate("array".into(), vec![self.operand(op)?; n as usize])
            }
            R::Ref(_, BorrowKind::Shared, p) => Rvalue::Ref(place(*p)?, false),
            R::Ref(_, BorrowKind::Mut { .. }, p) => Rvalue::Ref(place(*p)?, true),
            R::Discriminant(p) => Rvalue::Discriminant(place(*p)?),
            R::CopyForDeref(p) => Rvalue::Use(Op::Copy(place(*p)?)),
            _ => return Err(format!("unsupported rvalue {r:?}")),
        })
    }

    fn block(
        &mut self,
        mir: &mir::Body<'tcx>,
        b: &mir::BasicBlockData<'tcx>,
        ranges: &mut range::Expansion<'_, 'tcx>,
        metadata: &mut model::slices::Metadata<'_, 'tcx>,
        specialized: bool,
    ) -> Result<Block> {
        let mut assigns = Vec::new();
        let mut statements = b.statements.iter().peekable();
        while let Some(st) = statements.next() {
            if let Some((dest, value)) = metadata.pair(st, statements.peek().copied())? {
                let next = statements.next().ok_or("missing slice metadata use")?;
                assigns.push(Assign {
                    dest,
                    value,
                    span: self.span(next.source_info.span),
                });
                continue;
            }
            match &st.kind {
                StatementKind::Assign(pair) => assigns.push(Assign {
                    dest: place(pair.0)?,
                    value: self.rvalue(mir, &pair.1)?,
                    span: self.span(st.source_info.span),
                }),
                StatementKind::Nop
                | StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::PlaceMention(_)
                | StatementKind::ConstEvalCounter => {}
                other => return Err(format!("unsupported statement {other:?}")),
            }
        }
        let term = b.terminator();
        let span = self.span(term.source_info.span);
        let term = match &term.kind {
            TerminatorKind::Return => Term::Return,
            TerminatorKind::Unreachable => Term::Unreachable,
            // The normal edge of each panic-capable operation requires
            // a proof of safety. Cleanup remains unreachable only for
            // drop-free locals or modeled standard owners. An ordinary
            // control flow edge reaching resume is a proof failure.
            TerminatorKind::UnwindResume
                if b.is_cleanup
                    && (specialized
                        || mir
                            .local_decls
                            .iter()
                            .any(|decl| model::retirable(self.tcx, decl.ty)))
                    && mir.local_decls.iter().all(|decl| {
                        !decl
                            .ty
                            .needs_drop(self.tcx, ty::TypingEnv::fully_monomorphized())
                            || model::retirable(self.tcx, decl.ty)
                    }) =>
            {
                Term::Unreachable
            }
            TerminatorKind::Goto { target } => Term::Goto(target.as_usize()),
            TerminatorKind::SwitchInt { discr, targets } => Term::Switch(
                self.operand(discr)?,
                targets
                    .iter()
                    .map(|(v, t)| (v.to_string(), t.as_usize()))
                    .collect(),
                targets.otherwise().as_usize(),
            ),
            TerminatorKind::Assert {
                cond,
                expected,
                msg,
                target,
                ..
            } => Term::Assert(
                self.operand(cond)?,
                *expected,
                assertion(msg)?,
                target.as_usize(),
            ),
            TerminatorKind::Call {
                func,
                args,
                destination,
                target,
                ..
            } => {
                let ty = func.ty(&mir.local_decls, self.tcx);
                let ty::FnDef(did, params) = *ty.kind() else {
                    return Err("indirect call".into());
                };
                // A local direct call must refer to an entry in the registry,
                // never to a same-spelled entity of a different kind.
                if did.is_local() && !self.functions.contains(&did) {
                    return Err(format!("unsupported local callable {}", self.name(did)));
                }
                let panic = matches!(
                    self.tcx.as_lang_item(did),
                    Some(
                        LangItem::Panic
                            | LangItem::BeginPanic
                            | LangItem::PanicFmt
                            | LangItem::PanicDisplay
                            | LangItem::PanicNounwind
                    )
                ) && !did.is_local();
                if let Some(tag) = model::call(self.tcx, mir, &term.kind)? {
                    let next = target.ok_or("diverging call has no standard model")?;
                    let operands = args
                        .iter()
                        .map(|a| self.operand(&a.node))
                        .collect::<Result<Vec<_>>>()?;
                    assigns.push(Assign {
                        dest: place(*destination)?,
                        value: Rvalue::Model(tag.to_owned(), operands),
                        span: span.clone(),
                    });
                    Term::Goto(next.as_usize())
                } else if let Some(value) = self.primitive(mir, &term.kind)? {
                    assigns.push(Assign {
                        dest: place(*destination)?,
                        value,
                        span: span.clone(),
                    });
                    Term::Goto(target.ok_or("primitive call without return")?.as_usize())
                } else if let Some(modeled) =
                    ranges.lower(&mut assigns, &span, &term.kind, |op| self.operand(op))?
                {
                    modeled
                } else if panic && target.is_none() {
                    Term::Call(
                        "::<builtin>::panic".into(),
                        vec![],
                        place(*destination)?,
                        None,
                    )
                } else {
                    Term::Call(
                        self.callee(
                            did,
                            params
                                .no_bound_vars()
                                .ok_or("unsupported late bound argument")?,
                        )?,
                        args.iter()
                            .map(|a| self.operand(&a.node))
                            .collect::<Result<_>>()?,
                        place(*destination)?,
                        target.map(|t| t.as_usize()),
                    )
                }
            }
            TerminatorKind::Drop {
                place: p, target, ..
            } => {
                // Drop glue surviving specialization is a no-op for a
                // direct place of structural data with no destruction.
                let ty = p.ty(&mir.local_decls, self.tcx).ty;
                let lowered = self.ty(ty);
                if specialized
                    && p.projection.iter().all(|p| {
                        matches!(p, ProjectionElem::Field(..) | ProjectionElem::Downcast(..))
                    })
                    && !ty.needs_drop(self.tcx, ty::TypingEnv::fully_monomorphized())
                    && self.structural(&lowered)
                {
                    Term::Goto(target.as_usize())
                } else {
                    Term::Drop(place(*p)?, target.as_usize())
                }
            }
            other => return Err(format!("unsupported terminator {other:?}")),
        };
        Ok(Block {
            assigns,
            term,
            span,
        })
    }
}

fn place(p: mir::Place<'_>) -> Result<Place> {
    let mut projection = Vec::new();
    for part in p.projection {
        projection.push(match part {
            ProjectionElem::Deref => Proj::Deref,
            ProjectionElem::Field(i, _) => Proj::Field(i.as_usize()),
            ProjectionElem::Index(i) => Proj::Index(i.as_usize()),
            ProjectionElem::Downcast(_, idx) => Proj::Downcast(idx.as_usize()),
            _ => return Err(format!("unsupported projection {part:?}")),
        });
    }
    Ok(Place {
        local: p.local.as_usize(),
        projection,
    })
}

fn binary(op: mir::BinOp) -> Result<&'static str> {
    use mir::BinOp::*;
    Ok(match op {
        Add => "Add",
        Sub => "Sub",
        Mul => "Mul",
        AddWithOverflow => "AddWithOverflow",
        SubWithOverflow => "SubWithOverflow",
        MulWithOverflow => "MulWithOverflow",
        Div => "Div",
        Rem => "Rem",
        BitXor => "BitXor",
        BitAnd => "BitAnd",
        BitOr => "BitOr",
        Shl => "Shl",
        Shr => "Shr",
        Eq => "Eq",
        Lt => "Lt",
        Le => "Le",
        Ne => "Ne",
        Ge => "Ge",
        Gt => "Gt",
        AddUnchecked | SubUnchecked | MulUnchecked | ShlUnchecked | ShrUnchecked | Cmp | Offset => {
            return Err(format!("unsupported binary operation {op:?}"));
        }
    })
}

fn assertion(msg: &mir::AssertMessage<'_>) -> Result<String> {
    use mir::AssertKind::*;
    Ok(match msg {
        BoundsCheck { .. } => "array index out of bounds".into(),
        Overflow(op, ..) => format!("{} overflow", binary(*op)?),
        OverflowNeg(_) => "negation overflow".into(),
        DivisionByZero(_) => "division by zero".into(),
        RemainderByZero(_) => "remainder by zero".into(),
        _ => return Err(format!("unsupported compiler assertion {msg:?}")),
    })
}
