//! Minimized programs from the second adversarial review. Exercise contract
//! transport through rustc and the same CLI pipeline used for real projects.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn check(dir: &Path, args: &[&str], success: bool) -> Vec<Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .current_dir(dir)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .args([
            "check",
            "--format",
            "json",
            "--backend",
            "z3",
            "--jobs",
            "1",
            "--no-cache",
        ])
        .args(args)
        .output()
        .unwrap();
    let log = || {
        format!(
            "{args:?} {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    assert_eq!(output.status.success(), success, "{}", log());
    let report: Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", log()));
    assert_eq!(report["schema_version"], 1);
    let rows = report["results"].as_array().unwrap();
    assert!(!rows.is_empty(), "{}", log());
    assert_eq!(
        rows.iter().all(|r| r["status"] == "Proven"),
        success,
        "{}",
        log()
    );
    rows.clone()
}

fn row<'a>(rows: &'a [Value], name: &str, status: &str) -> &'a Value {
    let hits = rows
        .iter()
        .filter(|r| r["function"].as_str().unwrap().rsplit("::").next() == Some(name))
        .collect::<Vec<_>>();
    assert_eq!(hits.len(), 1, "{name} in {rows:?}");
    let r = hits[0];
    assert_eq!(r["status"], status, "{r}");
    if status == "Unknown" {
        assert_eq!(r["code"], "PV0002");
        assert!(r["replay"].is_null(), "{r}");
    }
    r
}

fn rejected(rows: &[Value]) -> &str {
    assert_eq!(rows.len(), 1, "{rows:?}");
    let r = row(rows, "<selection>", "Unsupported");
    assert_eq!(r["code"], "PV0003");
    r["message"].as_str().unwrap()
}

