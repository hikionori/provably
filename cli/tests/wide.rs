//! The verifier's host representation must not narrow the values it proves.
use serde_json::Value;
use std::process::Command;

fn check(source: &str, backend: &str) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wide.rs");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&file)
        .args(["--backend", backend, "--no-cache", "--format", "json"])
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    data["results"].as_array().unwrap().clone()
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn full_width_domains() {
    let source = include_str!("../../samples/wide.rs");
    for backend in ["z3", "antt"] {
        let results = check(source, backend);
        assert_eq!(results.len(), 8, "{results:?}");
        for row in results {
            assert_eq!(row["status"], "Proven", "{row}");
        }
    }
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn replay_extreme_inputs() {
    let source = r#"
        #[ensures(result>x)] fn add(x:u128)->u128{x+1}
        #[ensures(result==-x)] fn neg(x:i128)->i128{-x}
        #[ensures(result==0)] fn rem(x:i128)->i128{x % -1}
        #[requires(x==u128::MAX)] #[ensures(result==0)] fn narrow(x:u128)->i8{x as i8}
        #[requires(x==i128::MIN)] #[ensures(result==0)] fn cast(x:i128)->u128{x as u128}
    "#;
    for backend in ["z3", "antt"] {
        let results = check(source, backend);
        assert_eq!(results.len(), 5, "{results:?}");
        for row in results {
            let arg = if matches!(row["function"].as_str(), Some("add" | "narrow")) {
                u128::MAX.to_string()
            } else {
                i128::MIN.to_string()
            };
            assert_eq!(row["counterexample"]["x"], arg, "{row}");
            assert_eq!(row["status"], "Disproven", "{row}");
        }
    }
}

#[test]
#[ignore = "requires compiler driver and Z3"]
fn reject_unrepresentable_or_vacuous_contracts() {
    for (input, status) in [
        (
            "#[requires(x>u128::MAX)] #[ensures(false)] fn f(x:u128)->u128{x}",
            "Blocked",
        ),
        (
            "#[ensures(result<340282366920938463463374607431768211456)] fn f(x:u128)->u128{x}",
            "Unsupported",
        ),
        (
            "#[requires(x<i128::MIN)] #[ensures(false)] fn f(x:i128)->i128{x}",
            "Blocked",
        ),
    ] {
        let rows = check(input, "z3");
        assert_eq!(rows[0]["status"], status, "{rows:?}");
    }
}
