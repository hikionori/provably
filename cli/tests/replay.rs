//! Executing a candidate is optional. A model alone never establishes a failure.
use serde_json::Value;
use std::process::Command;

#[test]
#[ignore = "requires compiler driver and Z3"]
fn replay_is_explicitly_suppressible_and_respects_raw_identifiers() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("keyword.rs");
    std::fs::write(&file, "#[ensures(result == x)] fn r#match(x:u8)->u8{0}").unwrap();
    for suppress in [true, false] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
        cmd.arg(&file).args(["--backend", "z3", "--format", "json"]);
        if suppress {
            cmd.arg("--no-replay");
        }
        let output = cmd.output().unwrap();
        assert!(!output.status.success());
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let row = &data["results"][0];
        assert!(row["counterexample"]["x"].is_string(), "{row}");
        if suppress {
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(row["replay"].is_null(), "{row}");
        } else {
            assert_eq!(row["status"], "Disproven", "{row}");
            assert_eq!(row["replay"]["value"], "0u8", "{row}");
        }
    }
}
