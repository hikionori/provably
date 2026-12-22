//! Lower the pinned standard library's integer Range implementation to
//! ordinary checked CFG operations. See docs/FRONTEND.md for trusted facts.
use crate::mir_data::*;
use rustc_hir::attrs::lang_items::LangItem;
use rustc_middle::{
    mir::{
        self, Operand, TerminatorKind,
        visit::{PlaceContext, Visitor},
    },
    ty::{self, TyCtxt},
};

type Result<T> = std::result::Result<T, String>;

/// Only core::ops::Range of primitive integers can use this model.
/// Verify the field order before constructing direct field projections.
pub fn element<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<ty::Ty<'tcx>> {
    let ty::Adt(def, args) = *t.kind() else {
        return None;
    };
    if def.did().is_local()
        || !tcx.is_lang_item(def.did(), LangItem::Range)
        || !def.is_struct()
        || def.has_dtor(tcx)
    {
        return None;
    }
    let item = args.types().next()?;
    let fields = &def.non_enum_variant().fields;
    if !item.is_integral()
        || fields.len() != 2
        || !fields
            .iter()
            .zip(["start", "end"])
            .all(|(f, n)| f.name.as_str() == n && f.ty(tcx, args).skip_norm_wip() == item)
    {
        return None;
    }
    Some(item)
}

fn option_tags<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: ty::Ty<'tcx>,
    item: ty::Ty<'tcx>,
) -> Result<(String, String)> {
    let ty::Adt(def, args) = *ty.kind() else {
        return Err("expected Option<T> destination".into());
    };
    if def.did().is_local()
        || !tcx.is_lang_item(def.did(), LangItem::Option)
        || args.types().next() != Some(item)
        || def.variants().len() != 2
    {
        return Err("unsupported iterator result".into());
    }
    let tag = |lang| {
        def.variants()
            .iter_enumerated()
            .find(|(_, v)| tcx.is_lang_item(v.def_id, lang))
            .map(|(i, _)| format!("adt:{}", i.as_usize()))
            .ok_or("missing Option variant")
    };
    Ok((tag(LangItem::OptionNone)?, tag(LangItem::OptionSome)?))
}

/// Counts reads and writes, excluding StorageLive/Dead and debug annotations.
pub(crate) struct Uses(Vec<usize>);
impl Uses {
    pub(crate) fn new(body: &mir::Body<'_>) -> Self {
        let mut uses = Self(vec![0; body.local_decls.len()]);
        uses.visit_body(body);
        uses
    }
    pub(crate) fn count(&self, local: mir::Local) -> usize {
        self.0[local.as_usize()]
    }
}
impl<'tcx> Visitor<'tcx> for Uses {
    fn visit_local(&mut self, local: mir::Local, context: PlaceContext, _: mir::Location) {
        if context.is_use() {
            self.0[local.as_usize()] += 1;
        }
    }
}

pub struct Expansion<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    mir: &'a mir::Body<'tcx>,
    uses: Option<Uses>,
    locals: Vec<Ty>,
    blocks: Vec<Block>,
}

fn local(index: usize) -> Place {
    Place {
        local: index,
        projection: Vec::new(),
    }
}

fn field(index: usize, i: usize) -> Place {
    Place {
        local: index,
        projection: vec![Proj::Field(i)],
    }
}

impl<'a, 'tcx> Expansion<'a, 'tcx> {
    pub fn new(tcx: TyCtxt<'tcx>, mir: &'a mir::Body<'tcx>) -> Self {
        Self {
            tcx,
            mir,
            uses: None,
            locals: vec![],
            blocks: vec![],
        }
    }

    pub fn finish(self, body: &mut Body) {
        body.locals.extend(self.locals);
        body.local_names.resize(body.locals.len(), None);
        body.blocks.extend(self.blocks);
    }

    fn fresh(&mut self, ty: Ty) -> usize {
        let idx = self.mir.local_decls.len() + self.locals.len();
        self.locals.push(ty);
        idx
    }

