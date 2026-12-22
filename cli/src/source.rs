//! Standalone files use the same marker encoding as the proc macros. Rewrite
//! only marker spans. Never pretty-print or independently compile each body.
use crate::{
    driver,
    mir_data::{Crate, Span},
};
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use std::{fs, path::Path};
use syn::{Attribute, Item, spanned::Spanned, visit::Visit};

struct SourceCheck(bool, usize);
impl<'ast> Visit<'ast> for SourceCheck {
    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        if matches!(stmt, syn::Stmt::Item(_)) {
            self.0 = true;
        }
        syn::visit::visit_stmt(self, stmt);
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if m.path.is_ident("assert")
            && let Ok(condition) = m.parse_body::<syn::Expr>()
        {
            self.visit_expr(&condition);
            return;
        }
        self.0 = true;
    }
    fn visit_attribute(&mut self, a: &'ast Attribute) {
        // Every attribute must be consumed by prepare at a supported site.
        // Do not rely on the spelling of cfg, which can use a raw identifier.
        self.1 += 1;
        if matches!(a.style, syn::AttrStyle::Inner(_)) && !a.path().is_ident("doc") {
            self.0 = true;
        }
    }
}

fn type_markers(attrs: &[Attribute], is_enum: bool) -> Result<()> {
    let mut derive = false;
    for attr in attrs {
        if attr.path().is_ident("derive") {
            ensure!(!derive, "duplicate Verify derive");
            derive = true;
        } else if attr.path().is_ident("invariant") {
            ensure!(derive, "invariant requires a preceding #[derive(Verify)]");
        } else if is_enum && attr.path().is_ident("repr") {
            let repr = attr.parse_args::<syn::Ident>()?;
            ensure!(
                matches!(
                    repr.to_string().as_str(),
                    "u8" | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                ),
                "expected a primitive integer enum representation"
            );
        } else {
            ensure!(attr.path().is_ident("doc"), "unsupported type attribute");
        }
    }
    Ok(())
}

fn marker(a: &Attribute) -> Result<String> {
    ensure!(
        a.path().leading_colon.is_none() && a.path().segments.iter().all(|s| s.arguments.is_none()),
        "unsupported marker path"
    );
    let path = a
        .path()
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::");
    let kind = path.strip_prefix("provably::").unwrap_or(&path);
    if matches!(kind, "verify" | "pure" | "lemma") {
        ensure!(
            matches!(a.meta, syn::Meta::Path(_)),
            "expected bare marker {kind}"
        );
        return Ok(format!("#[doc=\"provably:{kind}()\"]"));
    }
    if kind == "derive" {
        let list = a.meta.require_list()?;
        ensure!(
            matches!(list.delimiter, syn::MacroDelimiter::Paren(_)),
            "derive requires parentheses"
        );
        let ty = a.parse_args::<syn::Path>()?;
        ensure!(
            ty.is_ident("Verify")
                || (ty.leading_colon.is_none()
                    && ty.segments.len() == 2
                    && ty.segments[0].ident == "provably"
                    && ty.segments[1].ident == "Verify"
                    && ty.segments.iter().all(|p| p.arguments.is_none())),
            "unsupported derive in standalone mode"
        );
        return Ok(String::new());
    }
    if kind == "doc" && path == "doc" {
        if let syn::Meta::NameValue(m) = &a.meta
            && let syn::Expr::Lit(l) = &m.value
            && let syn::Lit::Str(s) = &l.lit
        {
            ensure!(
                !s.value().starts_with("provably:"),
                "reserved documentation prefix"
            );
            return Ok(String::new());
        }
        bail!("unsupported doc attribute")
    }
    ensure!(
        matches!(
            kind,
            "requires"
                | "ensures"
                | "assumes"
                | "invariant"
                | "decreases"
                | "loop_invariant"
                | "hint"
                | "frame"
                | "ghost"
        ),
        "unsupported attribute {path} in standalone file"
    );
    let expr = a.parse_args::<syn::Expr>()?;
    let text = format!("provably:{kind}({})", expr.to_token_stream());
    Ok(format!("#[doc={text:?}]"))
}

/// rustc reports 1-based Unicode scalar columns. The prepared source has
/// identical line numbers but attributes and imports can change a column.
#[derive(Clone, Copy)]
struct Position {
    line: usize,
    column: usize,
}

