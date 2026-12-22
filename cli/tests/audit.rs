//! Regressions from the independent audit at c8b3c4c. The twelve generated
//! edits are verbatim copies of the flagged standalone cases. The other
//! witnesses retain the original contracts and bodies.
use serde_json::Value;
use std::{fs, process::Command};

fn verify(text: &str, backend: &str, count: usize, exit: i32) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.rs");
    fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&path)
        .args([
            "--format",
            "json",
            "--backend",
            backend,
            "--no-cache",
            "--jobs",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(rows.len(), count);
    assert_eq!(doc["coverage"][0]["checked"], count);
    assert_eq!(doc["coverage"][0]["omitted"], serde_json::json!([]));
    for r in rows {
        assert_eq!(r["backend"], backend);
        assert_eq!(r["cached"], false);
        assert!(r["obligations"].as_u64().is_some_and(|n| n > 0));
        assert_ne!(r["status"], "InternalError", "{r}");
    }
    rows.clone()
}

#[test]
#[ignore = "requires driver, AnTT, Z3 and compiled replay"]
fn twelve_rewrite_misses_replay_real_mismatches() {
    let source = include_str!("audit/conditional.rs");
    for backend in ["antt", "z3"] {
        let mut names = std::collections::BTreeSet::new();
        for row in verify(source, backend, 12, 1) {
            let name = row["function"].as_str().unwrap();
            assert!(source.contains(&format!("fn {name}(")) && names.insert(name.to_owned()));
            assert_eq!(row["status"], "Disproven", "{row}");
            assert_eq!(row["replay"]["outcome"], "value");
            for key in ["x", "y"] {
                let n = row["counterexample"][key]
                    .as_str()
                    .unwrap()
                    .parse::<i8>()
                    .unwrap();
                assert!((-4..=4).contains(&n));
            }
            assert_ne!(row["replay"]["z3_unique_result"], row["replay"]["value"]);
        }
    }
}

#[test]
#[ignore = "requires driver, AnTT, Z3 and compiled replay"]
fn neutral_syntax_does_not_mask_a_bad_branch() {
    let src = include_str!("audit/plus_zero.rs");
    for backend in ["antt", "z3"] {
        for input in [src.to_owned(), src.replace(" + 0", "")] {
            let row = &verify(&input, backend, 1, 1)[0];
            assert_eq!(row["status"], "Disproven");
            assert_eq!(row["counterexample"]["x"], "1");
            assert_ne!(row["counterexample"]["y"], "2");
            assert_eq!(row["replay"]["z3_unique_result"], "2i8");
        }
        assert_eq!(
            verify(&src.replace("x <= 0", "x <= 1"), backend, 1, 0)[0]["status"],
            "Proven"
        );
    }
}

#[test]
#[ignore = "requires driver, AnTT and Z3"]
fn a_failed_mutable_contract_remains_an_unconfirmed_candidate() {
    for backend in ["antt", "z3"] {
        for row in verify(include_str!("audit/mutable.rs"), backend, 7, 1) {
            match row["function"].as_str().unwrap() {
                "point_array_wrong" | "store_wrong" | "case_7" => {
                    assert_eq!(row["status"], "Unknown", "{row}");
                    assert!(row["counterexample"].is_object());
                    assert!(row["replay"].is_null());
                }
                "point_array" | "flip" | "store" | "set" => assert_eq!(row["status"], "Proven"),
                _ => panic!("unexpected case"),
            }
        }
    }
}
