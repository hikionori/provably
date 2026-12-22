//! Real state-transition proofs and broken twins. The two sample modules
//! are also compiled normally to exercise the marker macros.
use serde_json::Value;
use std::{fs, process::Command};

#[path = "../../samples/storage.rs"]
mod storage;
// The explicit matches exercise enum payloads and both control-flow arms.
#[allow(
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or,
    clippy::redundant_pattern_matching
)]
#[path = "../../samples/telemetry.rs"]
mod telemetry;

const STORAGE: &str = include_str!("../../samples/storage.rs");
const TELEMETRY: &str = include_str!("../../samples/telemetry.rs");

fn verify(src: &str, backend: &str, expected_success: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.rs");
    fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(&file)
        .args(["--backend", backend, "--format", "json", "--no-cache"])
        .output()
        .unwrap();
    let diagnostics = || {
        format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    assert_eq!(out.status.success(), expected_success, "{}", diagnostics());
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", diagnostics()))
}

fn row<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["function"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {r}"))
}

fn check_failure(r: &Value, name: &str, reason: &str) {
    let f = row(r, name);
    assert!(
        matches!(f["status"].as_str(), Some("Unknown" | "Disproven")),
        "{f}"
    );
    assert!(f["message"].as_str().unwrap().contains(reason), "{f}");
    assert!(f["counterexample"].is_object(), "{f}");
}

#[test]
fn compiled_storage_transitions_and_telemetry_boundaries() {
    use storage::*;
    use telemetry::*;
    let mut pool = Pool {
        primary: Storage::new(u64::MAX),
        spare: Storage::new(7),
    };
    reserve(&mut pool, u64::MAX);
    assert_eq!(pool.primary.remaining(), 0);
    pool.primary.release(u64::MAX);
    assert_eq!(pool.primary.remaining(), u64::MAX);
    pool.primary.reset();
    assert_eq!(pool.primary.remaining(), 0);
    assert_eq!(pool.spare.remaining(), 7);
    assert!(provision(0, false).is_none());
    assert_eq!(provision(100, true).unwrap().remaining(), 100);
    let mut frame = [0, 10, 20, 30];
    for x in 0..=255 {
        assert_eq!(channel_or_zero(Some(x)), x);
        assert_eq!(sample_or_zero(Event::Sample(x)), x as u16);
        assert_eq!(is_fault(three_bits(x)), x > 7);
        assert_eq!(three_bits(x).ok(), (x <= 7).then_some(x));
        for i in 0..4 {
            let before = frame;
            write_byte(&mut frame, i, x);
            for (j, prior) in before.into_iter().enumerate() {
                assert_eq!(read_byte(&frame, j), if i == j { x } else { prior });
            }
        }
        for y in 0..=255 {
            assert_eq!(in_range(&x, &y), x <= y);
            let mut pair = (x, y);
            reverse(&mut pair);
            assert_eq!(pair, (y, x));
            route(&mut pair.0, &mut pair.1, x < y, 3);
            assert_eq!(pair, if x < y { (3, x) } else { (y, 3) });
            assert_eq!(
                total(Reading {
                    low: Channel(x),
                    high: Channel(y)
                }),
                x as u16 + y as u16
            );
        }
    }
    assert_eq!(channel_or_zero(None), 0);
    assert_eq!(sample_or_zero(Event::Missing), 0);
    assert_eq!(sample_or_zero(Event::Error), 0);
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn all_data_examples_prove_with_z3() {
    for (src, n) in [(STORAGE, 7), (TELEMETRY, 10)] {
        let r = verify(src, "z3", true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), n);
        assert!(
            rows.iter()
                .all(|v| v["status"] == "Proven" && v["obligations"].as_u64().unwrap() > 0)
        );
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn storage_proofs_recheck_and_failed_frames_block_the_caller() {
    let r = verify(STORAGE, "antt", true);
    assert_eq!(r["results"].as_array().unwrap().len(), 7);
    assert_eq!(row(&r, "reserve")["status"], "Proven");
    let mutant = STORAGE.replace(
        "self.used += amount;",
        "self.used += amount; self.capacity = self.used;",
    );
    let r = verify(&mutant, "antt", false);
    check_failure(&r, "Storage::allocate", "ensures #2");
    assert_eq!(row(&r, "reserve")["status"], "Blocked");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn state_mutations_produce_candidates() {
    let src = TELEMETRY
        .replace("*destination = byte;", "*destination = 0;")
        .replace("frame[index]\n}", "frame[0]\n}")
        .replace("(pair.1, pair.0)", "(pair.1, pair.1)")
        .replace("if primary { a } else { b }", "if primary { b } else { a }")
        .replace("    *reading <= *limit\n", "    *reading < *limit\n")
        .replace("low.0 as u16 + reading.high.0", "low.0 as u16 + low.0")
        .replace("Event::Error => 0", "Event::Error => 256")
        .replace("if sample <= 7", "if sample <= 8")
        .replace("None => 0", "None => 1")
        .replace("Err(_) => true", "Err(_) => false");
    let r = verify(&src, "z3", false);
    for f in [
        "write_byte",
        "read_byte",
        "reverse",
        "route",
        "in_range",
        "total",
        "sample_or_zero",
        "three_bits",
        "channel_or_zero",
        "is_fault",
    ] {
        check_failure(&r, f, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn invariants_cover_nested_values_and_only_active_variants() {
    let r = verify(
        r#"
        #[derive(Verify)]
        #[invariant(self.used <= self.limit)]
        struct Bound { used:u8, limit:u8 }

        struct Outer { value:Bound }

        #[ensures(result.value.used == 3)]
        fn bad_struct()->Outer { Outer{value:Bound{used:3,limit:2}} }

        #[ensures(result.1 == 5)]
        fn bad_tuple()->(Bound,u8) { (Bound{used:4,limit:3},5) }

        #[ensures(result.len()==1)]
        fn bad_array()->[Bound;1] { [Bound{used:7,limit:6}] }

        #[ensures(result.is_some())]
        fn bad_option()->Option<Bound> { Some(Bound{used:9,limit:8}) }

        #[ensures(b.limit == 0)]
        fn bad_early(b:&mut Bound, stop:bool) {
            b.limit=0;
            if stop {return}
            b.used=0;
        }

        #[derive(Verify)]
        #[invariant(self.0 > 255)]
        struct Impossible(u8);

        #[ensures(input.is_none())]
        fn inactive(input:Option<Impossible>)->u8 { 0 }
    "#,
        "z3",
        false,
    );
    for name in [
        "bad_struct",
        "bad_tuple",
        "bad_array",
        "bad_option",
        "bad_early",
    ] {
        check_failure(&r, name, "invariant");
    }
    assert_eq!(row(&r, "inactive")["status"], "Proven");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn invariant_arithmetic_depends_on_the_declaring_type() {
    let r = verify(
        r#"
        #[derive(Verify)]
        #[invariant(self.a - self.b == 0)]
        struct Unsigned { a:u8, b:u8 }

        #[ensures(result.a == 1)]
        fn with_signed_parameter(n:i8)->Unsigned {Unsigned{a:1,b:2}}

        struct Signed(i8);
        #[derive(Verify)]
        #[invariant(self.inner.0 - 2 == -3)]
        struct Nested { inner:Signed }

        #[ensures(result.inner.0 == -1)]
        fn nested()->Nested {Nested{inner:Signed(-1)}}
    "#,
        "z3",
        true,
    );
    let s = &row(&r, "with_signed_parameter")["specification"];
    assert_eq!(s["signed"], true);
    assert_eq!(s["types"]["Unsigned"]["signed"], false);
    assert_eq!(
        row(&r, "nested")["specification"]["types"]["Nested"]["signed"],
        true
    );
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn reject_escaping_references_and_interior_mutability() {
    let r = verify(
        r#"
        #[ensures(result == x)]
        fn escape(x:&u8)->&u8 {x}

        #[ensures(result == 0)]
        fn interior(x:&std::cell::Cell<u8>)->u8 {0}

        #[ensures(result == 0)]
        fn nested(x:&&u8)->u8 {0}

        #[ensures(result == 0)]
        fn raw(x:*mut u8)->u8 {0}
    "#,
        "z3",
        false,
    );
    for name in ["escape", "interior", "nested", "raw"] {
        assert_eq!(row(&r, name)["status"], "Unsupported", "{name}");
    }
}