    /// Remove only a contiguous chain of compiler temporaries with exactly
    /// one definition and one use each. Its referent must be a direct Range
    /// local. Arbitrary aliases cannot be replaced by a direct write.
    fn receiver(
        &mut self,
        assigns: &mut Vec<Assign>,
        receiver: usize,
        range: ty::Ty<'tcx>,
    ) -> Result<usize> {
        let uses = self.uses.get_or_insert_with(|| Uses::new(self.mir));
        let mut id = receiver;
        loop {
            let Some(Assign {
                dest,
                value: Rvalue::Ref(p, true),
                ..
            }) = assigns.pop()
            else {
                return Err("expected a direct borrow of an integer Range".into());
            };
            if dest != local(id)
                || uses.0[id] != 2
                || id <= self.mir.arg_count
                || self.mir.var_debug_info.iter().any(|info| {
                    matches!(info.value, mir::VarDebugInfoContents::Place(p) if p.local.as_usize()==id)
                })
            {
                return Err("unsupported escaping Range receiver".into());
            }
            match p.projection.as_slice() {
                [Proj::Deref] => id = p.local,
                [] if self.mir.local_decls[mir::Local::from_usize(p.local)].ty == range => {
                    return Ok(p.local);
                }
                _ => return Err("unsupported Range reference projection".into()),
            }
        }
    }

    pub fn lower(
        &mut self,
        assigns: &mut Vec<Assign>,
        span: &Span,
        term: &TerminatorKind<'tcx>,
    ) -> Result<Option<Term>> {
        let TerminatorKind::Call {
            func,
            args,
            destination,
            target: Some(target),
            ..
        } = term
        else {
            return Ok(None);
        };
        let Some((did, generics)) = func.const_fn_def() else {
            return Ok(None);
        };
        let tcx = self.tcx;
        let Some(method @ (LangItem::IntoIterIntoIter | LangItem::IteratorNext)) =
            tcx.as_lang_item(did)
        else {
            return Ok(None);
        };
        if did.is_local() {
            return Ok(None);
        }
        let Some(range) = generics.types().next() else {
            return Ok(None);
        };
        let Some(item) = element(tcx, range) else {
            return Ok(None);
        };
        let [arg] = args.as_ref() else {
            return Err("invalid Range call arity".into());
        };
        let Operand::Move(p) = arg.node else {
            return Err("unsupported Range operand".into());
        };
        let src = p
            .as_local()
            .ok_or("unsupported Range argument projection")?
            .as_usize();
        let dst = destination
            .as_local()
            .ok_or("unsupported Range destination projection")?
            .as_usize();
        let from = p.ty(&self.mir.local_decls, tcx).ty;
        let to = destination.ty(&self.mir.local_decls, tcx).ty;
        let next = target.as_usize();
        let assign = |dest, value| Assign {
            dest,
            value,
            span: span.clone(),
        };
        if method == LangItem::IntoIterIntoIter {
            if from != range || to != range {
                return Err("invalid integer Range conversion".into());
            }
            assigns.push(assign(local(dst), Rvalue::Use(Op::Move(local(src)))));
            return Ok(Some(Term::Goto(next)));
        }
        if !matches!(*from.kind(),ty::Ref(_,t,m) if t==range && m.is_mut()) {
            return Err("invalid integer Range receiver".into());
        }
        let (none, some) = option_tags(tcx, to, item)?;
        let iter = self.receiver(assigns, src, range)?;
        let start = field(iter, 0);
        let end = field(iter, 1);
        let integer = Ty::Int(item.to_string());
        let test = self.fresh(Ty::Bool);
        let checked = self.fresh(Ty::Tuple(vec![integer.clone(), Ty::Bool]));
        let first = self.mir.basic_blocks.len() + self.blocks.len();
        let block = |assigns, term| Block {
            assigns,
            term,
            span: span.clone(),
        };

        // start < end implies that start + 1 is in range. Still expose the
        // obligation explicitly for the verifier, including signed boundaries.
        assigns.push(assign(
            local(test),
            Rvalue::Binary("Lt".into(), Op::Copy(start.clone()), Op::Copy(end)),
        ));
        self.blocks.push(block(
            vec![assign(local(dst), Rvalue::Aggregate(none, vec![]))],
            Term::Goto(next),
        ));
        self.blocks.push(block(
            vec![assign(
                local(checked),
                Rvalue::Binary(
                    "AddWithOverflow".into(),
                    Op::Copy(start.clone()),
                    Op::Const("1".into(), integer),
                ),
            )],
            Term::Assert(
                Op::Move(field(checked, 1)),
                false,
                "Range increment overflow".into(),
                first + 2,
            ),
        ));
        self.blocks.push(block(
            vec![
                assign(
                    local(dst),
                    Rvalue::Aggregate(some, vec![Op::Copy(start.clone())]),
                ),
                assign(start, Rvalue::Use(Op::Move(field(checked, 0)))),
            ],
            Term::Goto(next),
        ));
        Ok(Some(Term::Switch(
            Op::Move(local(test)),
            vec![("0".into(), first)],
            first + 1,
        )))
    }
}
