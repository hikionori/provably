//! Recognize the *definitions* of supported library calls on this compiler.
//! A method with the same name on a local type, or an extension trait on a
//! library type, must remain a normal dependency.
pub(crate) mod slices;
mod update;
use crate::mir_data::{Body, Ty};
use rustc_hir::attrs::lang_items::LangItem;
use rustc_middle::{
    mir,
    ty::{self, TyCtxt},
};
use rustc_span::sym;

/// Make every collection mutation explicit before resolving indexed places.
pub fn lower(body: &mut Body) -> Result<(), String> {
    update::lower(body)?;
    slices::lower(body)
}

fn global(tcx: TyCtxt<'_>, allocator: Option<ty::Ty<'_>>) -> bool {
    allocator.is_some_and(|t| matches!(*t.kind(),ty::Adt(def,_) if !def.did().is_local() && tcx.is_lang_item(def.did(),LangItem::GlobalAlloc)))
}

fn boxed<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<ty::Ty<'tcx>> {
    let ty::Adt(def, args) = *t.kind() else {
        return None;
    };
    if def.did().is_local()
        || !tcx.is_lang_item(def.did(), LangItem::OwnedBox)
        || !global(tcx, args.types().nth(1))
    {
        return None;
    }
    let item = args.types().next()?;
    (item.is_integral() || item.is_bool()).then_some(item)
}

fn sequence<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<(ty::Ty<'tcx>, &'static str)> {
    match *t.kind() {
        ty::Slice(item) => Some((item, "slice")),
        ty::Str => Some((tcx.types.u8, "str")),
        ty::Adt(def, args) if !def.did().is_local() => {
            if tcx.is_lang_item(def.did(), LangItem::String) {
                Some((tcx.types.u8, "string"))
            } else if tcx.is_diagnostic_item(sym::Vec, def.did())
                && global(tcx, args.types().nth(1))
            {
                Some((args.types().next()?, "vec"))
            } else {
                None
            }
        }
        _ => None,
    }
}

// Hash and Eq are the standard bool implementations. Require the exact
// default hasher and allocator too. An arbitrary BuildHasher may panic or
// mutate state even when the map itself is borrowed through &.
fn bool_map<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<(ty::Ty<'tcx>, &'static str)> {
    let ty::Adt(def, args) = *t.kind() else {
        return None;
    };
    let id = def.did();
    if id.is_local() || args.types().next() != Some(tcx.types.bool) {
        return None;
    }
    let (item, kind, start) = if tcx.is_diagnostic_item(sym::HashMap, id) {
        let v = args.types().nth(1)?;
        if !v.is_bool() && !v.is_integral() {
            return None;
        }
        (v, "map", 2)
    } else if tcx.is_diagnostic_item(sym::HashSet, id) {
        (tcx.types.unit, "set", 1)
    } else {
        return None;
    };
    let params = &tcx.generics_of(id).own_params;
    if params.len() != start + 2 {
        return None;
    }
    for p in &params[start..] {
        if !matches!(
            p.kind,
            ty::GenericParamDefKind::Type {
                has_default: true,
                ..
            }
        ) || args.type_at(p.index as usize)
            != tcx.type_of(p.def_id).instantiate(tcx, args).skip_norm_wip()
        {
            return None;
        }
    }
    Some((item, kind))
}

pub fn ty<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> Option<Ty> {
    if let Some((item, kind)) = bool_map(tcx, t) {
        let inner = if item.is_bool() {
            Ty::Bool
        } else if item.is_integral() {
            Ty::Int(item.to_string())
        } else {
            Ty::Unit
        };
        return Some(Ty::BoolMap(Box::new(inner), kind.into()));
    }
    if let Some(item) = boxed(tcx, t) {
        let inner = if item.is_bool() {
            Ty::Bool
        } else {
            Ty::Int(item.to_string())
        };
        return Some(Ty::Boxed(Box::new(inner)));
    }
    let (item, kind) = sequence(tcx, t)?;
    let element = if item.is_integral() {
        Ty::Int(item.to_string())
    } else if item.is_bool() {
        Ty::Bool
    } else {
        return None;
    };
    Some(Ty::Sequence(Box::new(element), kind.into()))
}

