//! Executing a candidate is optional. A model alone never establishes a failure.
use serde_json::Value;
use std::process::Command;

#[test]
#[ignore = "requires compiler driver and Z3"]
fn replay_is_explicitly_suppressible_and_respects_raw_identifiers() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("keyword.rs");
    std::fs::write(&file, "#[ensures(result == x)] fn r#match(x:u8)->u8{0}").unwrap();
    for suppress in [true, false] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
        cmd.arg(&file).args(["--backend", "z3", "--format", "json"]);
        if suppress {
            cmd.arg("--no-replay");
        }
        let output = cmd.output().unwrap();
        assert!(!output.status.success());
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let row = &data["results"][0];
        assert!(row["counterexample"]["x"].is_string(), "{row}");
        if suppress {
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(row["replay"].is_null(), "{row}");
        } else {
            assert_eq!(row["status"], "Disproven", "{row}");
            assert_eq!(row["replay"]["value"], "0u8", "{row}");
        }
    }
}

fn products(source: &str, backend: &str, flags: &[&str]) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixed.rs");
    std::fs::write(&file, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&file)
        .args(["--backend", backend, "--format", "json", "--no-cache"])
        .args(flags)
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{data}");
    data["results"].as_array().unwrap().clone()
}

#[test]
#[ignore = "requires compiler adapter, Z3, AnTT and native linking"]
fn structured_inputs_require_opt_in_and_preserve_indices_and_extrema() {
    let source = r#"
    #[requires(data[1][0]==255 && offset.0==0 && offset.1)]
    #[ensures(result == data[1][0] + offset.0)]
    fn lookup(data:&[[u8;2];2],offset:(u8,bool),empty:(),stub:[i8;0])->u8{0}

    #[requires(pair.0[0].0 == u128::MAX && pair.1 == i128::MIN)]
    #[ensures(result == pair.0[0].0)]
    fn wide(pair:([(u128,);1],i128))->u128 {1}

    #[requires(*n == 0)]
    #[ensures(result == *n)]
    fn shared(n:&u64) -> u64 {1}

    #[requires(values[0]==i8::MIN)]
    #[ensures(result == values[0])]
    fn overflow(values:[i8;1])->i8 { values[0] / -1 }
    "#;
    for flags in [&[][..], &["--no-replay"][..]] {
        let candidates = products(source, "z3", flags);
        assert_eq!(candidates.len(), 4);
        for row in candidates {
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(row["replay"].is_null());
            assert!(row["counterexample"].is_object());
        }
    }
    for backend in ["z3", "antt"] {
        let rows = products(source, backend, &["--replay"]);
        assert_eq!(rows.len(), 4);
        for row in &rows {
            assert_eq!(row["status"], "Disproven", "{row}");
        }
        let args = &rows[0]["replay"]["arguments"];
        assert_eq!(args[0]["shared"]["array"][1]["array"][0], "255u8");
        assert_eq!(args[1], serde_json::json!({"tuple":["0u8","true"]}));
        assert_eq!(args[2], serde_json::json!({"tuple":[]}));
        assert_eq!(args[3], serde_json::json!({"array":[]}));
        assert_eq!(rows[0]["replay"]["z3_unique_result"], "255u8");
        let pair = &rows[1]["replay"]["arguments"][0]["tuple"];
        assert_eq!(
            pair[0]["array"][0]["tuple"][0],
            format!("{}u128", u128::MAX)
        );
        assert_eq!(pair[1], format!("{}i128", i128::MIN));
        assert_eq!(
            rows[1]["replay"]["z3_unique_result"],
            format!("{}u128", u128::MAX)
        );
        assert_eq!(
            rows[2]["replay"]["arguments"][0],
            serde_json::json!({"shared":"0u64"})
        );
        assert_eq!(rows[3]["replay"]["outcome"], "panic");
        assert_eq!(rows[3]["replay"]["arguments"][0]["array"][0], "-128i8");
    }
}

#[test]
#[ignore = "requires compiler adapter, Z3 and native linking"]
fn unrepresented_or_spurious_product_witnesses_are_not_confirmed() {
    let rows = products(
        r#"
    #[ensures(result == data[0])]
    fn mutable(data:&mut [u8;2])->u8 { data[0]=1; 0 }

    #[ensures(result == data[2])]
    fn undefined(data:[u8;2])->u8 { data[0] }

    #[ensures(result <= 255)]
    fn weak(data:[u8;2])->u8 { data[0] }
    #[ensures(result == data[0])]
    fn correct(data:[u8;2])->u8 { weak(data) }

    #[ensures(result[0]==1)]
    fn aggregate_return(x:u8)->[u8;1] { [x] }
    "#,
        "z3",
        &["--replay"],
    );
    assert_eq!(rows.len(), 5);
    for row in &rows {
        let expected = if row["function"] == "weak" {
            "Proven"
        } else {
            "Unknown"
        };
        assert_eq!(row["status"], expected, "{row}");
        assert!(row["replay"].is_null());
    }
    for i in [1, 3] {
        assert!(
            rows[i]["message"]
                .as_str()
                .unwrap()
                .contains("did not reproduce"),
            "{}",
            rows[i]
        );
    }
}
