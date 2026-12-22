use serde_json::Value;
use std::{fs, process::Command};

const SOURCE: &str = include_str!("../../samples/proofs.rs");

fn check(src: &str, backend: &str) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proofs.rs");
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(path)
        .args(["--backend", backend, "--format", "json"])
        .output()
        .unwrap();
    let doc: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let results = doc["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert_eq!(
        out.status.success(),
        results.iter().all(|r| r["status"] == "Proven")
    );
    doc["results"].clone()
}
fn row<'a>(rows: &'a Value, name: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|r| r["function"] == name)
        .unwrap_or_else(|| panic!("missing {name}: {rows}"))
}

#[test]
#[ignore = "requires driver, Z3 and AnTT"]
fn explicit_assurance_and_proof_terms() {
    for backend in ["z3", "antt"] {
        let r = check(SOURCE, backend);
        assert_eq!(r.as_array().unwrap().len(), 6);
        assert!(
            r.as_array()
                .unwrap()
                .iter()
                .all(|v| v["status"] == "Proven"),
            "{r}"
        );
        assert_eq!(row(&r, "doubled")["specification"]["safety"], true);
        assert_eq!(row(&r, "cancellation")["specification"]["lemma"], true);
        assert_eq!(
            row(&r, "successor")["specification"]["ghosts"]["next"],
            "x + 1"
        );
        assert_eq!(row(&r, "square")["assumptions"][0], "x <= 10");
        assert_eq!(row(&r, "difference")["dependencies"][0], "cancellation");
    }
}

#[test]
#[ignore = "requires driver and Z3"]
fn hints_frames_and_lemmas_are_obligations() {
    for (before, after, name, expected) in [
        ("x <= 127", "x <= 128", "doubled", "Disproven"),
        ("hint(x+1<=255)", "hint(x<10)", "successor", "Unknown"),
        ("hi-lo+lo==hi", "hi-lo+lo<hi", "difference", "Blocked"),
        (
            "pair.0 = 0;",
            "pair.0 = 0; pair.1 = 0;",
            "clear_first",
            "Unknown",
        ),
        ("assumes(x<=10)", "assumes(x>255)", "square", "Blocked"),
        ("next = x+1", "next = x", "successor", "Disproven"),
    ] {
        assert!(SOURCE.contains(before));
        let r = check(&SOURCE.replacen(before, after, 1), "z3");
        assert_eq!(row(&r, name)["status"], expected, "{name}: {r}");
    }
}

#[test]
#[ignore = "requires driver and Z3"]
fn invalid_ghosts_and_purity_rejected() {
    for attr in [
        "ghost(a = missing)",
        "ghost(x = 1)",
        "ghost(a = a)",
        "ghost(a = result)",
        "ghost(result = 0)",
        "frame(x)",
        "lemma",
    ] {
        let src = format!("#[{attr}] #[ensures(result==x)] fn f(x:u8)->u8{{x}}");
        let r = check(&src, "z3");
        assert_eq!(r[0]["status"], "Unsupported", "{attr}: {r}");
    }
    let r = check("#[pure] #[ensures(x == 0)] fn f(x:&mut u8){*x=0;}", "z3");
    assert_eq!(r[0]["status"], "Unsupported", "{r}");
    let r = check(
        "#[verify] fn g(x:u8)->u8{x} #[pure] #[verify] fn f(x:u8)->u8{g(x)}",
        "z3",
    );
    assert_eq!(row(&r, "f")["status"], "Unsupported", "{r}");
}
