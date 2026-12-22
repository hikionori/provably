use std::{
    fs,
    process::{Command, Output},
};

// Keep the branch explicit to exercise both MIR successors.
#[allow(clippy::implicit_saturating_sub)]
#[path = "../../samples/valid.rs"]
mod valid;

fn check(source: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.rs");
    fs::write(&file, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("provably")
        .arg(file)
        .output()
        .unwrap()
}

#[test]
fn normal_rust_keeps_its_behavior() {
    assert_eq!(valid::withdraw(100, 20), 80);
    assert_eq!(valid::increment(100), 101);
    assert_eq!(valid::cap(80, 85), 85);
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            assert_eq!(valid::saturating(a, b), a.saturating_sub(b));
        }
    }
}

#[test]
fn reject_unsupported_source_before_backend() {
    for (input, expected) in [
        ("", "nonempty"),
        ("fn f(a:u8)->u8 {a}", "missing"),
        (
            "#[provably::ensures(result==y)] fn f(a:u8)->u8 {a}",
            "unknown contract",
        ),
        (
            "#[provably::requires(result==0)] #[provably::ensures(result==a)] fn f(a:u8)->u8 {a}",
            "precondition",
        ),
        (
            "#[provably::ensures(result==a)] fn f(a:u8)->u8 {a.wrapping_add(1)}",
            "unsupported",
        ),
        (
            "#[provably::ensures(result==a)] fn f(a:u32)->u32 {a<<a}",
            "unsupported",
        ),
        (
            "#[provably::ensures(result==a)] fn f(a:u8)->u8 {loop {}}",
            "unsupported",
        ),
    ] {
        let out = check(input);
        assert_eq!(out.status.code(), Some(2));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(expected), "{err}");
    }
}

#[test]
#[ignore = "requires built AnTT"]
fn real_backend() {
    let out = check(include_str!("../../samples/valid.rs"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout)
            .matches("PROVED ")
            .count(),
        4
    );
    let out = check(include_str!("../../samples/invalid.rs"));
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let failures = String::from_utf8_lossy(&out.stderr);
    for part in [
        "UNPROVED overflow",
        "arithmetic safety",
        "18446744073709551615",
        "Compiled Rust panicked.",
        "UNPROVED wrong",
        "ensures #1",
        "Compiled Rust returned 0u8",
        "The only return value satisfying the contract",
    ] {
        assert!(failures.contains(part), "{failures}");
    }
}

#[test]
#[ignore = "requires driver and Z3"]
fn human_report_separates_solver_evidence_replays_and_unconfirmed_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("explain.rs");
    let run = |input: &str, flags: &[&str], expected: i32| {
        fs::write(&file, input).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg(&file)
            .args(["--mode", "fast"])
            .args(flags)
            .output()
            .unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.code(), Some(expected), "{text}");
        text
    };
    let mutant = "#[ensures(result==x)] fn edge(x:u8)->u8{if x==255 {0} else {x}}";
    let normal = run(mutant, &[], 1);
    for message in ["Replayed inputs · x = 255", "returned 0u8", "is 255u8 (Z3)"] {
        assert!(normal.contains(message), "{normal}");
    }
    assert!(!normal.contains("Normalized obligations"));
    let open = run(mutant, &["--verbose", "--no-replay"], 1);
    for message in [
        "Unconfirmed candidate · x = 255",
        "open goal",
        "v0 = x",
        "given ",
        "show  ",
        "bb0 →",
    ] {
        assert!(open.contains(message), "{open}");
    }
    assert!(!open.contains("Compiled Rust returned"));
    let proven = run(
        "#[ensures(result==x)] fn edge(x:u8)->u8{x}",
        &["--verbose"],
        0,
    );
    assert!(proven.contains("Fast mode trusts Z3") && proven.contains("SolverVerified"));
    assert!(!proven.contains("open goal"));
    let unsupported = run("#[ensures(result==x)] fn identity(x:f32)->f32{x}", &[], 2);
    assert!(
        unsupported.contains("Floating-point rounding"),
        "{unsupported}"
    );
    let empty = run(
        "#[requires(x>3)] #[requires(x<=3)] #[ensures(result==x)] fn f(x:u8)->u8{x}",
        &[],
        2,
    );
    assert!(
        empty.contains("PV0006") && empty.contains("No input satisfies"),
        "{empty}"
    );
    let json = run(mutant, &["--verbose", "--format", "json"], 2);
    assert!(json.contains("--trace --format json"), "{json}");
}

#[test]
#[ignore = "requires built AnTT"]
fn paths_and_contracts() {
    let src = "#[provably::requires(a <= 100)] #[provably::ensures(result <= 101)]
        fn f(a:u8,b:u8)->u8 {let k = a+1; if b >= k {return k;} if b < a {a} else {b}}";
    for (source, code) in [
        (src.to_owned(), 0),
        (src.replace("101", "100"), 1),
        (src.replace("a <= 100", "a <= 255"), 1),
        (src.replace("return k", "return b"), 1),
    ] {
        let out = check(&source);
        assert_eq!(
            out.status.code(),
            Some(code),
            "{source} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
