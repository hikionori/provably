//! The requested policy applies to the whole dependency closure. No solver
//! result can stand in for a missing or rejected kernel certificate.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn run(input: &str, flags: &[&str], tool: Option<(&str, &Path)>, code: i32) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mode.rs");
    fs::write(&file, input).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
    cmd.arg(&file).args(["--format", "json"]).args(flags);
    if let Some((k, v)) = tool {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{stdout} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_str(&stdout).unwrap()
}

const GOOD: &str = "#[ensures(result == x)] pub fn keep(x: u8) -> u8 {x}";
const BAD: &str = "#[ensures(result == x)] pub fn wrong(x: u8) -> u8 {if x == 255 {0} else {x}}";

#[test]
#[ignore = "requires driver, Z3 and AnTT"]
fn opt_in_profile_counts_actual_captures_obligations_and_tool_calls() {
    let plain = run(GOOD, &[], None, 0);
    for key in ["timings", "timings_us", "counts"] {
        assert!(plain.get(key).is_none());
    }
    for mode in ["strict", "fast", "hybrid"] {
        let doc = run(GOOD, &["--mode", mode, "--timings"], None, 0);
        let counts = &doc["counts"];
        let row = &doc["results"][0];
        for key in [
            "status",
            "obligations",
            "assumptions",
            "specification",
            "dependencies",
        ] {
            assert_eq!(row[key], plain["results"][0][key]);
        }
        for phase in [
            "driver",
            "rustc_startup",
            "mir_extraction",
            "contract_extraction",
            "ir_construction",
            "symbolic_execution",
            "normalization",
            "z3",
        ] {
            assert_eq!(counts[phase], 1, "{phase} in {doc}");
            assert!(doc["timings_us"][phase].is_u64());
        }
        assert_eq!(counts["vc_generation"], row["obligations"]);
        assert_eq!(counts["missing_driver_timing"], 0);
        assert_eq!(counts["cache_lookup"], 0);
        for phase in ["antt", "antt_report", "antt_core"] {
            assert_eq!(counts[phase], usize::from(mode != "fast"), "{doc}");
        }
    }
    let failed = run(BAD, &["--mode", "hybrid", "--timings"], None, 1);
    assert_eq!(failed["results"][0]["provenance"], "ConcreteCounterexample");
    assert_eq!(failed["counts"]["replay"], 1);
    assert_eq!(failed["counts"]["replay_execution"], 1);
    assert_eq!(failed["counts"]["antt"], 0);
    assert_eq!(failed["counts"]["antt_core"], 0);
    let unsupported = run(
        "#[ensures(result == x)] fn f(x:f32)->f32{x}",
        &["--timings"],
        None,
        2,
    );
    assert_eq!(unsupported["results"][0]["status"], "Unsupported");
    assert_eq!(unsupported["counts"]["z3"], 0);
    assert_eq!(unsupported["counts"]["antt"], 0);
}

