use serde_json::Value;
use std::{fs, process::Command};

#[test]
#[ignore = "requires a real adapter and Z3"]
fn reject_ambiguous_generic_stems_and_show_omitted_instances() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("generic.rs");
    fs::write(&path, include_str!("../../samples/generics.rs")).unwrap();
    let run = |name: &str, success: bool| {
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg(&path)
            .args(["--backend", "z3", "--format", "json", "--function", name])
            .output()
            .unwrap();
        let response: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.success(), success, "{response}");
        response
    };
    let ambiguous = run("larger", false);
    assert!(
        ambiguous["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("found 2")
    );
    assert_eq!(run("<u8>", false)["results"][0]["status"], "Unsupported");
    let one = run("larger::<u8>", true);
    assert_eq!(one["coverage"][0]["checked"], 1);
    assert!(
        one["coverage"][0]["omitted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "larger::<i16>")
    );
    let bound = run("advance", true);
    assert_eq!(bound["coverage"][0]["checked"], 2);
}
