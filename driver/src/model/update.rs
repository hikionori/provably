//! Lower a nonallocating mutation to pure queries plus a write through
//! the actual MIR loan. No model call mutates a referent behind the
//! executor's back. In particular, loop analysis sees the dereference.
use crate::mir_data::*;

pub(super) fn lower(body: &mut Body) -> Result<(), String> {
    for block in &mut body.blocks {
        let mut out = Vec::new();
        for mut assign in std::mem::take(&mut block.assigns) {
            let Rvalue::Model(tag, args) = &assign.value else {
                out.push(assign);
                continue;
            };
            let (query, post) = match tag.as_str() {
                "clear_collection" => (None, "cleared"),
                "truncate_vector" => (None, "truncated"),
                "pop_vector" => (Some("take_last"), "popped"),
                "remove_key" => (Some("take_key"), "removed"),
                _ => {
                    out.push(assign);
                    continue;
                }
            };
            let [Op::Move(recv), rest @ ..] = args.as_slice() else {
                return Err("expected moved mutable receiver".into());
            };
            if !recv.projection.is_empty()
                || !assign.dest.projection.is_empty()
                || !matches!(body.locals.get(recv.local), Some(Ty::Ref(_, true)))
            {
                return Err("unsupported collection update projection".into());
            }
            let mut done = vec![Op::Move(recv.clone())];
            // Capture the return value in the prestate, then consume the
            // original arguments exactly once in the state update and finish.
            if let Some(query) = query {
                let ty = body
                    .locals
                    .get(assign.dest.local)
                    .ok_or("missing result local")?
                    .clone();
                let temp = Place {
                    local: body.locals.len(),
                    projection: vec![],
                };
                body.locals.push(ty);
                let mut read = vec![Op::Copy(recv.clone())];
                for arg in rest {
                    let (Op::Move(p) | Op::Copy(p)) = arg else {
                        return Err("expected borrowed key".into());
                    };
                    if !p.projection.is_empty() {
                        return Err("unsupported map key projection".into());
                    }
                    read.push(Op::Copy(p.clone()));
                }
                out.push(Assign {
                    dest: temp.clone(),
                    value: Rvalue::Model(query.into(), read),
                    span: assign.span.clone(),
                });
                done.push(Op::Move(temp));
            }
            let mut update = vec![Op::Copy(recv.clone())];
            update.extend_from_slice(rest);
            out.push(Assign {
                dest: Place {
                    local: recv.local,
                    projection: vec![Proj::Deref],
                },
                value: Rvalue::Model(post.into(), update),
                span: assign.span.clone(),
            });
            assign.value = Rvalue::Model("finish_mut".into(), done);
            out.push(assign);
        }
        block.assigns = out;
    }
    body.local_names.resize(body.locals.len(), None);
    Ok(())
}
