#[path = "../../samples/pure.rs"]
mod examples;

use serde_json::Value;
use std::process::Command;

const DEMO: &str = include_str!("../../samples/pure.rs");

fn run(backend: &str, source: &str, filter: Option<&str>) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pure.rs");
    std::fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
    cmd.arg(&file)
        .args(["--backend", backend, "--format", "json"]);
    if let Some(name) = filter {
        cmd.args(["--function", name]);
    }
    let output = cmd.output().unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = report["results"].as_array().unwrap();
    assert_eq!(
        output.status.success(),
        rows.iter().all(|r| r["status"] == "Proven"),
        "{report}"
    );
    rows.clone()
}

#[test]
fn compiled_contracts_agree_on_the_byte_domain() {
    for x in 0..=255 {
        if x < 254 {
            assert_eq!(examples::advance_two(x), examples::next(examples::next(x)));
        }
        assert_eq!(examples::saturate(x), x.saturating_add(1));
        if examples::high(x) {
            assert_eq!(examples::low_part(x), x % 128);
        }
    }
}

#[test]
#[ignore = "requires real adapter, Z3 and AnTT"]
fn checked_definitions_are_real_dependencies_for_both_backends() {
    for mode in ["z3", "antt"] {
        let rows = run(mode, DEMO, None);
        assert_eq!(rows.len(), 5, "{rows:?}");
        assert!(rows.iter().all(|r| r["status"] == "Proven"), "{rows:?}");
        assert_eq!(rows[2]["dependencies"], serde_json::json!(["next"]));
        assert_eq!(
            rows[2]["specification"]["definitions"]["next"]["spec"]["requires"],
            rows[0]["specification"]["requires"]
        );
        let broken = DEMO.replace("n + 1\n}", "n\n}");
        assert_ne!(broken, DEMO);
        let blocked = run(mode, &broken, Some("advance_two"));
        assert_eq!(blocked.len(), 2, "{blocked:?}");
        assert_eq!(blocked[0]["status"], "Disproven", "{blocked:?}");
        assert_eq!(blocked[1]["status"], "Blocked", "{blocked:?}");
        let fault = DEMO.replace("x + 2", "x + 1");
        let rows = run(mode, &fault, Some("advance_two"));
        assert_eq!(rows[1]["status"], "Disproven", "{rows:?}");
        assert!(
            rows[1]["replay"]["z3_unique_result"].is_string(),
            "{rows:?}"
        );
    }
}

#[test]
#[ignore = "requires real adapter and Z3"]
fn missing_side_conditions_and_invalid_pure_summaries_never_prove() {
    let bad = r#"
        #[pure] #[requires(n < 255)] #[ensures(result==n+1)] fn next(n:u8)->u8{n+1}
        #[pure] #[ensures(result>=n)] fn weak(n:u8)->u8{n}
        #[ensures(result==n)] fn impure(n:u8)->u8{n}
        #[pure] #[ensures(result==result)] fn circular(n:u8)->u8{n}
        #[pure] #[ensures(result==x)] fn identity(x:u8)->u8{x}
        #[ensures(result==crate::next(x))] fn domain(x:u8)->u8{if x==255 {0}else{x+1}}
        #[ensures(crate::identity(x+1)==crate::identity(x+1))] fn range(x:u8)->u8{x}
        #[ensures(result==crate::weak(x))] fn no_eq(x:u8)->u8{x}
        #[ensures(result==crate::impure(x))] fn no_pure(x:u8)->u8{x}
        #[ensures(result==crate::circular(x))] fn no_definition(x:u8)->u8{x}
        #[ensures(result==crate::not_here(x))] fn missing(x:u8)->u8{x}
        #[ensures(result==crate::next(true))] fn sort(x:u8)->u8{x}
        #[ensures(result==crate::identity(x,x))] fn extra(x:u8)->u8{x}
        #[pure] #[ensures(result==crate::bad(x))] fn bad(x:u8)->u8{x}
    "#;
    let rows = run("z3", bad, None);
    for name in [
        "domain",
        "range",
        "no_eq",
        "no_pure",
        "no_definition",
        "missing",
        "sort",
        "extra",
        "bad",
    ] {
        let r = rows
            .iter()
            .find(|row| row["function"] == name)
            .unwrap_or_else(|| panic!("{rows:?}"));
        if matches!(name, "domain" | "range") {
            assert_eq!(r["status"], "Unknown", "{r}");
            assert!(
                r["message"].as_str().unwrap().contains("definedness"),
                "{r}"
            );
        } else {
            assert_eq!(r["status"], "Unsupported", "{r}");
        }
    }
}
