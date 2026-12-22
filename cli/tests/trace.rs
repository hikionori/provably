//! Tracing is observational. Reports, replay and proof evidence remain independent.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn check(file: &Path, flags: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(file)
        .args(flags)
        .output()
        .unwrap()
}

#[test]
fn tracing_requires_json() {
    let out = check(Path::new("unused.rs"), &["--trace"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--trace requires --format json"));
}

#[test]
#[ignore = "requires driver, Z3 and AnTT"]
fn traced_goals_preserve_labels_locations_and_verdicts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("trace.rs");
    fs::write(
        &file,
        r#"
#[requires(n < 255)]
#[ensures(result == n || result == n + 1)]
fn inc(n: u8, flag: bool) -> u8 { if !flag {return n;} n+1 }
#[ensures(result == x)]
fn wrong(x: i8) -> i8 { if x == -128 {0} else {x} }
#[ensures(p[0] == old(p[1]))]
fn replace(p: &mut [bool; 2]) { p[0] = p[1]; }
"#,
    )
    .unwrap();
    for backend in ["antt", "z3"] {
        let mut flags = vec!["--backend", backend, "--no-cache", "--format", "json"];
        let plain = check(&file, &flags);
        flags.push("--trace");
        let traced = check(&file, &flags);
        assert_eq!(plain.status.code(), Some(1));
        assert_eq!(plain.status.code(), traced.status.code());
        let mut doc: Value = serde_json::from_slice(&traced.stdout).unwrap();
        for row in doc["results"].as_array_mut().unwrap() {
            let t = row.as_object_mut().unwrap().remove("trace").unwrap();
            assert_eq!(t["version"], 1);
            assert_eq!(t["body"]["name"], row["function"]);
            let paths = t["paths"].as_array().unwrap();
            assert_eq!(paths.len() as u64, row["obligations"].as_u64().unwrap());
            for key in ["problem", "normalized"] {
                let goals = t[key]["goals"].as_array().unwrap();
                assert_eq!(goals.len(), paths.len());
                for (i, goal) in goals.iter().enumerate() {
                    assert_eq!(goal["kind"], t["problem"]["goals"][i]["kind"]);
                    assert_eq!(goal["span"], t["problem"]["goals"][i]["span"]);
                }
            }
            let returns = t["returns"].as_array().unwrap();
            assert!(!returns.is_empty());
            for exit in returns {
                let index = exit["first_goal"].as_u64().unwrap() as usize;
                assert_eq!(paths[index], exit["path"]);
                assert_eq!(exit["path"][0], 0);
                assert!(exit["goal_count"].as_u64().unwrap() > 0);
            }
            match row["function"].as_str().unwrap() {
                "inc" => assert_eq!(returns.len(), 2),
                "wrong" => assert_eq!(row["status"], "Disproven"),
                "replace" => {
                    let post = &returns[0]["poststate"];
                    assert_eq!(post[0][0], "p[0]");
                    assert_eq!(post[1][0], "p[1]");
                    assert_eq!(post[0][1], post[1][1]);
                }
                _ => panic!("unknown subject"),
            }
        }
        assert_eq!(doc, serde_json::from_slice::<Value>(&plain.stdout).unwrap());
    }
}

#[test]
#[ignore = "requires driver and Z3"]
fn full_precision_and_entry_guard_paths() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("entry.rs");
    fs::write(
        &file,
        "#[requires(0/x == 0)] #[ensures(result == x)] fn f(x:i128)->i128{x}",
    )
    .unwrap();
    let out = check(&file, &["--backend", "z3", "--trace", "--format", "json"]);
    let data = String::from_utf8(out.stdout).unwrap();
    assert!(data.contains(&i128::MIN.to_string()));
    assert!(data.contains(&i128::MAX.to_string()));
    let doc: Value = serde_json::from_str(&data).unwrap();
    let r = &doc["results"][0];
    assert_eq!(r["status"], "Unknown");
    assert!(r["trace"]["paths"][0].as_array().unwrap().is_empty());
    assert!(
        r["trace"]["problem"]["goals"][0]["kind"]
            .as_str()
            .unwrap()
            .starts_with("definedness:")
    );
}
