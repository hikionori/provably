//! Bounded logical domains are expanded exactly. Inputs stay symbolic.
#[path = "../../samples/quantifiers.rs"]
mod examples;
use serde_json::Value;
use std::process::Command;

const DEMO: &str = include_str!("../../samples/quantifiers.rs");

#[test]
fn compare_compiled_examples_with_independent_small_domains() {
    for x in i8::MIN..=i8::MAX {
        for y in i8::MIN..=i8::MAX {
            assert_eq!(examples::greatest([x, y]), x.max(y));
        }
    }
    for x in 0..=u8::MAX {
        for y in 0..=u8::MAX {
            let mut a = [[u8::MAX, x], [y, 0]];
            examples::transpose(&mut a);
            assert_eq!(a, [[u8::MAX, y], [x, 0]]);
        }
    }
    for v in [0, 1, u16::MAX] {
        assert_eq!(examples::rotate([v, 0, u16::MAX]), [0, u16::MAX, v]);
    }
}

fn check(source: &str, backend: &str, expected: i32) -> Vec<Value> {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("quantified.rs");
    std::fs::write(&input, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&input)
        .args(["--backend", backend, "--format", "json", "--no-cache"])
        .output()
        .unwrap();
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(expected), "{doc}");
    doc["results"].as_array().unwrap().clone()
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn each_nested_index_has_its_own_binding_including_in_old() {
    let faulty = DEMO
        .replace("matrix[1][0] = saved;", "matrix[1][0] = matrix[0][1];")
        .replace("pair[0] < pair[1]", "pair[0] > pair[1]")
        .replace(
            "[items[1], items[2], items[0]]",
            "[items[1], items[2], items[2]]",
        );
    for backend in ["z3", "antt"] {
        let good = check(DEMO, backend, 0);
        assert_eq!(good.len(), 3);
        assert!(good.iter().all(|r| r["status"] == "Proven"));
        let broken = check(&faulty, backend, 1);
        assert_eq!(broken.len(), 3);
        for row in broken {
            assert_eq!(row["status"], "Unknown", "{row}");
            // The quantified clause itself must fail, even where another
            // pointwise postcondition could also expose this mutation.
            assert!(
                row["open_goals"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|goal| { goal["kind"].as_str().unwrap().contains("ensures #1") }),
                "{row}"
            );
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn successful_witness_cannot_hide_an_undefined_instance() {
    let source = r#"
#[ensures(forall(0, 2, |i| exists(0, 3, |j| pair[i] == pair[j])))]
fn dangling(pair: [u8; 2]) -> u8 { pair[0] }
#[ensures(forall(0, 2, |i| exists(0, 3, |j| j < 2 && pair[i] == pair[j])))]
fn guarded(pair: [u8; 2]) -> u8 { pair[0] }
"#;
    for backend in ["z3", "antt"] {
        let rows = check(source, backend, 1);
        assert_eq!(rows[0]["status"], "Unknown", "{rows:?}");
        assert!(rows[0]["message"].as_str().unwrap().contains("definedness"));
        assert_eq!(rows[1]["status"], "Proven", "{rows:?}");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn oversized_or_ambiguous_domains_are_never_silently_shortened() {
    let rows = check(
        r#"
#[ensures(forall(0, 8, |i| exists(0, 8, |j| j == i)))]
fn edge() -> u8 { 0 }
#[ensures(forall(0, 8, |i| exists(0, 9, |j| j == i)))]
fn large() -> u8 { 0 }
#[ensures(forall(0, 8, |i| exists(0, 8, |i| true)))]
fn ambiguous() -> u8 { 0 }
#[ensures(forall(0, 2, |i| exists(0, 0, |j| i == j)))]
fn empty() -> u8 { 0 }
"#,
        "z3",
        2,
    );
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["status"], "Proven", "{rows:?}");
    for row in &rows[1..] {
        assert_eq!(row["status"], "Unsupported", "{row}");
    }
}