#[test]
fn legacy_and_mode_options_cannot_conflict() {
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .args(["--mode", "strict", "--backend", "z3"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--backend"));
}

#[test]
#[ignore = "requires driver, AnTT and Z3"]
fn only_emitted_exit_checks_count_for_invariant_assurance() {
    let source = r#"
        #[derive(Verify)] #[invariant(self.amount > 0)]
        pub struct Token { pub amount:u8 }
        #[verify] pub fn empty(t:[Token;0])->u8 {0}
        #[verify] pub fn take(t:Token)->u8 {t.amount}
        #[verify] pub fn read(t:&Token)->u8 {t.amount}
        #[verify] pub fn reset(t:&mut Token) {t.amount=1;}
        #[ensures(result == t.amount)] pub fn observed(t:&Token)->u8 {t.amount}
    "#;
    for mode in ["fast", "strict", "hybrid"] {
        let doc = run(source, &["--mode", mode, "--trace"], None, 0);
        let rows = doc["results"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        for row in rows {
            let (level, count) = match row["function"].as_str().unwrap() {
                "empty" | "read" | "take" => ("L2", 0),
                "reset" => ("L4", 1),
                "observed" => ("L3", 0),
                _ => panic!("unexpected function {row}"),
            };
            assert_eq!(row["level"], level, "{row}");
            assert_eq!(row["exit_invariant_goals"], count);
            assert_eq!(
                row["specification"]["invariants"].as_array().unwrap().len(),
                1
            );
        }
        let changed = source.replace("t.amount=1", "t.amount=0");
        let bad = run(&changed, &["--mode", mode, "--function", "reset"], None, 1);
        let failed = &bad["results"][0];
        assert_eq!(failed["status"], "Unknown");
        assert_eq!(failed["exit_invariant_goals"], 1);
        assert!(failed["level"].is_null());
    }
}

#[test]
#[ignore = "requires driver, AnTT and Z3"]
fn an_abstract_first_path_must_not_hide_a_later_compiled_failure() {
    let case = r#"
        #[ensures(result <= 1)] pub fn weak(x:u8)->u8 {0}
        #[ensures(result == x)]
        pub fn call(x:u8)->u8 { if x==0 {weak(x)} else if x==1 {0} else {x} }
    "#;
    for mode in ["fast", "strict", "hybrid"] {
        let quiet = run(case, &["--mode", mode, "--no-replay", "--timings"], None, 1);
        let first = &quiet["results"][1];
        assert_eq!(first["provenance"], "UnconfirmedCandidate", "{quiet}");
        assert_eq!(first["counterexample"]["x"], "0");
        assert_eq!(quiet["counts"]["replay"], 0);

        let report = run(case, &["--mode", mode, "--timings"], None, 1);
        let failed = &report["results"][1];
        assert_eq!(failed["provenance"], "ConcreteCounterexample", "{report}");
        assert_eq!(failed["counterexample"]["x"], "1");
        assert_eq!(failed["replay"]["value"], "0u8");
        assert_eq!(failed["replay"]["z3_unique_result"], "1u8");
        for row in [failed, first] {
            assert_eq!(row["open_goals"].as_array().unwrap().len(), 2);
        }
        for i in 0..2 {
            for key in ["kind", "index"] {
                assert_eq!(failed["open_goals"][i][key], first["open_goals"][i][key]);
            }
        }
        assert_eq!(report["counts"]["replay"], 2);
        assert!(
            !failed["message"]
                .as_str()
                .unwrap()
                .contains("did not reproduce")
        );
    }
}

#[test]
#[ignore = "requires driver and Z3"]
fn bounded_model_search_preserves_the_first_unconfirmed_input_and_all_open_goals() {
    let case = r#"
        #[ensures(result <= 5)] fn weak(x:u8)->u8 {if x<=5 {x} else {5}}
        #[ensures(result == x)]
        fn call(x:u8)->u8 {
            if x==0 {weak(0)} else if x==1 {weak(1)} else if x==2 {weak(2)}
            else if x==3 {weak(3)} else if x==4 {weak(4)} else {x}
        }
    "#;
    let report = run(case, &["--mode", "fast", "--timings"], None, 1);
    let row = &report["results"][1];
    assert_eq!(row["provenance"], "UnconfirmedCandidate", "{report}");
    assert_eq!(row["counterexample"]["x"], "0");
    assert_eq!(row["open_goals"].as_array().unwrap().len(), 5);
    assert_eq!(report["counts"]["replay"], 4);
    assert!(
        row["message"]
            .as_str()
            .unwrap()
            .contains("stopped after 4 models")
    );

    let duplicate = r#"
        #[ensures(result <= 1)] fn weak(x:u8)->u8 {0}
        #[requires(x == 0)] #[ensures(result == x)] #[ensures(result != 1)]
        fn call(x:u8)->u8 {weak(x)}
    "#;
    let report = run(duplicate, &["--mode", "fast", "--timings"], None, 1);
    assert_eq!(
        report["results"][1]["open_goals"].as_array().unwrap().len(),
        2
    );
    assert_eq!(report["counts"]["replay"], 1);
}

#[test]
#[ignore = "requires driver, AnTT, Z3"]
fn old_flags_are_exact_aliases_and_failures_have_distinct_evidence() {
    let default = run(GOOD, &[], None, 0);
    for (mode, backend, proof) in [
        ("strict", "antt", "KernelChecked"),
        ("hybrid", "antt", "KernelChecked"),
        ("fast", "z3", "SolverVerified"),
    ] {
        let v = run(GOOD, &["--mode", mode], None, 0);
        let r = &v["results"][0];
        assert_eq!(r["status"], "Proven");
        assert_eq!(r["mode"], mode);
        assert_eq!(r["backend"], backend);
        assert_eq!(r["provenance"], proof);
        assert_eq!(r["cached"], false);
        if mode == "hybrid" {
            assert_eq!(r["screening"]["unsat"], r["obligations"]);
        } else {
            let alias = run(GOOD, &["--backend", backend], None, 0);
            assert_eq!(alias["results"][0]["mode"], mode);
            assert_eq!(alias["results"][0]["provenance"], proof);
            assert!(r.get("screening").is_none());
        }
        let bad = run(BAD, &["--mode", mode], None, 1);
        let bad = &bad["results"][0];
        assert_eq!(bad["status"], "Disproven");
        assert_eq!(bad["provenance"], "ConcreteCounterexample");
        assert_eq!(bad["counterexample"]["x"], "255");
        assert_eq!(bad["replay"]["value"], "0u8");
        assert_eq!(bad["replay"]["z3_unique_result"], "255u8");
        let candidate = run(BAD, &["--mode", mode, "--no-replay"], None, 1);
        assert_eq!(candidate["results"][0]["status"], "Unknown");
        assert_eq!(
            candidate["results"][0]["provenance"],
            "UnconfirmedCandidate"
        );
        assert!(candidate["results"][0]["replay"].is_null());
    }
    assert_eq!(default["results"][0]["mode"], "strict");
    assert_eq!(default["results"][0]["provenance"], "KernelChecked");
}

#[test]
#[ignore = "requires driver, AnTT, Z3"]
fn hybrid_mixed_batch_blocks_the_caller_and_rechecks_valid_peers() {
    let src = format!(
        "{GOOD}\n{BAD}\n{}",
        r#"
#[ensures(result == n)] pub fn relay(n: u8) -> u8 {keep(n)}
#[ensures(result == n)] pub fn trusts_wrong(n: u8) -> u8 {wrong(n)}
#[ensures(result == (x < 8))] pub fn small(x: u8) -> bool {x < 8}
#[requires(x > 3)] #[requires(x < 3)] #[ensures(result == x)] pub fn impossible(x: u8) -> u8 {x}
#[ensures(result == x)] pub fn wraps(x: u8) -> u8 {x.wrapping_add(0)}
#[ensures(result == x)] pub fn float_identity(x: f32) -> f32 {x}
"#
    );
    let doc = run(&src, &["--mode", "hybrid", "-j", "2"], None, 2);
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for r in rows {
        assert_eq!(r["mode"], "hybrid");
        assert_eq!(r["cached"], false);
        let expected = match r["function"].as_str().unwrap() {
            "keep" | "relay" | "small" => ("Proven", "KernelChecked"),
            "wrong" => {
                assert_eq!(r["screening"]["sat"], 1);
                ("Disproven", "ConcreteCounterexample")
            }
            "trusts_wrong" | "impossible" | "wraps" => ("Blocked", "Blocked"),
            "float_identity" => ("Unsupported", "Unsupported"),
            _ => panic!("wrong selection"),
        };
        assert_eq!(r["status"], expected.0, "{r}");
        assert_eq!(r["provenance"], expected.1);
    }
}

#[test]
#[ignore = "requires driver, Z3 and AnTT"]
fn fast_never_exports_a_kernel_artifact_and_hybrid_checks_fresh_binding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("evidence");
    let p = path.to_str().unwrap();
    let fast = run(GOOD, &["--mode", "fast", "--export", p], None, 2);
    assert_eq!(fast["results"][0]["provenance"], "Unsupported");
    assert!(!path.exists());
    let hybrid = run(GOOD, &["--mode", "hybrid", "--export", p], None, 0);
    assert_eq!(hybrid["results"][0]["evidence_level"], "L5");
    assert_eq!(hybrid["results"][0]["provenance"], "KernelChecked");
    // A changed source path and implementation cannot adopt the old certificate.
    let changed = run(BAD, &["--mode", "hybrid", "--against", p], None, 2);
    assert_eq!(changed["results"][0]["status"], "Blocked");
    assert!(
        changed["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("binding mismatch")
    );
}

#[cfg(unix)]
#[test]
#[ignore = "requires driver, Z3 and AnTT on Unix"]
fn no_kernel_downgrade_even_on_unsat_and_unknown_screening() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let real = std::env::var_os("ANTT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/tools/antt"))
        .canonicalize()
        .unwrap();
    let bin = base.join("target/release");
    fs::create_dir_all(&bin).unwrap();
    symlink(real.join("lib"), base.join("lib")).unwrap();
    symlink(real.join("target/release/antt"), bin.join("antt")).unwrap();
    symlink("/bin/false", bin.join("antt-core")).unwrap();
    for mode in ["hybrid", "strict"] {
        let v = run(GOOD, &["--mode", mode], Some(("ANTT", base)), 2);
        let r = &v["results"][0];
        assert_eq!(r["status"], "InternalError");
        assert_eq!(r["provenance"], "InternalError");
        assert!(
            r["message"]
                .as_str()
                .unwrap()
                .contains("core recheck failed")
        );
    }
    let v = run(GOOD, &["--mode", "fast"], Some(("ANTT", base)), 0);
    assert_eq!(v["results"][0]["provenance"], "SolverVerified");
    let v = run(BAD, &["--mode", "hybrid"], Some(("ANTT", base)), 1);
    assert_eq!(v["results"][0]["provenance"], "ConcreteCounterexample");
    // Protocol fixtures exercise UNKNOWN separately from a truncated reply.
    let z = base.join("z3");
    for (reply, status, code) in [
        ("sat\\nunknown", "Proven", 0),
        ("unknown\\nunsat", "Unknown", 1),
        ("sat", "InternalError", 2),
        ("sat\\nunsat\\nunsat", "InternalError", 2),
    ] {
        fs::write(
            &z,
            format!("#!/bin/sh\ncat >/dev/null\nprintf '{reply}\\n'\n"),
        )
        .unwrap();
        fs::set_permissions(&z, fs::Permissions::from_mode(0o700)).unwrap();
        let v = run(GOOD, &["--mode", "hybrid"], Some(("Z3", &z)), code);
        let r = &v["results"][0];
        assert_eq!(r["status"], status, "{r}");
        if status == "Proven" {
            assert_eq!(r["screening"]["unknown"], 1);
            assert_eq!(r["provenance"], "KernelChecked");
        }
    }
}
