//! Regressions from the independent audit at c8b3c4c. The twelve generated
//! edits are verbatim copies of the flagged standalone cases. The other
//! witnesses retain the original contracts and bodies.
use serde_json::Value;
use std::{fs, process::Command};

fn verify(text: &str, backend: &str, count: usize, exit: i32) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.rs");
    fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&path)
        .args([
            "--format",
            "json",
            "--backend",
            backend,
            "--no-cache",
            "--jobs",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(rows.len(), count);
    assert_eq!(doc["coverage"][0]["checked"], count);
    assert_eq!(doc["coverage"][0]["omitted"], serde_json::json!([]));
    for r in rows {
        assert_eq!(r["backend"], backend);
        assert_eq!(r["cached"], false);
        assert!(r["obligations"].as_u64().is_some_and(|n| n > 0));
        assert_ne!(r["status"], "InternalError", "{r}");
    }
    rows.clone()
}

#[test]
#[ignore = "requires driver, AnTT, Z3 and compiled replay"]
fn nested_loop_off_by_one_is_a_reflected_refusal_with_a_concrete_witness() {
    let control = include_str!("audit/area_nested.rs");
    let edit = control.replace("total += 1;", "if i != 0 || j != 0 { total += 1; }");
    for backend in ["antt", "z3"] {
        assert_eq!(verify(control, backend, 1, 0)[0]["status"], "Proven");
        let row = &verify(&edit, backend, 1, 1)[0];
        assert_eq!(row["status"], "Disproven");
        let argument = |name: &str| {
            row["counterexample"][name]
                .as_str()
                .unwrap()
                .parse::<u8>()
                .unwrap()
        };
        let (n, k) = (argument("n"), argument("k"));
        assert!((1..=6).contains(&n) && (1..=6).contains(&k));
        assert_eq!(row["replay"]["value"], format!("{}u8", n * k - 1));
        assert_eq!(row["replay"]["z3_unique_result"], format!("{}u8", n * k));
    }
}

#[test]
#[ignore = "requires driver, AnTT, Z3 and compiled replay"]
fn twelve_rewrite_misses_replay_real_mismatches() {
    let source = include_str!("audit/conditional.rs");
    for backend in ["antt", "z3"] {
        let mut names = std::collections::BTreeSet::new();
        for row in verify(source, backend, 12, 1) {
            let name = row["function"].as_str().unwrap();
            assert!(source.contains(&format!("fn {name}(")) && names.insert(name.to_owned()));
            assert_eq!(row["status"], "Disproven", "{row}");
            assert_eq!(row["replay"]["outcome"], "value");
            for key in ["x", "y"] {
                let n = row["counterexample"][key]
                    .as_str()
                    .unwrap()
                    .parse::<i8>()
                    .unwrap();
                assert!((-4..=4).contains(&n));
            }
            assert_ne!(row["replay"]["z3_unique_result"], row["replay"]["value"]);
        }
    }
}

#[test]
#[ignore = "requires driver, AnTT, Z3 and compiled replay"]
fn neutral_syntax_does_not_mask_a_bad_branch() {
    let src = include_str!("audit/plus_zero.rs");
    for backend in ["antt", "z3"] {
        for input in [src.to_owned(), src.replace(" + 0", "")] {
            let row = &verify(&input, backend, 1, 1)[0];
            assert_eq!(row["status"], "Disproven");
            assert_eq!(row["counterexample"]["x"], "1");
            assert_ne!(row["counterexample"]["y"], "2");
            assert_eq!(row["replay"]["z3_unique_result"], "2i8");
        }
        assert_eq!(
            verify(&src.replace("x <= 0", "x <= 1"), backend, 1, 0)[0]["status"],
            "Proven"
        );
    }
}

#[test]
#[ignore = "requires driver, AnTT and Z3"]
fn a_failed_mutable_contract_remains_an_unconfirmed_candidate() {
    for backend in ["antt", "z3"] {
        for row in verify(include_str!("audit/mutable.rs"), backend, 7, 1) {
            match row["function"].as_str().unwrap() {
                "point_array_wrong" | "store_wrong" | "case_7" => {
                    assert_eq!(row["status"], "Unknown", "{row}");
                    assert!(row["counterexample"].is_object());
                    assert!(row["replay"].is_null());
                }
                "point_array" | "flip" | "store" | "set" => assert_eq!(row["status"], "Proven"),
                _ => panic!("unexpected case"),
            }
        }
    }
}

#[test]
#[ignore = "requires driver, Z3, AnTT and compiled replay"]
fn scalar_reductions_close_or_replay() {
    for backend in ["antt", "z3"] {
        for r in verify(include_str!("audit/scalars.rs"), backend, 5, 1) {
            match r["function"].as_str().unwrap() {
                "negative_to_unsigned_ok" | "roundtrip_ok" | "wrap_peak" => {
                    assert_eq!(r["status"], "Proven", "{r}")
                }
                "roundtrip_bad" | "div_or_bad" => {
                    assert_eq!(r["status"], "Disproven", "{r}");
                    assert_eq!(r["replay"]["outcome"], "value");
                }
                _ => panic!("unexpected reduction"),
            }
        }
    }
}

// The two original batches (840..880) from audit/differential. Check digests
// of both generated texts against the immutable sources before verification.
fn wrap_batch(batch: usize, mutant: bool) -> String {
    use sha2::{Digest, Sha256};
    let offsets = [
        72, 100, 228, 44, 188, 168, 68, 112, 116, 84, 140, 152, 240, 224, 180, 24, 76, 232, 92, 20,
        236, 132, 136, 164, 60, 220, 28, 200, 128, 32, 184, 156, 64, 88, 192, 108, 196, 148, 16,
        96,
    ];
    let mut functions = Vec::new();
    for (i, &p) in offsets.iter().enumerate().skip(batch * 20).take(20) {
        let m = 256 - p;
        let q = m - 1;
        let prefix = if mutant { "bad" } else { "good" };
        let ge = if mutant && i % 4 == 0 { "<=" } else { ">=" };
        let mut subtract = format!("v - {m}");
        let mut add = format!("v + {p}");
        if mutant {
            match i % 4 {
                1 => subtract = format!("v - {q}"),
                2 => add = "v".into(),
                3 => subtract = "0".into(),
                _ => {}
            }
        }
        let id = 840 + i;
        functions.push(format!(
            "#[provably::ensures(result == (if x > y {{ if x <= {q} {{ x + {p} }} else {{ x - {m} }} }} else if y <= {q} {{ y + {p} }} else {{ y - {m} }}))]\n\
pub fn {prefix}_{id:04}_wrap_peak(x: u8, y: u8) -> u8 {{\n    let v = if x {ge} y {{ x }} else {{ y }};\n    if v >= {m} {{ {subtract} }} else {{ {add} }}\n}}\n"
        ));
    }
    let text = functions.join("\n");
    let digests = [
        [
            "b88f30916229910bb4dfbc3790b7fb7c26554ce8744ba9039ce5ce34f528cddd",
            "adbf8050a6c8824fd2d0be7216b40dc01b668248d5c2762d3fd9249bd2a6e9a3",
        ],
        [
            "3d87200438afd47967087669ebb709d29f98b81288289e52eb27f276ddc788c9",
            "a3f26f67b76ef8502b8243770f8728d0976281cd1ce8da501768288f67b2ade0",
        ],
    ];
    assert_eq!(
        format!("{:x}", Sha256::digest(text.as_bytes())),
        digests[usize::from(mutant)][batch]
    );
    text
}

#[test]
#[ignore = "requires driver, Z3, AnTT and compiled replay"]
fn forty_nested_conditional_proofs_and_their_original_mutations() {
    for batch in 0..2 {
        for mutant in [false, true] {
            let src = wrap_batch(batch, mutant);
            let mut seen = std::collections::BTreeSet::new();
            for row in verify(&src, "antt", 20, i32::from(mutant)) {
                let name = row["function"].as_str().unwrap();
                assert!(src.contains(&format!("fn {name}(")) && seen.insert(name.to_owned()));
                if mutant {
                    assert_eq!(row["status"], "Disproven", "{row}");
                    assert_eq!(row["replay"]["outcome"], "value");
                    assert_ne!(row["replay"]["z3_unique_result"], row["replay"]["value"]);
                } else {
                    assert_eq!(row["status"], "Proven", "{row}");
                }
            }
        }
    }
}

// Frozen originals and their negative controls from arithmetic/corpus.py
// and formulas/{division,quantifiers,identities}.rs.
#[test]
#[ignore = "requires driver, both solvers, full AnTT library and replay"]
fn signed_products_residues_conversions_and_bounded_quantifiers() {
    for backend in ["antt", "z3"] {
        for (src, pairs) in [
            (include_str!("audit/arithmetic.rs"), 11),
            (include_str!("audit/identities.rs"), 4),
            (include_str!("audit/formulas.rs"), 3),
        ] {
            let mut originals = std::collections::BTreeSet::new();
            let mut mutations = std::collections::BTreeSet::new();
            for row in verify(src, backend, pairs * 2, 1) {
                let name = row["function"].as_str().unwrap();
                assert!(src.contains(&format!("fn {name}(")));
                if let Some(key) = name
                    .strip_suffix("_bad")
                    .or_else(|| name.strip_suffix("_mutant"))
                {
                    assert_eq!(row["status"], "Disproven", "{row}");
                    assert!(row["replay"].is_object());
                    assert!(mutations.insert(key.to_owned()));
                } else {
                    assert_eq!(row["status"], "Proven", "{row}");
                    assert!(originals.insert(name.trim_end_matches("_original").to_owned()));
                }
            }
            assert_eq!(originals, mutations);
        }
    }
}
