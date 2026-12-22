//! Real induction proofs and executable boundary checks for inclusive ranges.
#[path = "../../samples/inclusive.rs"]
mod example;
use serde_json::Value;
use std::{fs, process::Command};

const SOURCE: &str = include_str!("../../samples/inclusive.rs");

fn verify(source: &str, backend: &str, success: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("inclusive.rs");
    fs::write(&file, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(&file)
        .args(["--backend", backend, "--format", "json", "--no-cache"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        success,
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn row<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["function"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {report}"))
}

#[test]
fn compiled_counts_cover_all_valid_byte_endpoints() {
    for n in 0..=u8::MAX {
        assert_eq!(example::count_inclusive(n), u16::from(n) + 1);
    }
    for lo in i8::MIN..=i8::MAX {
        for hi in lo..=i8::MAX {
            let count = u16::try_from(i16::from(hi) - i16::from(lo) + 1).unwrap();
            assert_eq!(example::count_signed(lo, hi), count);
        }
    }
    assert!(example::last_is_yielded_once());
}

#[test]
#[ignore = "requires the compiler adapter, AnTT and Z3"]
fn both_backends_check_inclusive_induction_and_the_largest_unsigned_value() {
    for backend in ["antt", "z3"] {
        let report = verify(SOURCE, backend, true);
        for f in ["count_inclusive", "count_signed", "last_is_yielded_once"] {
            let r = row(&report, f);
            assert_eq!(r["status"], "Proven", "{r}");
            assert!(r["obligations"].as_u64().unwrap() > 0);
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn mutations_expose_the_extra_endpoint_and_the_preservation_goal() {
    let narrow = SOURCE.replacen("-> u16", "-> u8", 1);
    let r = verify(&narrow, "z3", false);
    let count = row(&r, "count_inclusive");
    assert_eq!(count["status"], "Disproven", "{count}");
    assert_eq!(count["counterexample"]["n"], "255");
    assert!(
        count["message"]
            .as_str()
            .unwrap()
            .contains("arithmetic safety")
    );
    let doubled = SOURCE.replacen("total += 1", "total += 2", 1);
    let r = verify(&doubled, "z3", false);
    let count = row(&r, "count_inclusive");
    assert_eq!(count["status"], "Disproven", "{count}");
    assert!(
        count["message"]
            .as_str()
            .unwrap()
            .contains("loop preservation")
    );
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn missing_induction_and_other_iterator_implementations_remain_explicit() {
    let report = verify(
        r#"
        #[ensures(result==0)] fn absent(n:u8)->u8{for _ in 0..=n{} 0}
        #[ensures(result==0)] fn reversed(n:u8)->u8{for _ in (0..=n).rev(){} 0}
        #[ensures(result==0)] fn characters()->u8{for _ in 'a'..='z'{} 0}
    "#,
        "z3",
        false,
    );
    for name in ["absent", "reversed", "characters"] {
        let r = row(&report, name);
        assert_eq!(r["status"], "Unsupported", "{r}");
    }
}
