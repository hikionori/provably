//! Lower only scalar slice access. A user raw pointer never enters the model.
//! The compiler introduces a fake raw pointer solely to obtain the metadata
//! for the bounds check on a mutable slice. Require its exact typed producer
//! and unique consumer, adjacent in the same basic block.
use crate::{mir_data::*, range::Uses};
use rustc_middle::{
    mir::{self, Operand, ProjectionElem, RawPtrKind, StatementKind},
    ty::{self, TyCtxt},
};
type Result<T> = std::result::Result<T, String>;

fn local(local: usize) -> Place {
    Place {
        local,
        projection: vec![],
    }
}

pub struct Metadata<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    body: &'a mir::Body<'tcx>,
    uses: Option<Uses>,
}

impl<'a, 'tcx> Metadata<'a, 'tcx> {
    pub fn new(tcx: TyCtxt<'tcx>, body: &'a mir::Body<'tcx>) -> Self {
        Self {
            tcx,
            body,
            uses: None,
        }
    }

    pub fn pair(
        &mut self,
        st: &mir::Statement<'tcx>,
        next: Option<&mir::Statement<'tcx>>,
    ) -> Result<Option<(Place, Rvalue)>> {
        let StatementKind::Assign(first) = &st.kind else {
            return Ok(None);
        };
        let (ptr, mir::Rvalue::RawPtr(RawPtrKind::FakeForPtrMetadata, source)) = &**first else {
            return Ok(None);
        };
        let Some(StatementKind::Assign(second)) = next.map(|s| &s.kind) else {
            return Err("expected adjacent slice metadata read".into());
        };
        let (len, mir::Rvalue::UnaryOp(mir::UnOp::PtrMetadata, Operand::Move(input))) = &**second
        else {
            return Err("expected exclusive slice metadata read".into());
        };
        let decls = &self.body.local_decls;
        let ty::Ref(_, item, mutability) = *decls[source.local].ty.kind() else {
            return Err("expected mutable slice".into());
        };
        if !mutability.is_mut()
            || !matches!(super::ty(self.tcx,item),Some(Ty::Sequence(_,kind)) if kind=="slice")
            || !matches!(source.projection.as_ref(), [ProjectionElem::Deref])
            || ptr != input
            || !ptr.projection.is_empty()
            || !len.projection.is_empty()
            || ptr.local.as_usize() <= self.body.arg_count
            || !matches!(*decls[ptr.local].ty.kind(),ty::RawPtr(to,m) if !m.is_mut() && to==item)
            || decls[len.local].ty != self.tcx.types.usize
            || self
                .uses
                .get_or_insert_with(|| Uses::new(self.body))
                .count(ptr.local)
                != 2
        {
            return Err("unsupported slice metadata projection or pointer use".into());
        }
        Ok(Some((
            local(len.local.as_usize()),
            Rvalue::Model("len".into(), vec![Op::Copy(local(source.local.as_usize()))]),
        )))
    }
}

fn fresh(locals: &mut Vec<Ty>, ty: Ty) -> Place {
    let id = locals.len();
    locals.push(ty);
    local(id)
}

fn indexed(locals: &[Ty], p: &Place) -> Option<(Ty, bool, Vec<Op>)> {
    let [Proj::Deref, Proj::Index(index)] = p.projection.as_slice() else {
        return None;
    };
    let Ty::Ref(owner, mutable) = locals.get(p.local)? else {
        return None;
    };
    let Ty::Sequence(item, kind) = owner.as_ref() else {
        return None;
    };
    if kind != "slice" {
        return None;
    }
    Some((
        *item.clone(),
        *mutable,
        vec![Op::Copy(local(p.local)), Op::Copy(local(*index))],
    ))
}

/// Convert slice projections to checked borrows. Retain the actual write as
/// a dereferenced assignment so loop analysis observes every mutation.
pub fn lower(body: &mut Body) -> Result<()> {
    super::update::lower(body)?;
    for block in &mut body.blocks {
        let mut output = vec![];
        for mut assignment in std::mem::take(&mut block.assigns) {
            let span = &assignment.span;
            match &mut assignment.value {
                Rvalue::Ref(p, write)
                    if let Some((_, mutable, args)) = indexed(&body.locals, p) =>
                {
                    if *write && !mutable {
                        return Err("mutable loan of a shared slice".into());
                    }
                    assignment.value =
                        Rvalue::Model(if *write { "index_mut" } else { "index_ref" }.into(), args);
                }
                Rvalue::Binary(_, a, b)
                    if !matches!(a, Op::Move(_)) && !matches!(b, Op::Move(_)) =>
                {
                    // Primitive Copy operands have no side effects here.
                    for op in [a, b] {
                        if let Op::Copy(p) = op
                            && let Some((item, _, args)) = indexed(&body.locals, p)
                        {
                            let dest = fresh(&mut body.locals, item);
                            output.push(Assign {
                                dest: dest.clone(),
                                value: Rvalue::Model("index".into(), args),
                                span: span.clone(),
                            });
                            *op = Op::Copy(dest);
                        }
                    }
                }
                _ => (),
            }
            if let Some((item, mutable, args)) = indexed(&body.locals, &assignment.dest) {
                if !mutable {
                    return Err("write to a shared slice".into());
                }
                // Preserve evaluation order. The RHS is consumed before
                // taking the checked loan and performing the write.
                let rhs = fresh(&mut body.locals, item.clone());
                let loan = fresh(&mut body.locals, Ty::Ref(Box::new(item), true));
                output.push(Assign {
                    dest: rhs.clone(),
                    value: assignment.value,
                    span: span.clone(),
                });
                output.push(Assign {
                    dest: loan.clone(),
                    value: Rvalue::Model("index_mut".into(), args),
                    span: span.clone(),
                });
                assignment.dest = Place {
                    local: loan.local,
                    projection: vec![Proj::Deref],
                };
                assignment.value = Rvalue::Use(Op::Move(rhs));
            }
            output.push(assignment);
        }
        block.assigns = output;
    }
    body.local_names.resize(body.locals.len(), None);
    Ok(())
}
