use serde_json::{Value, json};
use std::{fs, process::Command};

fn exercise(
    source: &str,
    function: &str,
    mutation: (&str, &str),
    goals_field: &str,
    index: usize,
    modules: usize,
) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("identity.rs");
    let proof = dir.path().join("proof");
    fs::write(&file, source).unwrap();

    let check = |mode, success, target: &std::path::Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg("check")
            .arg(&file)
            .args([
                "--function",
                function,
                "--backend",
                "antt",
                "--timeout-ms",
                "90000",
                "--format",
                "json",
                mode,
            ])
            .arg(target)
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

    let verified = check("--export", true, &proof);
    assert_eq!(verified["status"], "Proven");
    let manifest: Value =
        serde_json::from_slice(&fs::read(proof.join("manifest.json")).unwrap()).unwrap();
    let evidence: Value =
        serde_json::from_slice(&fs::read(proof.join("proof-dependencies.json")).unwrap()).unwrap();
    let function = match goals_field {
        "ring_goals" => "solver.Ring.ring",
        "linarith_goals" => "solver.Linarith.linarith",
        "nlinarith_goals" => "solver.Linarith.nlinarith",
        _ => panic!("unexpected strategy"),
    };
    assert_eq!(
        evidence["goals"][index]["strategy"],
        json!({"kind":"reflection","function":function})
    );
    assert_eq!(manifest[goals_field], json!([index]));
    assert_eq!(manifest["axioms"], json!([]));
    assert_eq!(manifest["native_extensions"], json!(["nat"]));
    assert_eq!(fs::read_dir(proof.join("core")).unwrap().count(), modules);
    assert_eq!(check("--against", true, &proof)["status"], "Proven");

    let wrong = source.replacen(mutation.0, mutation.1, 1);
    assert_ne!(source, wrong);
    fs::write(&file, wrong).unwrap();
    assert_eq!(check("--against", false, &proof)["status"], "Blocked");
    // A rejected theorem alone cannot prove a program counterexample.
    let bad = dir.path().join("bad");
    let rejected = check("--export", false, &bad);
    assert!(!bad.exists());
    assert_eq!(rejected["status"], "Unknown", "{rejected}");
    assert!(rejected["artifact"].is_null());
}

#[test]
#[ignore = "requires driver, Z3 and full pinned AnTT library"]
fn reflected_polynomial_rechecks_and_refuses_a_wrong_coefficient() {
    let source = include_str!("../../samples/polynomial.rs").replace(
        "#[provably::lemma]",
        "#[provably::lemma]\n#[provably::ensures(x <= u64::MAX)]",
    );
    exercise(
        &source,
        "binomial_seven",
        ("21 * x", "20 * x"),
        "ring_goals",
        1,
        64,
    );
}

const ORDER: &str = include_str!("../../samples/polynomial_order.rs");

#[test]
#[ignore = "requires driver, Z3 and full pinned AnTT library"]
fn checked_rearrangement_requires_correct_order() {
    exercise(
        ORDER,
        "rearrangement",
        ("a * y + b * x <=", "a * y + b * x + 1 <="),
        "nlinarith_goals",
        0,
        110,
    );
}

#[test]
#[ignore = "requires driver, Z3 and full pinned AnTT library"]
fn checked_distributive_bound_rejects_a_negative_term() {
    exercise(
        ORDER,
        "distributed_upper_bound",
        ("y * sixth + x", "y * sixth - x"),
        "linarith_goals",
        0,
        110,
    );
}
