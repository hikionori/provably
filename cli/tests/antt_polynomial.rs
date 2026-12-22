use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
#[ignore = "requires driver, Z3 and full pinned AnTT library"]
fn reflected_polynomial_rechecks_and_refuses_a_wrong_coefficient() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("identity.rs");
    let proof = dir.path().join("proof");
    let source = include_str!("../../samples/polynomial.rs").replace(
        "#[provably::lemma]",
        "#[provably::lemma]\n#[provably::ensures(x <= u64::MAX)]",
    );
    fs::write(&file, &source).unwrap();

    let check = |mode, success| {
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg("check")
            .arg(&file)
            .args([
                "--function",
                "binomial_seven",
                "--backend",
                "antt",
                "--timeout-ms",
                "90000",
                "--format",
                "json",
                mode,
            ])
            .arg(&proof)
            .output()
            .unwrap();
        assert_eq!(
            out.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        let doc: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
        doc["results"][0].clone()
    };

    let verified = check("--export", true);
    assert_eq!(verified["status"], "Proven");
    let manifest: Value =
        serde_json::from_slice(&fs::read(proof.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["ring_goals"], json!([1]));
    assert_eq!(manifest["axioms"], json!([]));
    assert_eq!(manifest["native_extensions"], json!(["nat"]));
    assert_eq!(fs::read_dir(proof.join("core")).unwrap().count(), 64);
    assert_eq!(check("--against", true)["status"], "Proven");

    let wrong = source.replacen("21 * x", "20 * x", 1);
    assert_ne!(source, wrong);
    fs::write(&file, wrong).unwrap();
    assert_eq!(check("--against", false)["status"], "Blocked");
    // A rejected identity alone cannot prove a program counterexample.
    let rejected = check("--export", false);
    assert_eq!(rejected["status"], "Unknown", "{rejected}");
    assert!(rejected["artifact"].is_null());
}
