use serde_json::Value;
use std::process::Command;

fn check(source: &str, backend: &str, extra: &[&str]) -> Value {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("example.rs");
    std::fs::write(&path, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(path)
        .args([
            "--backend",
            backend,
            "--format",
            "json",
            "--timeout-ms",
            "10000",
        ])
        .args(extra)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let results = report["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert_eq!(
        out.status.success(),
        results.iter().all(|r| r["status"] == "Proven"),
        "{report}"
    );
    report["results"].clone()
}

const DEMO: &str = include_str!("../../samples/induction.rs");

#[test]
#[ignore = "requires built driver, AnTT and Z3"]
fn checked_induction_with_both_backends() {
    for backend in ["z3", "antt"] {
        let r = check(DEMO, backend, &[]);
        assert_eq!(r.as_array().unwrap().len(), 4);
        for f in r.as_array().unwrap() {
            assert_eq!(f["status"], "Proven", "{f}");
            assert!(f["obligations"].as_u64().unwrap() >= 5);
        }
    }
}

#[test]
#[ignore = "requires built driver, AnTT and Z3"]
fn bad_induction_is_never_assumed() {
    for (change, to, name, reason) in [
        ("total==i+i", "total==i+i+1", "twice", "initiation"),
        ("total += 2", "total += 1", "twice", "preservation"),
        ("decreases(n-i)", "decreases(i)", "twice", "decreases"),
        ("decreases(n)", "decreases(0)", "recursive", "decreases"),
        ("iter.end==n", "iter.end<n", "count_range", "initiation"),
        ("i += 1", "i += 2", "count", "preservation"),
    ] {
        assert!(DEMO.contains(change));
        for backend in ["z3", "antt"] {
            let r = check(
                &DEMO.replacen(change, to, 1),
                backend,
                &["--function", name],
            );
            assert_ne!(r[0]["status"], "Proven", "{r}");
            assert!(r[0]["message"].as_str().unwrap().contains(reason), "{r}");
        }
    }
}

#[test]
#[ignore = "requires built driver and Z3"]
fn reject_unjustified_cycles_and_exhausted_budgets() {
    for src in [
        "#[ensures(result==x)] fn f(x:u8)->u8{f(x)}",
        "#[ensures(result==0)] fn f(x:u8)->u8{loop {}}",
        "#[ensures(result==x)] #[decreases(x)] fn f(x:u8)->u8{x}",
        "#[ensures(result==x)] #[loop_invariant(true)] fn f(x:u8)->u8{x}",
        "#[ensures(result==x)] fn f(x:u8)->u8{let mut i=0;while i<x{i+=1;}while i>0{i-=1;}i}",
    ] {
        let r = check(src, "z3", &[]);
        assert!(
            matches!(r[0]["status"].as_str(), Some("Blocked" | "Unsupported")),
            "{r}"
        );
    }
    let r = check(DEMO, "z3", &["--function", "count", "--max-steps", "1"]);
    assert_eq!(r[0]["status"], "Unknown", "{r}");
}
