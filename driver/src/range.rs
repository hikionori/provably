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

struct RangeLayout<'tcx> {
    item: ty::Ty<'tcx>,
    inclusive: bool,
}

pub fn supported<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> bool {
    layout(tcx, t).is_some()
}

/// Only core::ops::{Range, RangeInclusive} of primitive integers use this model.
/// Verify the field order before constructing direct field projections.
fn layout<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<RangeLayout<'tcx>> {
    let ty::Adt(def, args) = *t.kind() else {
        return None;
    };
    let inclusive = tcx.is_lang_item(def.did(), LangItem::RangeInclusiveStruct);
    if def.did().is_local()
        || !(inclusive || tcx.is_lang_item(def.did(), LangItem::Range))
        || !def.is_struct()
        || def.has_dtor(tcx)
    {
        return None;
    }
    let item = args.types().next()?;
    let fields = &def.non_enum_variant().fields;
    if !item.is_integral()
        || fields.len() != if inclusive { 3 } else { 2 }
        || (inclusive
            && !fields.iter().nth(2).is_some_and(|f| {
                f.name.as_str() == "exhausted" && f.ty(tcx, args).skip_norm_wip().is_bool()
            }))
        || !fields
            .iter()
            .zip(["start", "end"])
            .all(|(f, n)| f.name.as_str() == n && f.ty(tcx, args).skip_norm_wip() == item)
    {
        return None;
    }
    Some(RangeLayout { item, inclusive })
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

struct Step<'tcx> {
    layout: RangeLayout<'tcx>,
    tags: (String, String),
    iter: usize,
    dst: usize,
    next: usize,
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
        mut operand: impl FnMut(&Operand<'tcx>) -> Result<Op>,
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
        if did.is_local() {
            return Ok(None);
        }
        if tcx.is_lang_item(did, LangItem::RangeInclusiveNew) {
            let target_ty = destination.ty(&self.mir.local_decls, tcx).ty;
            let Some(RangeLayout {
                item,
                inclusive: true,
            }) = layout(tcx, target_ty)
            else {
                return Ok(None);
            };
            let [lo, hi] = args.as_ref() else {
                return Err("invalid RangeInclusive::new arity".into());
            };
            if generics.types().next() != Some(item)
                || lo.node.ty(&self.mir.local_decls, tcx) != item
                || hi.node.ty(&self.mir.local_decls, tcx) != item
            {
                return Err("invalid RangeInclusive::new signature".into());
            }
            let dst = destination
                .as_local()
                .ok_or("unsupported RangeInclusive destination projection")?;
            assigns.push(Assign {
                dest: local(dst.as_usize()),
                value: Rvalue::Aggregate(
                    "adt:0".into(),
                    vec![
                        operand(&lo.node)?,
                        operand(&hi.node)?,
                        Op::Const("false".into(), Ty::Bool),
                    ],
                ),
                span: span.clone(),
            });
            return Ok(Some(Term::Goto(target.as_usize())));
        }
        let Some(method @ (LangItem::IntoIterIntoIter | LangItem::IteratorNext)) =
            tcx.as_lang_item(did)
        else {
            return Ok(None);
        };
        let Some(range) = generics.types().next() else {
            return Ok(None);
        };
        let Some(layout) = layout(tcx, range) else {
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
        let tags = option_tags(tcx, to, layout.item)?;
        let iter = self.receiver(assigns, src, range)?;
        Ok(Some(self.step(
            assigns,
            span,
            Step {
                layout,
                tags,
                iter,
                dst,
                next,
            },
        )))
    }

    fn step(&mut self, assigns: &mut Vec<Assign>, span: &Span, step: Step<'tcx>) -> Term {
        let Step {
            layout: RangeLayout { item, inclusive },
            tags: (none, some),
            iter,
            dst,
            next,
        } = step;
        let assign = |dest, value| Assign {
            dest,
            value,
            span: span.clone(),
        };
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

        // For an inclusive range, exhausted marks a previous overflow.
        // A non-overflowing final step instead leaves start > end.
        assigns.push(assign(
            local(test),
            Rvalue::Binary(
                if inclusive { "Le" } else { "Lt" }.into(),
                Op::Copy(start.clone()),
                Op::Copy(end),
            ),
        ));
        if inclusive {
            let live = self.fresh(Ty::Bool);
            assigns.push(assign(
                local(live),
                Rvalue::Unary("Not".into(), Op::Copy(field(iter, 2))),
            ));
            assigns.push(assign(
                local(test),
                Rvalue::Binary(
                    "BitAnd".into(),
                    Op::Copy(local(test)),
                    Op::Move(local(live)),
                ),
            ));
        }
        // Blocks first..=first+2 handle an empty range or a checked
        // successor. An inclusive range also tests for MAX before stepping.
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
                    Op::Const("1".into(), integer.clone()),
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
                    Rvalue::Aggregate(some.clone(), vec![Op::Copy(start.clone())]),
                ),
                assign(start.clone(), Rvalue::Use(Op::Move(field(checked, 0)))),
            ],
            Term::Goto(next),
        ));
        let present = if inclusive {
            let (size, signed) = item.int_size_and_signed(self.tcx);
            let (min, max) = if signed {
                (
                    size.signed_int_min().to_string(),
                    size.signed_int_max().to_string(),
                )
            } else {
                ("0".to_string(), size.unsigned_int_max().to_string())
            };
            let at_max = self.fresh(Ty::Bool);
            self.blocks.push(block(
                vec![assign(
                    local(at_max),
                    Rvalue::Binary(
                        "Eq".into(),
                        Op::Copy(start.clone()),
                        Op::Const(max, integer.clone()),
                    ),
                )],
                Term::Switch(
                    Op::Move(local(at_max)),
                    vec![("0".into(), first + 1)],
                    first + 4,
                ),
            ));
            // The pinned Step::forward_overflowing(MAX, 1) returns
            // (MIN, true). No overflowing + is executed in the verifier.
            self.blocks.push(block(
                vec![
                    assign(
                        local(dst),
                        Rvalue::Aggregate(some, vec![Op::Copy(start.clone())]),
                    ),
                    assign(start, Rvalue::Use(Op::Const(min, integer))),
                    assign(
                        field(iter, 2),
                        Rvalue::Use(Op::Const("true".into(), Ty::Bool)),
                    ),
                ],
                Term::Goto(next),
            ));
            first + 3
        } else {
            first + 1
        };
        Term::Switch(Op::Move(local(test)), vec![("0".into(), first)], present)
    }
}
