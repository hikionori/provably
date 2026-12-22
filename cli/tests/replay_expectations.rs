//! Test examples must never choose an arbitrary output allowed by a contract.
use serde_json::Value;
use std::process::Command;

fn check(source: &str, backend: &str) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("expected.rs");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&file)
        .args(["--backend", backend, "--no-cache", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    data["results"].as_array().unwrap().clone()
}

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn unique_output_uses_the_full_contract_and_machine_domain() {
    let cases = r#"
        #[requires(x==i128::MIN)] #[ensures(result==x)] fn min(x:i128)->i128{0}
        #[requires(x==u128::MAX)] #[ensures(result==x)] fn max(x:u128)->u128{0}
        #[requires(x==17)] #[ensures(result>=x)] #[ensures(result<=x)]
        fn narrow(x:u8)->u8{0}
        #[ensures(result!=x)] fn negate(x:bool)->bool{x}
        #[ensures(result>=x)] fn overflow(x:u8)->u8{x+1}
        #[ensures(result>0)] fn many(x:u8)->u8{0}
        #[ensures(result>255)] fn impossible(x:u8)->u8{0}
        #[ensures(result==x)] #[ensures(result!=x)] fn inconsistent(x:u8)->u8{x}
        #[verify] fn safety(x:u8)->u8{x+1}
    "#;
    let rows = check(cases, "z3");
    assert_eq!(rows.len(), 9);
    for row in rows {
        assert_eq!(row["status"], "Disproven", "{row}");
        let replay = &row["replay"];
        let expected = &replay["z3_unique_result"];
        match row["function"].as_str().unwrap() {
            "min" => assert_eq!(*expected, format!("{}i128", i128::MIN)),
            "max" => assert_eq!(*expected, format!("{}u128", u128::MAX)),
            "narrow" => assert_eq!(expected, "17u8"),
            "negate" => {
                let truth = replay["value"] == "true";
                assert_eq!(*expected, (!truth).to_string());
            }
            "overflow" => {
                assert_eq!(replay["outcome"], "panic");
                assert_eq!(expected, "255u8");
            }
            "many" | "impossible" | "inconsistent" | "safety" => {
                assert!(replay.get("z3_unique_result").is_none(), "{row}");
            }
            _ => panic!("unexpected result {row}"),
        }
    }
}

#[test]
#[ignore = "requires compiler adapter, Z3 and AnTT"]
fn optional_z3_expectation_is_separate_from_the_proof_backend() {
    let rows = check(
        "#[requires(x==7)] #[ensures(result==x+1)] fn wrong(x:u8)->u8{x}",
        "antt",
    );
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["backend"], "antt");
    assert_eq!(row["status"], "Disproven", "{row}");
    assert_eq!(row["replay"]["value"], "7u8");
    assert_eq!(row["replay"]["z3_unique_result"], "8u8");
}

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn undefined_postconditions_are_neither_counterexamples_nor_expected_outputs() {
    let rows = check(
        r#"
        #[ensures(result != 0)] #[ensures(1 / result == 0)] fn undefined(x:u8)->u8{0}
        #[ensures(result == 0)] #[ensures(1 / result == 0)] fn impossible(x:u8)->u8{1}
        #[ensures(result == 2)] #[ensures(1 / result == 0)] fn unique(x:u8)->u8{1}
        #[ensures(result == 0 || result == 1 / result)] fn guarded(x:u8)->u8{3}
    "#,
        "z3",
    );
    assert_eq!(rows.len(), 4);
    for row in rows {
        if row["function"] == "undefined" {
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(row["replay"].is_null(), "{row}");
        } else {
            assert_eq!(row["status"], "Disproven", "{row}");
            if row["function"] == "unique" {
                assert_eq!(row["replay"]["z3_unique_result"], "2u8", "{row}");
            } else {
                assert!(row["replay"].get("z3_unique_result").is_none(), "{row}");
            }
        }
    }
}

#[test]
#[cfg(unix)]
#[ignore = "requires compiler adapter, Z3 and a POSIX shell"]
fn optional_output_failures_leave_the_concrete_violation_intact() {
    use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf};

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("witness.rs");
    fs::write(
        &file,
        "#[requires(x==7)] #[ensures(result==x+1)] fn wrong(x:u8)->u8{x}",
    )
    .unwrap();
    let tool = dir.path().join("z3-filter");
    let marker = dir.path().join("requested");
    // Only corrupt the optional output query. The initial verification,
    // concrete input model and check of the compiled replay all use real Z3.
    fs::write(
        &tool,
        r#"#!/bin/sh
input=$(cat)
case "$input" in
  *'(assert (not false))'*)
    echo "$FAILURE" > "$MARKER"
    case "$FAILURE" in
      timeout) exec sleep 60 ;;
      unknown) echo unknown; exit ;;
      *) case "$input" in
           *'(eval v0 '*) printf 'sat\n%s\n' "$FAILURE"; exit ;;
         esac ;;
    esac ;;
esac
printf '%s\n' "$input" | "$REAL_Z3" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let z3 = env::var_os("Z3").map(PathBuf::from).unwrap_or_else(|| {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/tools/z3/bin/z3");
        if bundled.is_file() {
            bundled
        } else {
            PathBuf::from("z3")
        }
    });
    for failure in ["unknown", "true", "256", "9", "timeout"] {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .env("Z3", &tool)
            .env("REAL_Z3", &z3)
            .env("MARKER", &marker)
            .env("FAILURE", failure)
            .arg(&file)
            .args([
                "--backend",
                "z3",
                "--no-cache",
                "--format",
                "json",
                "--timeout-ms",
                "3000",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let row = &data["results"][0];
        assert_eq!(row["status"], "Disproven", "{row}");
        assert_eq!(row["replay"]["value"], "7u8");
        assert_eq!(fs::read_to_string(&marker).unwrap().trim(), failure);
        assert!(row["replay"].get("z3_unique_result").is_none(), "{row}");
    }
}