impl Position {
    fn advance(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }
}

struct Prepared {
    text: String,
    // Each entry maps the start of an unchanged region to its original
    // column. Newlines reset both columns and need no additional records.
    anchors: Vec<(Position, usize)>,
}

impl Prepared {
    fn column(&self, line: usize, col: usize) -> usize {
        let i = self
            .anchors
            .partition_point(|(p, _)| (p.line, p.column) <= (line, col));
        if i > 0 {
            let (p, original) = self.anchors[i - 1];
            if p.line == line {
                return original + (col - p.column);
            }
        }
        col
    }
}

fn prepare(src: &str) -> Result<Prepared> {
    let _timer = crate::timing::start("source_preparation");
    // syn discards the UTF-8 BOM before computing span byte offsets.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    ensure!(
        !src.starts_with('\u{feff}'),
        "duplicate UTF-8 byte order mark"
    );
    let file = syn::parse_file(src)?;
    ensure!(
        file.shebang.is_none()
            && file.attrs.iter().all(|a| a.path().is_ident("doc"))
            && !file.items.is_empty(),
        "expected a nonempty file without non-documentation crate attributes"
    );
    let mut check = SourceCheck(false, 0);
    check.visit_file(&file);
    ensure!(
        !check.0,
        "unsupported macro or conditional compilation in standalone mode"
    );
    let mut changes = vec![];
    let mut attrs = file.attrs.iter().collect::<Vec<_>>();
    for item in &file.items {
        match item {
            Item::Use(u)
                if u.attrs.is_empty()
                    && u.to_token_stream().to_string().replace(' ', "")
                        == "useprovably::prelude::*;" =>
            {
                changes.push((u.span().byte_range(), String::new()));
            }
            Item::Fn(f) => attrs.extend(&f.attrs),
            Item::Trait(t)
                if t.attrs.is_empty() && t.unsafety.is_none() && t.auto_token.is_none() =>
            {
                for method in &t.items {
                    match method {
                        syn::TraitItem::Fn(m) => attrs.extend(&m.attrs),
                        syn::TraitItem::Type(t) if t.attrs.is_empty() => {}
                        _ => bail!("unsupported trait item"),
                    }
                }
            }
            Item::Impl(i) if i.attrs.is_empty() && i.unsafety.is_none() => {
                for method in &i.items {
                    match method {
                        syn::ImplItem::Fn(m) => attrs.extend(&m.attrs),
                        syn::ImplItem::Type(t) if t.attrs.is_empty() => {}
                        _ => bail!("unsupported associated item"),
                    }
                }
            }
            Item::Struct(s) => {
                type_markers(&s.attrs, false)?;
                attrs.extend(&s.attrs)
            }
            Item::Enum(e) => {
                type_markers(&e.attrs, true)?;
                attrs.extend(&e.attrs)
            }
            _ => bail!("unsupported standalone item, use Cargo mode for modules and imports"),
        }
    }
    ensure!(
        check.1 == attrs.len(),
        "unsupported nested attribute in standalone mode"
    );
    let types = file
        .items
        .iter()
        .flat_map(|item| match item {
            Item::Struct(s) => s.attrs.as_slice(),
            Item::Enum(e) => e.attrs.as_slice(),
            _ => &[],
        })
        .map(|a| a.span().byte_range().start)
        .collect::<std::collections::BTreeSet<_>>();
    for a in attrs {
        if !types.contains(&a.span().byte_range().start) {
            ensure!(
                !a.path()
                    .segments
                    .last()
                    .is_some_and(|seg| seg.ident == "derive" || seg.ident == "invariant"),
                "unsupported type marker on a function"
            );
        }
        // Preserve explicit enum representations and let rustc check them.
        // Removing repr would change both layout and discriminant semantics.
        if types.contains(&a.span().byte_range().start) && a.path().is_ident("repr") {
            continue;
        }
        changes.push((a.span().byte_range(), marker(a)?));
    }
    changes.sort_by_key(|(r, _)| r.start);
    let mut text = String::with_capacity(src.len());
    let mut original = Position { line: 1, column: 1 };
    let mut generated = original;
    let mut anchors = Vec::with_capacity(changes.len());
    let mut previous = 0;
    for (range, mut replacement) in changes {
        let prefix = src
            .get(previous..range.start)
            .context("overlapping source edits")?;
        let old = src.get(range.clone()).context("invalid source range")?;
        replacement.push_str(&"\n".repeat(old.matches('\n').count()));
        text.push_str(prefix);
        text.push_str(&replacement);
        original.advance(prefix);
        generated.advance(prefix);
        original.advance(old);
        generated.advance(&replacement);
        ensure!(
            original.line == generated.line,
            "contract rewrite changed line numbers"
        );
        anchors.push((generated, original.column));
        previous = range.end;
    }
    text.push_str(&src[previous..]);
    Ok(Prepared { text, anchors })
}

