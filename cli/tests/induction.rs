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
        "#[ensures(result==x)] #[decreases(at_loop(3,x))] fn f(x:u8)->u8{let mut i=0;while i<x{i+=1;}while i>0{i-=1;}i}",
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

#[path = "../../samples/loops.rs"]
mod multi;

#[test]
fn exhaustive_loop_reference_results() {
    for n in 0..=u8::MAX {
        assert_eq!(multi::round_trip(n), 0);
        assert_eq!(multi::nested(n), u16::from(n) * 2);
        assert_eq!(multi::count_to(n), n);
        let mut x = n;
        multi::drain(&mut x);
        assert_eq!(x, 0);
        for start in 0..=n {
            let mut i = start;
            assert_eq!(multi::advance(&mut i, n), n - start);
            assert_eq!(i, n);
        }
    }
}

#[test]
#[ignore = "requires real compiler, Z3 and AnTT"]
fn separate_and_nested_headers_calls_and_mutable_inputs() {
    let src = include_str!("../../samples/loops.rs");
    for mode in ["z3", "antt"] {
        let rows = check(src, mode, &[]);
        assert_eq!(rows.as_array().unwrap().len(), 6);
        for row in rows.as_array().unwrap() {
            assert_eq!(row["status"], "Proven", "{row}");
        }
        let wrong = check(
            "#[ensures(result==x)] fn f(x:u8)->u8{let mut i=0;while i<x{i+=1;}while i>0{i-=1;}i}",
            mode,
            &[],
        );
        assert_eq!(wrong[0]["status"], "Disproven", "{wrong}");
        for (from, to, selected, expect) in [
            ("total += 1", "total += 2", "nested", "preservation"),
            (
                "i += 1;\n    }\n    total",
                "i += 2;\n    }\n    total",
                "nested",
                "preservation",
            ),
            ("1, 2 - j", "1, j", "nested", "decreases"),
            ("*n -= 1", "*n -= 2", "drain", "arithmetic"),
            ("steps += 1", "steps += 0", "advance", "preservation"),
            ("n < u8::MAX", "n < 100", "count_to", "call step requires"),
        ] {
            assert!(src.contains(from), "{from}");
            let rows = check(
                &src.replace(from, to),
                mode,
                &["--function", selected, "--no-replay"],
            );
            let r = rows
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["function"] == selected)
                .unwrap();
            assert_eq!(r["status"], "Unknown", "{r}");
            assert!(r["message"].as_str().unwrap().contains(expect), "{r}");
        }
    }
}

#[test]
#[ignore = "requires compiler and Z3"]
fn no_hidden_effects_or_vacuous_loop_selectors() {
    for src in [
        "#[decreases(at_loop(2, n))] #[ensures(result == 0)] fn f(mut n:u8)->u8 {while n>0{n-=1;} n}",
        "#[decreases(at_loop(true, n))] #[ensures(result == 0)] fn f(mut n:u8)->u8 {while n>0{n-=1;} n}",
        "#[decreases(*x)] #[ensures(*x == 0)] fn f(x:&mut u8) {while *x>0{let p=&mut *x; *p-=1;}}",
        "#[ensures(*x == 0)] fn zero(x:&mut u8) {*x=0;} #[decreases(*x)] #[ensures(*x==0)] fn f(x:&mut u8) {while *x>0{zero(x);}}",
    ] {
        let rows = check(src, "z3", &["--function", "f"]);
        assert_eq!(
            rows.as_array().unwrap().last().unwrap()["status"],
            "Unsupported",
            "{rows}"
        );
    }
}
