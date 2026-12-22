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
        "#[ensures(*x == 0)] fn zero(x:&mut u8) {*x=0;} #[decreases(x)] #[ensures(result==0)] fn f(mut x:u8)->u8 {while x>0{zero(&mut x);} x}",
    ] {
        let rows = check(src, "z3", &["--function", "f"]);
        assert_eq!(
            rows.as_array().unwrap().last().unwrap()["status"],
            "Unsupported",
            "{rows}"
        );
    }
}

#[path = "../../samples/loop_calls.rs"]
mod helpers;
const HELPERS: &str = include_str!("../../samples/loop_calls.rs");

#[test]
fn compiled_loop_helpers_preserve_neighboring_fields() {
    for n in 0..=255 {
        for other in [0, 1, 255] {
            let mut cells = [n, other];
            assert_eq!(helpers::empty_front(&mut cells), n);
            assert_eq!(cells, [0, other]);
            if n <= other {
                assert_eq!(helpers::finish((n, other)), other);
            }
        }
    }
    for n in [0, 1, 16, 17, 300] {
        let mut xs = vec![1; n];
        helpers::drain(&mut xs);
        assert!(xs.is_empty());
    }
}

#[test]
#[ignore = "requires compiler adapter, AnTT and Z3"]
fn verified_loop_calls_use_fresh_poststates_and_preserve_all_cuts() {
    for backend in ["z3", "antt"] {
        let rows = check(HELPERS, backend, &[]);
        assert_eq!(rows.as_array().unwrap().len(), 7);
        for row in rows.as_array().unwrap() {
            assert_eq!(row["status"], "Proven", "{row}");
        }
        let zero = "#[ensures(*x == 0)] fn zero(x:&mut u8) {*x=0;} #[decreases(*x)] #[ensures(*x==0)] fn f(x:&mut u8) {while *x>0{zero(x);}}";
        let checked = check(zero, backend, &["--function", "f"]);
        assert_eq!(checked[1]["status"], "Proven", "{checked}");
        let weak = zero.replace("#[ensures(*x == 0)]", "#[ensures(true)]");
        let refused = check(&weak, backend, &["--function", "f"]);
        assert_eq!(refused[1]["status"], "Unknown", "{refused}");
        assert!(
            refused[1]["message"]
                .as_str()
                .unwrap()
                .contains("loop decreases"),
            "{refused}"
        );

        for (from, to, reason) in [
            (
                "consume(&mut buckets[0])",
                "consume(&mut buckets[1])",
                "call consume requires",
            ),
            ("steps += 1", "steps += 0", "loop preservation"),
        ] {
            let mutated = HELPERS.replace(from, to);
            assert_ne!(mutated, HELPERS);
            let reports = check(&mutated, backend, &["--function", "empty_front"]);
            let row = reports.as_array().unwrap().last().unwrap();
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(row["message"].as_str().unwrap().contains(reason), "{row}");
        }
        let broken = HELPERS.replace("*remaining -= 1", "*remaining -= 0");
        let rows = check(&broken, backend, &["--function", "empty_front"]);
        assert_eq!(rows[0]["status"], "Unknown", "{rows}");
        assert_eq!(rows[2]["status"], "Blocked", "{rows}");
    }
}

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn a_branch_or_nested_loop_cannot_hide_a_changed_lender() {
    let source = r#"
    #[ensures(*x==0)] fn clear(x:&mut u8) { *x=0; }

    #[loop_invariant(i<=n)] #[decreases(n-i)]
    #[ensures(*a == old(*a) && *b == old(*b))]
    fn stale(a:&mut u8,b:&mut u8,n:u8,choose:bool) {
        let mut i=0;
        while i<n {
            if choose {clear(a)} else {clear(b)}
            i+=1;
        }
    }

    #[decreases(at_loop(0,n))]
    #[decreases(at_loop(1,*x))]
    #[ensures(*x==old(*x))]
    fn nested(x:&mut u8,mut n:u8) {
        while n>0 {
            while *x>0 {clear(x);}
            n-=1;
        }
    }

    #[decreases(n)]
    #[ensures(*x == old(*x))]
    fn local(x:&mut u8,mut n:u8) {
        let mut y = *x;
        while n>0 {clear(&mut y); n-=1;}
    }
    "#;
    let rows = check(source, "z3", &[]);
    assert_eq!(rows[0]["status"], "Proven", "{rows}");
    for i in [1, 2] {
        assert_eq!(rows[i]["status"], "Unknown", "{rows}");
        assert!(
            rows[i]["message"].as_str().unwrap().contains("ensures"),
            "{rows}"
        );
    }
    assert_eq!(rows[3]["status"], "Unsupported", "{rows}");
    assert!(
        rows[3]["message"]
            .as_str()
            .unwrap()
            .contains("local lender"),
        "{rows}"
    );
}
