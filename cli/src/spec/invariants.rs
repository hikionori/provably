//! Invariant closure over products and active enum payloads. A tag guard is
//! essential. Inactive variants of symbolic inputs carry arbitrary fields.
use super::{Checked, Scope, TypeSpec};
use crate::{
    ir::{Expr, Op, Problem},
    memory::{Value, fresh_value},
    mir_data::Ty,
};
use anyhow::{Context, Result, bail, ensure};

impl Scope<'_> {
    pub(super) fn invariants(&self, exit: bool) -> Result<Vec<(String, Checked)>> {
        let mut out = vec![];
        if self.spec.invariants.is_empty() {
            return Ok(out);
        }
        if !exit {
            // No runtime value may carry this declaration (empty arrays,
            // inactive payloads). Type-check each clause anyway in a scratch
            // context. Its dummy values and facts never enter a proof.
            for (name, decl) in &self.spec.types {
                if decl.invariants.is_empty() {
                    continue;
                }
                let mut scratch = Problem::default();
                let subject = fresh_value(
                    self.krate,
                    &Ty::Adt(name.clone()),
                    name,
                    &mut |n, t| scratch.fresh(n, t),
                    &mut vec![],
                )?;
                for clause in &decl.invariants {
                    let claim = self
                        .type_predicate(clause, &subject, decl.signed)
                        .with_context(|| format!("invalid invariant for {name}: {clause}"))?;
                    claim.value.sort(&scratch.vars)?;
                    for guard in claim.guards {
                        guard.sort(&scratch.vars)?;
                    }
                }
            }
        } else {
            self.visit(
                self.result.context("missing invariant result")?,
                "result",
                None,
                &mut out,
            )?;
        }
        ensure!(
            self.args.len() == self.body.args,
            "invariant arity mismatch"
        );
        for (i, value) in self.args.iter().enumerate() {
            if !exit || matches!(self.body.locals[i + 1], Ty::Ref(_, true)) {
                self.visit(
                    &self.now.deref(value)?,
                    &self.body.arg_names[i],
                    None,
                    &mut out,
                )?;
            }
        }
        Ok(out)
    }

    fn visit(
        &self,
        value: &Value,
        path: &str,
        guard: Option<&Expr>,
        out: &mut Vec<(String, Checked)>,
    ) -> Result<()> {
        let apply = |name: &str, out: &mut Vec<_>| -> Result<&TypeSpec> {
            let spec = self
                .spec
                .types
                .get(name)
                .context("unregistered boundary type")?;
            for (i, clause) in spec.invariants.iter().enumerate() {
                let mut claim = self
                    .type_predicate(clause, value, spec.signed)
                    .with_context(|| format!("invalid invariant for {name}: {clause}"))?;
                if let Some(g) = guard {
                    claim.value = g.clone().negate().binary(Op::Or, claim.value);
                    for guard in &mut claim.guards {
                        *guard = g.clone().negate().binary(Op::Or, guard.clone());
                    }
                }
                ensure!(out.len() < 4096, "invariant expansion limit");
                out.push((format!("invariant {path} #{} ({clause})", i + 1), claim));
            }
            Ok(spec)
        };
        match value {
            Value::Unit
            | Value::Scalar(..)
            | Value::Product(Ty::Sequence(..) | Ty::BoolMap(..) | Ty::Boxed(_), _) => (),
            Value::Product(Ty::Tuple(_) | Ty::Array(..), fields) => {
                for (i, field) in fields.iter().enumerate() {
                    self.visit(field, &format!("{path}.{i}"), guard, out)?;
                }
            }
            Value::Product(Ty::Adt(name), fields) => {
                let spec = apply(name, out)?;
                let shape = spec
                    .layout
                    .variants
                    .first()
                    .context("missing struct fields")?;
                ensure!(
                    spec.layout.kind == "struct" && shape.fields.len() == fields.len(),
                    "invalid {name} layout"
                );
                for (field, (key, _)) in fields.iter().zip(&shape.fields) {
                    self.visit(field, &format!("{path}.{key}"), guard, out)?;
                }
            }
            Value::Enum(Ty::Adt(name), tag, variants) => {
                let spec = apply(name, out)?;
                ensure!(
                    spec.layout.kind == "enum" && variants.len() == spec.layout.variants.len(),
                    "invalid {name} variants"
                );
                // Tags beyond i128::MAX are exact sums in the IR. Matching
                // the canonical expression of a known constructor avoids
                // requiring absent payloads when Eq cannot fold those sums.
                let tags = spec
                    .layout
                    .variants
                    .iter()
                    .map(|s| Expr::decimal(&s.discriminant))
                    .collect::<Result<Vec<_>>>()?;
                let known = tags.contains(tag);
                for ((fields, shape), expected) in
                    variants.iter().zip(&spec.layout.variants).zip(tags)
                {
                    let mut active = if known {
                        Expr::Bool(tag == &expected)
                    } else {
                        tag.clone().binary(Op::Eq, expected)
                    };
                    if active == Expr::Bool(false) {
                        continue;
                    }
                    if let Some(g) = guard {
                        active = g.clone().binary(Op::And, active);
                    }
                    ensure!(fields.len() == shape.fields.len(), "invalid {name} payload");
                    for (field, (key, _)) in fields.iter().zip(&shape.fields) {
                        self.visit(
                            field,
                            &format!("{path}.{}.{key}", shape.name),
                            Some(&active),
                            out,
                        )?;
                    }
                }
            }
            _ => bail!("invalid invariant subject at {path}"),
        }
        Ok(())
    }
}