pub fn load(path: &Path) -> Result<(Crate, String)> {
    let prepared = prepare(&fs::read_to_string(path)?)?;
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("subject.rs");
    fs::write(&file, &prepared.text)?;
    let mut c = driver::file(&file).map_err(|e| {
        anyhow::anyhow!(
            "{}",
            format!("{e:#}").replace(&*file.to_string_lossy(), &path.to_string_lossy())
        )
    })?;
    let mut functions = 0;
    let remap = |s: &mut Span| {
        if Path::new(&s.file) == file {
            s.column = prepared.column(s.line, s.column);
            s.end_column = prepared.column(s.end_line, s.end_column);
            s.file = path.display().to_string()
        }
    };
    for b in &mut c.bodies {
        functions += 1;
        ensure!(
            b.docs.iter().any(|d| d.starts_with("provably:")),
            "missing contract for {}",
            b.name
        );
        remap(&mut b.span);
        for block in &mut b.blocks {
            remap(&mut block.span);
            for a in &mut block.assigns {
                remap(&mut a.span)
            }
        }
    }
    ensure!(functions > 0, "missing functions");
    c.source = path.display().to_string();
    Ok((c, prepared.text))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_bodies_and_lines() {
        let src = "use provably::prelude::*;\n#[ensures(\nresult == α)]\nfn f(α:u8)->u8 {α}";
        let out = prepare(src).unwrap().text;
        assert_eq!(out.lines().count(), src.lines().count());
        assert!(out.ends_with("fn f(α:u8)->u8 {α}"));
        assert!(out.contains("provably:ensures(result == α)"));
    }
    #[test]
    fn preserve_primitive_enum_repr_only() {
        let src = "#[repr(i128)] enum Signed { Low = i128::MIN, High = i128::MAX }";
        assert_eq!(prepare(src).unwrap().text, src);
        for s in [
            "#[repr(C)] enum M { A }",
            "#[repr(u64, align(8))] enum M { A }",
            "#[repr(u8)] struct M(u8);",
            "#[repr(u8)] fn f(){}",
            "enum M { #[repr(u8)] A }",
        ] {
            assert!(prepare(s).is_err(), "{s}");
        }
    }

    #[test]
    fn original_columns_after_marker_edits() {
        for src in [
            "#[requires(α > 4)] #[ensures(result == α)] fn f(α:u8)->u8 {α + 1}",
            "use provably::prelude::*; #[ensures(\nresult == α)] fn f(α:u8)->u8 {α + 1}",
            "//! module notes\r\n#[ensures(result == α)] fn f(α:u8)->u8 {α + 1}",
            "#[doc=\"example\"] #[ensures(result == α)] fn f(α:u8)->u8 {α + 1}",
        ] {
            let out = prepare(src).unwrap();
            let marker = |s: &str| {
                let line = s.lines().last().unwrap();
                line.split_once("α + 1").unwrap().0.chars().count() + 1
            };
            let col = marker(&out.text);
            assert_eq!(out.column(src.lines().count(), col), marker(src), "{src}");
            assert_eq!(out.column(src.lines().count(), col + 5), marker(src) + 5);
        }
    }
    #[test]
    fn refuses_unprocessed_context() {
        for s in [
            "",
            "include!(\"some.rs\");",
            "#![doc=\"provably:ensures(true)\"] fn f(){}",
            "#[cfg(test)] fn f(){}",
            "use other::prelude::*;",
        ] {
            assert!(prepare(s).is_err(), "{s}");
        }
    }
}