/// Only standard owners whose drop glue can retire storage without
/// dispatching to any element or custom allocator destructor.
pub fn retirable<'tcx>(tcx: TyCtxt<'tcx>, t: ty::Ty<'tcx>) -> bool {
    match ty(tcx, t) {
        Some(Ty::Boxed(_)) => true,
        Some(Ty::Sequence(_, kind)) => matches!(kind.as_str(), "vec" | "string"),
        _ => false,
    }
}

pub fn call<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mir::Body<'tcx>,
    term: &mir::TerminatorKind<'tcx>,
) -> Result<Option<&'static str>, String> {
    let mir::TerminatorKind::Call {
        func,
        args,
        destination,
        target: Some(_),
        ..
    } = term
    else {
        return Ok(None);
    };
    let ty::FnDef(id, _) = *func.ty(&body.local_decls, tcx).kind() else {
        return Ok(None);
    };
    if !id.is_local()
        && tcx.is_diagnostic_item(sym::mem_drop, id)
        && let [arg] = args.as_ref()
        && retirable(tcx, arg.node.ty(&body.local_decls, tcx))
        && destination.ty(&body.local_decls, tcx).ty.is_unit()
    {
        return Ok(Some("mem_drop"));
    }
    if id.is_local()
        || args.is_empty()
        || tcx
            .opt_associated_item(id)
            .is_none_or(|item| !item.is_method())
    {
        return Ok(None);
    }
    let Some(name) = tcx.opt_item_name(id) else {
        return Ok(None);
    };
    let arg = |i: usize| args[i].node.ty(&body.local_decls, tcx);
    let output = destination.ty(&body.local_decls, tcx).ty;
    if let ty::Ref(_, owner, from) = *arg(0).kind()
        && from.is_mut()
        && let ty::Adt(def, _) = *owner.kind()
        && tcx.inherent_impl_of_assoc(id).is_some()
        && id.krate == def.did().krate
    {
        let option_of = |item| matches!(*output.kind(),ty::Adt(d,args) if tcx.is_lang_item(d.did(),LangItem::Option) && !d.did().is_local() && args.types().next()==Some(item));
        if let Some((item, kind @ ("vec" | "string"))) = sequence(tcx, owner)
            && (item.is_bool() || item.is_integral())
        {
            return Ok(match (kind, name.as_str(), args.len()) {
                (_, "clear", 1) if output.is_unit() => Some("clear_collection"),
                ("vec", "truncate", 2) if output.is_unit() && arg(1) == tcx.types.usize => {
                    Some("truncate_vector")
                }
                ("vec", "pop", 1) if option_of(item) => Some("pop_vector"),
                _ => None,
            });
        }
        if let Some((item, kind)) = bool_map(tcx, owner) {
            return Ok(match (name.as_str(), args.len()) {
                ("clear", 1) if output.is_unit() => Some("clear_collection"),
                ("remove", 2)
                    if matches!(*arg(1).kind(),ty::Ref(_,t,m) if !m.is_mut() && t.is_bool())
                        && ((kind == "map" && option_of(item))
                            || (kind == "set" && output.is_bool())) =>
                {
                    Some("remove_key")
                }
                _ => None,
            });
        }
    }
    if args.len() == 1
        && let ty::Ref(_, owner, from) = *arg(0).kind()
        && let Some(item) = boxed(tcx, owner)
        && let ty::Ref(_, to, mutability) = *output.kind()
        && from == mutability
        && to == item
        && let Some(tr) = tcx.trait_of_assoc(id)
    {
        return Ok(match (name.as_str(), from.is_mut()) {
            ("as_ref", false) if tcx.is_diagnostic_item(sym::AsRef, tr) => Some("box_ref"),
            ("as_mut", true) if tcx.is_diagnostic_item(sym::AsMut, tr) => Some("box_mut"),
            ("deref", false) if tcx.is_lang_item(tr, LangItem::Deref) => Some("box_ref"),
            ("deref_mut", true) if tcx.is_lang_item(tr, LangItem::DerefMut) => Some("box_mut"),
            _ => None,
        });
    }
    if args.len() == 2
        && let ty::Ref(_, owner, from) = *arg(0).kind()
        && from.is_mut()
        && let Some((item, "vec" | "slice")) = sequence(tcx, owner)
        && (item.is_bool() || item.is_integral())
        && name.as_str() == "index_mut"
        && tcx
            .trait_of_assoc(id)
            .is_some_and(|tr| tcx.is_lang_item(tr, LangItem::IndexMut))
        && arg(1) == tcx.types.usize
        && matches!(*output.kind(), ty::Ref(_,t,m) if m.is_mut() && t==item)
    {
        return Ok(Some("index_mut"));
    }
    let (recv, shared) = match *arg(0).kind() {
        ty::Ref(_, t, m) if !m.is_mut() => (t, true),
        _ => (arg(0), false),
    };
    if shared
        && let Some((item, kind)) = bool_map(tcx, recv)
        && let ty::Adt(def, _) = *recv.kind()
    {
        let key = args.len() == 2
            && matches!(*arg(1).kind(),ty::Ref(_,t,m) if !m.is_mut() && t.is_bool());
        if kind == "map"
            && name.as_str() == "index"
            && key
            && tcx
                .trait_of_assoc(id)
                .is_some_and(|tr| tcx.is_lang_item(tr, LangItem::Index))
            && matches!(*output.kind(),ty::Ref(_,t,m) if !m.is_mut() && t==item)
        {
            return Ok(Some("map_index"));
        }
        if tcx.inherent_impl_of_assoc(id).is_some() && id.krate == def.did().krate {
            return Ok(match name.as_str() {
                "len" if args.len() == 1 && output == tcx.types.usize => Some("len"),
                "is_empty" if args.len() == 1 && output.is_bool() => Some("is_empty"),
                "contains_key" if kind == "map" && key && output.is_bool() => Some("contains_key"),
                "contains" if kind == "set" && key && output.is_bool() => Some("contains"),
                _ => None,
            });
        }
    }
    if let Some((element, kind)) = sequence(tcx, recv)
        && shared
    {
        // Index<usize> on primitive slices and Vec has one standard impl.
        if name.as_str() == "index"
            && matches!(kind, "slice" | "vec")
            && tcx
                .trait_of_assoc(id)
                .is_some_and(|tr| tcx.is_lang_item(tr, LangItem::Index))
            && args.len() == 2
            && arg(1) == tcx.types.usize
            && matches!(*output.kind(),ty::Ref(_,t,m) if !m.is_mut() && t==element)
        {
            return Ok(Some("index_ref"));
        }
        if tcx.inherent_impl_of_assoc(id).is_some()
            && args.len() == 1
            && match *recv.kind() {
                ty::Adt(def, _) => id.krate == def.did().krate,
                ty::Slice(_) | ty::Str => tcx.crate_name(id.krate) == sym::core,
                _ => false,
            }
        {
            return Ok(match name.as_str() {
                "len" if output == tcx.types.usize => Some("len"),
                "is_empty" if output.is_bool() => Some("is_empty"),
                _ => None,
            });
        }
    }
    let ty::Adt(def, params) = *recv.kind() else {
        return Ok(None);
    };
    if def.did().is_local()
        || tcx.inherent_impl_of_assoc(id).is_none()
        || id.krate != def.did().krate
    {
        return Ok(None);
    }
    let option = tcx.is_lang_item(def.did(), LangItem::Option);
    let result = tcx
        .lang_items()
        .result_ok_variant()
        .is_some_and(|v| tcx.parent(v) == def.did());
    if shared && args.len() == 1 && output.is_bool() {
        return Ok(match name.as_str() {
            "is_some" if option => Some("is_some"),
            "is_none" if option => Some("is_none"),
            "is_ok" if result => Some("is_ok"),
            "is_err" if result => Some("is_err"),
            _ => None,
        });
    }
    if (option || result)
        && !shared
        && (output.is_integral() || output.is_bool())
        && params.types().next() == Some(output)
        && !recv.needs_drop(tcx, ty::TypingEnv::fully_monomorphized())
    {
        return Ok(match (name.as_str(), args.len()) {
            ("unwrap_or", 2) if arg(1) == output => Some("unwrap_or"),
            ("unwrap", 1) if params.types().all(|t| t.is_bool() || t.is_integral()) => {
                Some("unwrap")
            }
            _ => None,
        });
    }
    Ok(None)
}