#[test]
fn standalone_rejects_hidden_attributes_and_invalid_marker_sites_before_compilation() {
    let dir = tempfile::tempdir().unwrap();
    for source in [
        r#"#[ensures(result == x)] fn f(x:u8)->u8 { #[r#cfg(feature="danger")] {return 0;} x }"#,
        r#"#[ensures(result == x)] fn f(x:u8)->u8 { #[r#cfg_attr(all(), cfg(feature="danger"))] {return 0;} x }"#,
        r#"#![r#cfg(all())] #[ensures(result == x)] fn f(x:u8)->u8{x}"#,
        r#"#[ensures(result == x)] fn f(x:u8)->u8 { #![r#allow(unused)] x }"#,
        r#"#[ensures(result == x)] fn f(x:u8)->u8 { #[doc="provably:requires(y==0)"] #[doc="provably:ensures(result==y)"] fn inner(y:u8)->u8{0} x }"#,
        r#"#[doc="provably:requires(x==0)"] #[ensures(result == x)] fn f(x:u8)->u8{0}"#,
        "#[derive(Verify)] #[ensures(result == x)] fn f(x:u8)->u8{x}",
        "#[invariant(true)] #[ensures(result == x)] fn f(x:u8)->u8{x}",
        "#[::requires(x==0)] #[ensures(result == x)] fn f(x:u8)->u8{0}",
        "#[r#requires(x==0)] #[ensures(result == x)] fn f(x:u8)->u8{0}",
        "#[invariant(self.x==0)] struct S{x:u8} #[ensures(result==0)] fn f(s:S)->u8{s.x}",
        "#[derive(Ver ify)] #[invariant(self.x==0)] struct S{x:u8} #[ensures(result==0)] fn f(s:S)->u8{s.x}",
        "#[derive(provably::Ver ify)] struct S; #[verify] fn f(){}",
        "#[derive{Verify}] struct S; #[verify] fn f(){}",
        "#[derive[Verify]] struct S; #[verify] fn f(){}",
        "\u{feff}\u{feff}#[ensures(result == x)] fn f(x:u8)->u8{x}",
    ] {
        fs::write(dir.path().join("case.rs"), source).unwrap();
        let reports = check(dir.path(), &["case.rs"], false);
        let message = rejected(&reports);
        assert!(
            !message.contains("rustc failed") && !message.contains("missing compiler adapter"),
            "{source} reached the compiler: {message}"
        );
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn standalone_offsets_remain_bound_to_the_program_after_a_bom_and_multibyte_text() {
    let dir = tempfile::tempdir().unwrap();
    let source = "\u{feff}use provably::prelude::*;\r\n\
        /// A multibyte comment Ω\r\n\
        #[ensures(result == α)]\r\n\
        pub fn identity(α:u8)->u8 { α }\r\n";
    let path = dir.path().join("case.rs");
    fs::write(&path, source).unwrap();
    let valid = check(dir.path(), &["case.rs"], true);
    assert_eq!(row(&valid, "identity", "Proven")["span"]["line"], 4);
    fs::write(&path, source.replace("{ α }", "{ 0 }")).unwrap();
    let mutant = check(dir.path(), &["case.rs"], false);
    let failure = row(&mutant, "identity", "Disproven");
    assert_ne!(failure["counterexample"]["α"], "0");
    assert_eq!(failure["replay"]["outcome"], "value");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn a_sequence_prefix_cannot_bound_the_logical_length_or_an_induction_step() {
    let dir = tempfile::tempdir().unwrap();
    let sum = r#"
        #[loop_invariant(iter.start <= input.len())]
        #[loop_invariant(iter.end == input.len())]
        #[loop_invariant(total <= iter.start * 255)]
        #[decreases(iter.end - iter.start)]
        #[ensures(result <= input.len() * 255)]
        fn sum(input:&[u8])->u16 {
            let mut total = 0u16;
            for i in 0..input.len() { total += input[i] as u16; }
            total
        }
    "#;
    let bounded = format!("#[requires(input.len() <= 16)]{sum}");
    let unbounded = sum.replace("fn sum", "fn unbounded");
    let shifted = bounded
        .replace("fn sum", "fn shifted")
        .replace("input[i]", "input[i+1]");
    let observations = r#"
        #[ensures(result == data.get(99).is_some())]
        fn large(data: &[u8]) -> bool { data.len() >= 100 }
        #[ensures(result <= 16)]
        fn length(data: &[u8]) -> usize { data.len() }
        #[requires(data.len() == 17)]
        #[ensures(result == data.get(15).unwrap_or(0))]
        fn last_visible(data: &[u8]) -> u8 { data[15] }
        #[requires(data.len() == 17)]
        #[ensures(result == data.get(16).unwrap_or(0))]
        fn past_prefix(data: &[u8]) -> u8 { data[16] }
        #[ensures(result == data.get(0).unwrap_or(1))]
        fn wrong_default(data: &[u8]) -> u8 { if data.is_empty() {0} else {data[0]} }
    "#;
    let source = [bounded.as_str(), &unbounded, &shifted, observations].concat();
    fs::write(dir.path().join("case.rs"), source).unwrap();
    let results = check(dir.path(), &["case.rs"], false);
    assert_eq!(results.len(), 8);
    for name in ["sum", "large", "last_visible"] {
        row(&results, name, "Proven");
    }
    let length = |r: &Value, key: &str| {
        r["counterexample"][key]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let unbounded = row(&results, "unbounded", "Unknown");
    assert!(length(unbounded, "input.len") > 16);
    assert!(unbounded["message"].as_str().unwrap().contains("prefix"));
    let shifted = row(&results, "shifted", "Unknown");
    assert!((1..=16).contains(&length(shifted, "input.len")));
    assert!(
        shifted["message"]
            .as_str()
            .unwrap()
            .contains("out of bounds")
    );
    assert!(length(row(&results, "length", "Unknown"), "data.len") > 16);
    assert_eq!(
        length(row(&results, "wrong_default", "Unknown"), "data.len"),
        0
    );
    let past = row(&results, "past_prefix", "Unknown");
    assert_eq!(length(past, "data.len"), 17);
    assert!(
        past["message"]
            .as_str()
            .unwrap()
            .contains("modeled sequence prefix")
    );
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        format!(
            r#"[package]
name = "boundary"
version = "0.1.0"
edition = "2024"
[lib]
path = "lib.rs"
[features]
danger = []
[dependencies]
provably = {{ path = {root:?} }}
"#
        ),
    )
    .unwrap();
    dir
}

#[test]
#[ignore = "requires the compiler adapter, Cargo and Z3"]
fn only_the_contract_macro_can_add_a_precondition_from_documentation() {
    let dir = project();
    let lib = dir.path().join("lib.rs");
    let body = "#[provably::ensures(result == x)] pub fn f(x:u8)->u8{0}";
    for prefix in [
        r#"#[doc="provably:requires(x==0)"]"#,
        "///provably:requires(x==0)\n",
        r#"#[r#doc="provably:requires(x==0)"]"#,
        r#"#[doc=concat!("provably:", "requires(x==0)")] "#,
        r#"#[cfg_attr(all(),doc="provably:requires(x==0)")] "#,
    ] {
        fs::write(&lib, format!("{prefix}{body}")).unwrap();
        let reports = check(dir.path(), &[], false);
        let message = rejected(&reports);
        assert!(
            message.contains("reserved documentation prefix"),
            "{prefix}: {message}"
        );
    }
    fs::write(
        &lib,
        format!(
            "use provably::requires as gate; #[cfg_attr(feature=\"danger\",gate(x==0))] {body}"
        ),
    )
    .unwrap();
    let absent = check(dir.path(), &[], false);
    let failure = row(&absent, "f", "Unknown");
    assert_ne!(failure["counterexample"]["x"], "0");
    assert!(
        failure["specification"]["requires"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let active = check(dir.path(), &["--features", "danger"], true);
    let valid = row(&active, "f", "Proven");
    assert_eq!(
        valid["specification"]["requires"].as_array().unwrap().len(),
        1
    );

    fs::write(&lib, "#[provably::ensures(false)] pub struct Counter(u8); #[provably::ensures(result == x)] pub fn f(x:u8)->u8{x}").unwrap();
    rejected(&check(dir.path(), &[], false));
}

#[test]
#[ignore = "requires the compiler adapter, Cargo and Z3"]
fn cargo_preserves_expression_fragment_precedence_in_contracts_and_invariants() {
    let dir = project();
    // Rust wraps $e:expr in an invisible delimiter. Printing the raw token
    // stream used to silently change 2 * (x + 1) into 2 * x + 1.
    fs::write(
        dir.path().join("lib.rs"),
        r#"
        macro_rules! functions {
            ($x:ident, $e:expr) => {
                #[provably::ensures(result == 2 * $e)]
                pub fn grouped($x:u8)->u16 { 2 * (($x as u16) + 1) }
                #[provably::ensures(result == 2 * $e)]
                pub fn flattened($x:u8)->u16 { 2 * ($x as u16) + 1 }
            };
        }
        functions!(x, x + 1);
        macro_rules! constraints {
            ($e:expr) => {
                #[derive(provably::Verify)]
                #[invariant(self.value == 2 * $e)]
                pub struct Counter { pub value: u8 }
                #[provably::ensures(result == 4)]
                pub fn four(c:Counter)->u8 { c.value }
                #[provably::ensures(result == 3)]
                pub fn three(c:Counter)->u8 { c.value }
            };
        }
        constraints!(1 + 1);
    "#,
    )
    .unwrap();
    let results = check(dir.path(), &[], false);
    assert_eq!(results.len(), 4);
    row(&results, "grouped", "Proven");
    row(&results, "four", "Proven");
    row(&results, "flattened", "Unknown");
    let three = row(&results, "three", "Unknown");
    assert_eq!(three["counterexample"]["c.value"], "4");
}
