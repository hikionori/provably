//! End-to-end differential tests. The oracle is a separately compiled Rust
//! executable. It shares no symbolic evaluator, MIR decoder or SMT code.
use quote::ToTokens;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    process::{Command, Output},
};
use syn::{Expr, FnArg, Item, ItemFn, Pat, ReturnType};

#[path = "corpus/properties.rs"]
mod properties;

const DEMOS: [&str; 5] = [
    include_str!("../../samples/corpus/unsigned.rs"),
    include_str!("../../samples/corpus/signed.rs"),
    include_str!("../../samples/corpus/control.rs"),
    include_str!("../../samples/corpus/conversions.rs"),
    include_str!("../../samples/corpus/calls.rs"),
];

#[derive(Clone, Copy)]
enum Edit {
    Body(&'static str),
    RemoveRequirement(usize),
    ReplaceRequirement(&'static str),
    ExtraClaim(&'static str),
}

use Edit::{Body, ExtraClaim, RemoveRequirement, ReplaceRequirement};

// Each row names an executable demo and two different seeded faults. Keep
// original specs on implementation mutations. Guard and claim mutations occur
// only in generated, deliberately failing fixtures.
const MUTATIONS: &[(&str, Edit, Edit)] = &[
    ("debit", RemoveRequirement(0), Body("balance - cost - 1")),
    ("replenish", RemoveRequirement(0), Body("stock + stock")),
    (
        "byte_count",
        ReplaceRequirement("words <= 64"),
        Body("words * 2"),
    ),
    (
        "distance",
        Body("hi - lo"),
        Body("if lo <= hi { hi - lo } else { lo }"),
    ),
    (
        "capped",
        RemoveRequirement(1),
        Body("let total = base + extra; if total > 180 { 179 } else { total }"),
    ),
    ("midpoint", RemoveRequirement(0), Body("a / 2 + b / 2")),
    ("full_batches", RemoveRequirement(0), Body("items % size")),
    (
        "page_offset",
        Body("address % 15"),
        ExtraClaim("result < 15"),
    ),
    (
        "packed_len",
        ReplaceRequirement("bits <= 249"),
        Body("bits / 8"),
    ),
    (
        "leftover",
        Body("available - consumed"),
        Body("if available < consumed { consumed - available } else { available - consumed }"),
    ),
    (
        "magnitude",
        RemoveRequirement(0),
        Body("if value < 0 { 0 } else { value }"),
    ),
    (
        "adjust",
        ReplaceRequirement("level + change <= 127"),
        ReplaceRequirement("level + change >= -128"),
    ),
    ("previous", RemoveRequirement(0), Body("t + 1")),
    (
        "duration",
        ReplaceRequirement("start <= end"),
        ReplaceRequirement("end - start <= 127"),
    ),
    ("opposite", RemoveRequirement(0), Body("offset")),
    (
        "scale",
        ReplaceRequirement("x >= -43 && x <= 42"),
        Body("x + x"),
    ),
    ("quotient", RemoveRequirement(0), RemoveRequirement(1)),
    ("residual", RemoveRequirement(0), RemoveRequirement(1)),
    (
        "half",
        Body("if sample < 0 { sample / 2 - 1 } else { sample / 2 }"),
        ExtraClaim("2 * result == sample"),
    ),
    (
        "direction",
        Body("if x < 0 { -1 } else { 1 }"),
        Body("if x < 0 { 1 } else if x == 0 { 0 } else { -1 }"),
    ),
    (
        "take_one",
        Body("if count == 1 { return 0; } count - 1"),
        Body("if count == 0 { return 1; } count - 1"),
    ),
    (
        "optional_fee",
        Body("if enabled { 0 } else { price }"),
        Body("price"),
    ),
    ("changed", Body("first || second"), Body("first == second")),
    (
        "tag_index",
        Body("match tag { -128 => 1, -1 => 0, 0 => 2, _ => 3 }"),
        Body("match tag { -128 => 0, -1 => 1, 0 => 2, _ => 4 }"),
    ),
    (
        "decimal_digit",
        Body("code > 48 && code <= 57"),
        Body("code >= 48 && code <= 58"),
    ),
    (
        "no_full_row",
        Body("total / width == 0 || width == 0"),
        Body("width == 0 || total <= width"),
    ),
    (
        "after",
        RemoveRequirement(0),
        Body("assert!(index > 0); limit - index - 1"),
    ),
    (
        "min_capacity",
        RemoveRequirement(0),
        Body("let mut next = n; next += 1; if next < 5 { next = 4; } next"),
    ),
    (
        "with_header",
        ReplaceRequirement("value <= 126"),
        Body("let payload = value + 2; payload + value"),
    ),
    (
        "clamp",
        Body("if value < -8 { return -7; } if value > 8 { return 8; } value"),
        Body("if value < -8 { return -8; } value"),
    ),
    (
        "wide_sum",
        Body("(left + right) as u16"),
        Body("left as u16 + left as u16"),
    ),
    (
        "signed_delta",
        Body("(current - previous) as i16"),
        Body("current as u8 as i16 - previous as i16"),
    ),
    (
        "low_byte",
        Body("(word / 256) as u8"),
        Body("(word % 255) as u8"),
    ),
    (
        "decode_byte",
        Body("if byte >= 128 { 0 } else { byte as i8 }"),
        ExtraClaim("result >= -127"),
    ),
    (
        "encode_byte",
        Body("if n < 0 { 0 } else { n as u8 }"),
        ExtraClaim("result != 255"),
    ),
    (
        "flag_bit",
        Body("(!flag) as u8"),
        Body("if flag { 2 } else { 0 }"),
    ),
    (
        "next_index",
        Body("(offset + 1) as usize"),
        Body("offset as i8 as usize + 1"),
    ),
    (
        "zero_center",
        Body("(sample - 128) as isize"),
        Body("sample as i8 as isize - 128"),
    ),
    ("step", RemoveRequirement(0), Body("x")),
    ("twice", ReplaceRequirement("n <= 254"), Body("step(n)")),
    (
        "grow_both",
        Body("step(left) as u16 + step(left) as u16"),
        Body("(step(left) + step(right)) as u16"),
    ),
    (
        "guarded_step",
        Body("step(n)"),
        Body("if n < 254 { step(n) } else { n }"),
    ),
];

struct Case {
    name: String,
    original: &'static str,
    item: ItemFn,
}

impl Case {
    fn is_original(&self) -> bool {
        self.name == self.original
    }

    fn conditions(&self, kind: &str) -> String {
        let mut terms = vec![];
        for attr in &self.item.attrs {
            if attr.path().segments.last().unwrap().ident == kind {
                let e = attr.parse_args::<Expr>().unwrap();
                let text = e.to_token_stream().to_string();
                // One explicitly saturating natural subtraction. All other
                // unsigned subtraction in this corpus is guarded or in Rust.
                if self.original == "leftover" && kind == "ensures" {
                    assert_eq!(text, "result == available - consumed");
                    terms.push("result == (available - consumed).max(0)".to_owned());
                } else {
                    terms.push(format!("({text})"));
                }
            }
        }
        if terms.is_empty() {
            assert_eq!(kind, "requires", "missing claim for {}", self.name);
            "true".to_owned()
        } else {
            terms.join(" && ")
        }
    }

    /// Enumerate every input of the listed machine types. Evaluate the body
    /// with overflow checks, then evaluate the contract with wider integers.
    /// A supplied concrete model restricts execution to that one valuation.
    fn oracle(&self, model: Option<&Value>) -> String {
        let name = &self.name;
        let mut vars = vec![];
        let mut loops = String::new();
        let mut widen = String::new();
        for arg in &self.item.sig.inputs {
            let FnArg::Typed(p) = arg else { panic!() };
            let Pat::Ident(id) = &*p.pat else { panic!() };
            let var = id.ident.to_string();
            let ty = p.ty.to_token_stream().to_string();
            let domain = if let Some(values) = model {
                let raw = values[&var]
                    .as_str()
                    .unwrap_or_else(|| panic!("missing {var} for {name}: {values}"));
                format!("[{raw:?}.parse::<{ty}>().unwrap()]")
            } else {
                match ty.as_str() {
                    "bool" => "[false, true]".to_string(),
                    "u8" | "i8" | "u16" => format!("{ty}::MIN..={ty}::MAX"),
                    _ => panic!("select an explicit finite domain for {ty}"),
                }
            };
            writeln!(loops, "for {var} in {domain} {{").unwrap();
            if ty != "bool" {
                writeln!(widen, "let {var} = {var} as i128;").unwrap();
            }
            vars.push(var);
        }
        let ReturnType::Type(_, ty) = &self.item.sig.output else {
            panic!()
        };
        let cast_result = if ty.to_token_stream().to_string() == "bool" {
            ""
        } else {
            "let result = result as i128;"
        };
        // Capture original arguments before shadowing. The requires and
        // ensures clauses both see entry values, including for mutable locals.
        let (args, close) = (vars.join(", "), "}".repeat(vars.len()));
        let requires = self.conditions("requires");
        let ensures = self.conditions("ensures");
        let valid = self.is_original();
        format!(
            r#"
        {{
            let mut tested = 0;
            let mut failed = false;
            'domain: {loops}
                let run = || {name}({args});
                {widen}
                if {requires} {{
                    tested += 1;
                    let ok = match std::panic::catch_unwind(run) {{
                        Ok(result) => {{ {cast_result} {ensures} }}
                        Err(_) => false,
                    }};
                    if !ok {{
                        failed = true;
                        break 'domain;
                    }}
                }}
            {close}
            assert!(tested != 0, "empty domain: {name}");
            assert_eq!(!failed, {valid}, "mismatch: {name}");
        }}
        "#
        )
    }
}

fn cases() -> Vec<Case> {
    let mut sources = BTreeMap::new();
    for file in DEMOS {
        for item in syn::parse_file(file).unwrap().items {
            let Item::Fn(f) = item else { panic!() };
            assert!(sources.insert(f.sig.ident.to_string(), f).is_none());
        }
    }
    let mut all = vec![];
    for &(name, one, two) in MUTATIONS {
        let item = sources.remove(name).unwrap();
        for (idx, edit) in [one, two].into_iter().enumerate() {
            let mut mutant = item.clone();
            let label = format!("bad_{}_{name}", idx + 1);
            mutant.sig.ident = syn::parse_str(&label).unwrap();
            let requirement = |n| {
                item.attrs
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.path().segments.last().unwrap().ident == "requires")
                    .nth(n)
                    .unwrap()
                    .0
            };
            match edit {
                Body(body) => mutant.block = syn::parse_str(&format!("{{{body}}}")).unwrap(),
                RemoveRequirement(n) => {
                    mutant.attrs.remove(requirement(n));
                }
                ReplaceRequirement(s) => {
                    let expr: Expr = syn::parse_str(s).unwrap();
                    mutant.attrs[requirement(0)] = syn::parse_quote!(#[provably::requires(#expr)]);
                }
                ExtraClaim(s) => {
                    let expr: Expr = syn::parse_str(s).unwrap();
                    mutant
                        .attrs
                        .push(syn::parse_quote!(#[provably::ensures(#expr)]));
                }
            }
            all.push(Case {
                name: label,
                original: name,
                item: mutant,
            });
        }
        all.push(Case {
            name: name.to_string(),
            original: name,
            item,
        });
    }
    assert!(
        sources.is_empty(),
        "missing mutations for {:?}",
        sources.keys()
    );
    all
}

fn output(out: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn run_oracle(cases: &[Case], witnesses: Option<&BTreeMap<String, Value>>) {
    let mut source = String::new();
    let mut checks = String::new();
    for case in cases {
        let mut bare = case.item.clone();
        bare.attrs.clear();
        writeln!(source, "{}", bare.to_token_stream()).unwrap();
        let model = witnesses.and_then(|w| w.get(&case.name));
        if witnesses.is_none() || model.is_some() {
            checks.push_str(&case.oracle(model));
        }
    }
    // Suppress *expected* panics inside the corpus, never test failures.
    // The signal is the program's exit code, never an empty output stream.
    writeln!(
        source,
        r#"fn main() {{
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {{
            let message = info.to_string();
            if message.contains("mismatch:") || message.contains("empty domain:") {{
                default_hook(info);
            }}
        }}));
        {checks}
    }}"#
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oracle.rs");
    let exe = dir.path().join("oracle");
    fs::write(&path, source).unwrap();
    let built = Command::new("rustc")
        .args([
            "--edition=2024",
            "-Coverflow-checks=yes",
            "-Cpanic=unwind",
            "-Awarnings",
        ])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "oracle compilation failed: {}",
        output(&built)
    );
    let run = Command::new(exe).output().unwrap();
    assert!(run.status.success(), "oracle disagrees: {}", output(&run));
}

#[test]
fn exhaustive_compiled_oracle() {
    run_oracle(&cases(), None);
}

fn verify(source: &str) -> Output {
    verify_with("z3", source)
}

fn verify_with(backend: &str, source: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.rs");
    fs::write(&file, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(file)
        .args([
            "--backend",
            backend,
            "--format",
            "json",
            "--no-cache",
            "--jobs",
            "2",
        ])
        .output()
        .unwrap()
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn z3_agrees_with_compiled_oracle() {
    compare_backend("z3");
}

#[test]
#[ignore = "requires the compiler adapter, AnTT and Z3"]
fn antt_agrees_with_compiled_oracle() {
    compare_backend("antt");
}

fn compare_backend(backend: &str) {
    let cases = cases();
    // No reliance on test execution order or another test having run.
    run_oracle(&cases, None);
    let source = cases
        .iter()
        .map(|c| c.item.to_token_stream().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let out = verify_with(backend, &source);
    let report: Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", output(&out)));
    assert_eq!(report["schema_version"], 1);
    let mut expected: BTreeSet<_> = cases.iter().map(|c| c.name.as_str()).collect();
    let mut witnesses = BTreeMap::new();
    let mut errors = vec![];
    for row in report["results"].as_array().unwrap() {
        let name = row["function"]
            .as_str()
            .unwrap()
            .rsplit("::")
            .next()
            .unwrap();
        assert!(
            expected.remove(name),
            "unexpected or duplicate result: {row}"
        );
        let valid = !name.starts_with("bad_");
        let status = row["status"].as_str().unwrap();
        let pass = if valid {
            status == "Proven"
                && row["code"] == "PV0000"
                && row["backend"]
                    .as_str()
                    .is_some_and(|b| b.to_lowercase().contains(backend))
                && row["obligations"].as_u64().is_some_and(|v| v > 0)
                && row["cached"] == false
        } else {
            let model = &row["counterexample"];
            if model.is_object() {
                witnesses.insert(name.to_owned(), model.clone());
            }
            model.is_object()
                && status == "Disproven"
                && row["code"] == "PV0001"
                && matches!(row["replay"]["outcome"].as_str(), Some("panic" | "value"))
        };
        if !pass {
            errors.push(format!("{name}: {status} {}", row["message"]));
        }
    }
    assert!(expected.is_empty(), "missing results: {expected:?}");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert_eq!(out.status.code(), Some(1), "failing batch must exit 1");
    assert_eq!(witnesses.len(), 2 * MUTATIONS.len());
    run_oracle(&cases, Some(&witnesses));
}

/// These used to produce a successful exit or had no reliable way to signal
/// vacuity. A rejected file and an explicitly unproved theorem are both safe.
#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn adversarial_inputs_fail_closed() {
    for (risk, source) in [
        (
            "duplicate source functions",
            "#[ensures(result == x)] fn f(x: u8) -> u8 { x } #[ensures(result == y)] fn f(y: u8) -> u8 { y }",
        ),
        (
            "out-of-range input",
            "#[requires(x == 256)] #[ensures(result < x)] fn f(x: u8) -> u8 { x + 1 }",
        ),
        (
            "jointly unsatisfiable inputs",
            "#[requires(x < y)] #[requires(y <= x)] #[ensures(result != x)] fn f(x: i8, y: i8) -> i8 { x }",
        ),
        (
            "reserved return identifier",
            "#[ensures(result == r#result)] fn f(r#result: u8) -> u8 { 0 }",
        ),
        (
            "invalid boolean under simplification",
            "#[ensures(true || 17)] fn f(x: u8) -> u8 { x }",
        ),
        (
            "double negation of an integer",
            "#[ensures(!!1 == 1)] fn f(x: u8) -> u8 { x }",
        ),
        (
            "hand-written assumption hidden in documentation",
            r#"#[doc="provably:requires(x == 0)"] #[ensures(result == x)] fn f(x: u8) -> u8 { 0 }"#,
        ),
        (
            "column-sensitive expansion after attribute rewriting",
            "#[provably::ensures(result == 72)] pub fn column_probe(y:u8)->u32{column!()}",
        ),
        (
            "hidden unsafe block",
            "#[ensures(result == x)] fn f(x: u8) -> u8 { unsafe { x } }",
        ),
        (
            "float input",
            "#[ensures(result == x)] fn f(x: f32) -> f32 { x }",
        ),
        (
            "contract on unknown variable",
            "#[ensures(result == typo)] fn f(x: u8) -> u8 { x }",
        ),
        (
            "indirect call",
            "#[ensures(result == x)] fn f(x: u8, apply: fn(u8) -> u8) -> u8 { apply(x) }",
        ),
        (
            "no reachable return",
            "#[ensures(result != x)] fn f(x: u8) -> u8 { loop {} }",
        ),
        (
            "cycle of promises",
            "#[ensures(result == x)] fn f(x: u8) -> u8 { g(x) } #[ensures(result == x)] fn g(x: u8) -> u8 { f(x) }",
        ),
    ] {
        let out = verify(source);
        assert!(!out.status.success(), "{risk}: {}", output(&out));
        if let Ok(report) = serde_json::from_slice::<Value>(&out.stdout)
            && let Some(rows) = report["results"].as_array()
        {
            assert!(
                rows.iter().all(|row| row["status"] != "Proven"),
                "{risk}: {report}"
            );
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn modular_calls_do_not_inherit_failed_or_fictitious_proofs() {
    let out = verify(
        r#"
        #[requires(n < 255)]
        #[ensures(result == n + 1)]
        fn broken(n: u8) -> u8 { n }

        #[requires(n < 255)]
        #[ensures(result == n + 1)]
        fn relies(n: u8) -> u8 { broken(n) }

        #[ensures(result <= 1)]
        fn parity(n: u8) -> u8 { n % 2 }

        #[ensures(result)]
        fn distinct(x: u8, y: u8) -> bool { parity(x) == parity(y) }

        #[ensures(result <= 1)]
        fn zero(n: u8) -> u8 { 0 }

        #[ensures(result == 0)]
        fn underspecified(n: u8) -> u8 { zero(n) }
    "#,
    );
    assert!(!out.status.success());
    let report: Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", output(&out)));
    let status = |name: &str| {
        report["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["function"].as_str().unwrap().rsplit("::").next() == Some(name))
            .unwrap_or_else(|| panic!("missing {name} in {report}"))["status"]
            .as_str()
            .unwrap()
    };
    assert!(
        matches!(status("broken"), "Disproven" | "Unknown"),
        "{report}"
    );
    assert_eq!(status("relies"), "Blocked", "{report}");
    assert_eq!(status("parity"), "Proven", "{report}");
    assert!(
        matches!(status("distinct"), "Disproven" | "Unknown"),
        "{report}"
    );
    assert_eq!(status("zero"), "Proven", "{report}");
    // A model choosing 1 for zero() fits its contract, but cannot be replayed.
    assert_ne!(status("underspecified"), "Disproven", "{report}");
}
