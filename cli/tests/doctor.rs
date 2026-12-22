#![cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
#[ignore = "requires rustup, driver, AnTT and Z3"]
fn doctor_checks_the_pinned_solver_and_both_directions_of_the_smoke_test() {
    let cmd = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
        command.arg("doctor");
        command
    };
    let ok = cmd().output().unwrap();
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let text = String::from_utf8_lossy(&ok.stdout);
    assert!(text.contains("Z3 screening and compiled replay passed"));
    assert!(text.contains("core recheck passed"));
    let dir = tempfile::tempdir().unwrap();
    let solver = dir.path().join("foreign-z3");
    fs::write(&solver, "#!/bin/sh\necho 'Z3 version 1.2.3 - 64 bit'\n").unwrap();
    for (mode, message) in [
        (0o600, "non-executable Z3"),
        (0o700, "expected Z3 version 4.15.4"),
    ] {
        fs::set_permissions(&solver, fs::Permissions::from_mode(mode)).unwrap();
        let out = cmd().env("Z3", &solver).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains(message) && error.contains("foreign-z3"),
            "{error}"
        );
    }
}
