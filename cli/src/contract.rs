//! Only standalone functions are accepted. Keep user identifiers out of AnTT.
use anyhow::{Context, Result, bail, ensure};
use quote::ToTokens;
use syn::{
    BinOp, Expr, FnArg, ItemFn, Pat, ReturnType,
    visit::{self, Visit},
};

pub struct Contract {
    pub name: String,
    pub args: Vec<String>,
    pub ty: String,
    pub max: u64,
    pub assumptions: Vec<String>,
    pub claims: Vec<Expr>,
}

struct Restricted(bool);
impl<'ast> Visit<'ast> for Restricted {
    fn visit_expr(&mut self, e: &'ast Expr) {
        if !matches!(
            e,
            Expr::Path(_)
                | Expr::Lit(_)
                | Expr::If(_)
                | Expr::Block(_)
                | Expr::Paren(_)
                | Expr::Binary(_)
                | Expr::Return(_)
        ) {
            self.0 = true;
        }
        visit::visit_expr(self, e)
    }
    fn visit_bin_op(&mut self, op: &'ast BinOp) {
        if !matches!(
            op,
            BinOp::Add(_)
                | BinOp::Sub(_)
                | BinOp::Le(_)
                | BinOp::Lt(_)
                | BinOp::Ge(_)
                | BinOp::Gt(_)
        ) {
            self.0 = true;
        }
    }
    fn visit_item(&mut self, _: &'ast syn::Item) {
        self.0 = true;
    }
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {
        self.0 = true;
    }
    fn visit_macro(&mut self, _: &'ast syn::Macro) {
        self.0 = true;
    }
}

impl Contract {
    pub fn extract(f: &mut ItemFn) -> Result<Self> {
        let attrs = std::mem::take(&mut f.attrs);
        let mut check = Restricted(false);
        check.visit_item_fn(f);
        let s = &f.sig;
        ensure!(
            !check.0
                && s.generics.params.is_empty()
                && s.generics.where_clause.is_none()
                && s.asyncness.is_none()
                && s.unsafety.is_none()
                && s.abi.is_none()
                && s.constness.is_none()
                && s.variadic.is_none(),
            "unsupported signature, attribute or body"
        );
        let ReturnType::Type(_, ret) = &s.output else {
            bail!("expected unsigned return")
        };
        let ty = ret.to_token_stream().to_string();
        let max = match ty.as_str() {
            "u8" => 255,
            "u16" => 65535,
            "u32" => u32::MAX as u64,
            "u64" => u64::MAX,
            _ => bail!("unsupported type {ty}"),
        };
        let mut args = Vec::new();
        for arg in &s.inputs {
            let FnArg::Typed(p) = arg else {
                bail!("unexpected receiver")
            };
            let Pat::Ident(id) = p.pat.as_ref() else {
                bail!("expected argument name")
            };
            ensure!(
                p.ty.to_token_stream().to_string() == ty
                    && id.by_ref.is_none()
                    && id.subpat.is_none()
                    && id.ident != "result",
                "expected homogeneous unsigned arguments, result is reserved"
            );
            args.push(id.ident.to_string());
        }
        ensure!(!args.is_empty(), "expected at least one argument");
        let mut c = Self {
            name: s.ident.to_string(),
            args,
            ty,
            max,
            assumptions: vec![],
            claims: vec![],
        };
        for a in attrs {
            let expr = a.parse_args::<Expr>()?;
            match a.path().to_token_stream().to_string().as_str() {
                "provably :: requires" => c.assumptions.push(c.comparison(&expr, None)?),
                "provably :: ensures" => {
                    c.comparison(&expr, Some("0"))?;
                    c.claims.push(expr);
                }
                _ => bail!("expected #[provably::requires(...)] or #[provably::ensures(...)]"),
            }
        }
        ensure!(!c.claims.is_empty(), "missing #[provably::ensures(...)]");
        Ok(c)
    }
    fn term(&self, e: &Expr, result: Option<&str>) -> Result<String> {
        Ok(match e {
            Expr::Paren(p) => self.term(&p.expr, result)?,
            Expr::Path(p) if p.qself.is_none() => {
                let id = p.path.get_ident().context("expected a parameter")?;
                if id == "result" {
                    result.context("result in precondition")?.to_string()
                } else {
                    format!(
                        "x{}",
                        self.args
                            .iter()
                            .position(|a| id == a)
                            .context("unknown contract variable")?
                    )
                }
            }
            Expr::Lit(l) => {
                let syn::Lit::Int(n) = &l.lit else {
                    bail!("expected integer")
                };
                ensure!(n.suffix().is_empty(), "use unsuffixed literals");
                n.base10_parse::<u64>()?.to_string()
            }
            Expr::Binary(b) => {
                let op = match b.op {
                    BinOp::Add(_) => "+",
                    BinOp::Sub(_) => "-",
                    _ => bail!("expected + or -"),
                };
                format!(
                    "({} {op} {})",
                    self.term(&b.left, result)?,
                    self.term(&b.right, result)?
                )
            }
            _ => bail!("unsupported contract expression"),
        })
    }
    pub fn comparison(&self, e: &Expr, result: Option<&str>) -> Result<String> {
        let Expr::Binary(b) = e else {
            bail!("expected comparison")
        };
        let l = self.term(&b.left, result)?;
        let r = self.term(&b.right, result)?;
        Ok(match b.op {
            BinOp::Eq(_) => format!("{l} ≡ {r}"),
            BinOp::Lt(_) => format!("{l} < {r}"),
            BinOp::Le(_) => format!("{l} ≤ {r}"),
            BinOp::Gt(_) => format!("{r} < {l}"),
            BinOp::Ge(_) => format!("{r} ≤ {l}"),
            _ => bail!("unsupported comparison"),
        })
    }
}
