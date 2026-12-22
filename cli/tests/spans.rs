use serde_json::Value;
use std::{fs, process::Command};

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn rustc_overflow_diagnostic_points_into_the_original_utf8_source() {
    for source in [
        "#[ensures(result > α)] fn inc(α:u8)->u8{α + 1}",
        "//! file notes\r\nuse provably::prelude::*; #[ensures(\r\nresult > α)] fn inc(α:u8)->u8{α + 1}",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unicode.rs");
        fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg(&path)
            .args(["--backend", "z3", "--format", "json"])
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        let row = &value["results"][0];
        assert_eq!(row["status"], "Disproven", "{row}");
        let span = &row["span"];
        assert!(row.get("evidence_level").is_none());
        assert_eq!(&row["open_goals"][0]["span"], span);
        assert!(
            row["open_goals"][0]["index"].as_u64().unwrap() < row["obligations"].as_u64().unwrap()
        );
        let sarif = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg(&path)
            .args(["--backend", "z3", "--format", "sarif", "--no-replay"])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&sarif.stdout).unwrap();
        let region = &report["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"];
        assert_eq!(region["startColumn"], span["column"]);
        assert_eq!(region["endColumn"], span["end_column"]);
        assert_eq!(region["endLine"], span["end_line"]);
        assert_eq!(span["file"], path.to_str().unwrap(), "{row}");
        assert_eq!(span["line"], source.lines().count(), "{row}");
        let line = source.lines().last().unwrap();
        let offset = line.split_once("α + 1").unwrap().0.chars().count();
        assert_eq!(span["column"], offset + 1, "{row}");
        assert_eq!(span["end_column"], offset + 6, "{row}");
    }
}
