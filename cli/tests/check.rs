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
        .env(
            "ANTT",
            std::env::var_os("ANTT").unwrap_or_else(|| dir.path().into()),
        )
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
            "#[provably::ensures(result==a)] fn f(a:u8)->u8 {a*2}",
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
        "UNPROVED wrong",
        "ensures #1",
    ] {
        assert!(failures.contains(part), "{failures}");
    }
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
