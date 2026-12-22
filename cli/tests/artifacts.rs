use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(file: &Path, action: &str, artifact: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(file)
        .args(["--function", "keep", "--format", "json", action])
        .arg(artifact)
        .output()
        .unwrap()
}

#[test]
#[ignore = "requires driver, Z3, AnTT and antt-core"]
fn exported_proof_is_bound_to_a_target_and_its_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let artifact = dir.path().join("evidence");
    let file = dir.path().join("lib.rs");
    let src =
        "#[ensures(result==x)] fn id(x:u8)->u8{x}\n#[ensures(result==y)] fn keep(y:u8)->u8{id(y)}";
    fs::write(&file, src).unwrap();
    let out = run(&file, "--export", &artifact);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let results = &report["results"];
    assert_eq!(results[0]["level"], "L3");
    assert!(results[0].get("evidence_level").is_none());
    assert_eq!(results[1]["level"], "L4");
    assert_eq!(results[1]["evidence_level"], "L5");
    let meta: Value =
        serde_json::from_slice(&fs::read(artifact.join("binding.json")).unwrap()).unwrap();
    assert_eq!(meta["function"], "keep");
    assert_eq!(meta["dependencies"][0], "id");
    let fresh = run(&file, "--against", &artifact);
    assert!(fresh.status.success());
    let verified: Value = serde_json::from_slice(&fresh.stdout).unwrap();
    assert_eq!(verified["results"][1]["evidence_level"], "L5");
    assert!(!run(&file, "--export", &artifact).status.success());
    // Even an equivalent implementation changes the capture, though the
    // caller's formula still uses exactly the same summary.
    fs::write(&file, src.replace("{x}", "{let copy=x; copy}")).unwrap();
    assert!(!run(&file, "--against", &artifact).status.success());
    let standalone = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .args(["recheck", "--timeout-ms", "90000"])
        .arg(&artifact)
        .output()
        .unwrap();
    assert!(standalone.status.success());
    assert!(String::from_utf8_lossy(&standalone.stdout).contains("freshness was not checked"));
    let invalid_limit = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .args(["recheck", "--timeout-ms", "0"])
        .arg(&artifact)
        .output()
        .unwrap();
    assert!(!invalid_limit.status.success());
    assert!(String::from_utf8_lossy(&invalid_limit.stderr).contains("positive timeout"));
    fs::write(&file, src.replace("{x}", "{0}")).unwrap();
    let blocked = run(&file, "--against", &artifact);
    assert!(!blocked.status.success());
    let json: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(json["results"][1]["status"], "Blocked");
    fs::write(&file, src).unwrap();
    fs::write(artifact.join("problem.json"), "{}").unwrap();
    assert!(!run(&file, "--against", &artifact).status.success());
}
