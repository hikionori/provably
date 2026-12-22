#[path = "../../samples/pure.rs"]
mod examples;

use serde_json::Value;
use std::process::Command;

const DEMO: &str = include_str!("../../samples/pure.rs");

fn run(backend: &str, source: &str, filter: Option<&str>) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pure.rs");
    std::fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-provably"));
    cmd.arg(&file)
        .args(["--backend", backend, "--format", "json"]);
    if let Some(name) = filter {
        cmd.args(["--function", name]);
    }
    let output = cmd.output().unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = report["results"].as_array().unwrap();
    assert_eq!(
        output.status.success(),
        rows.iter().all(|r| r["status"] == "Proven"),
        "{report}"
    );
    rows.clone()
}

#[test]
fn compiled_contracts_agree_on_the_byte_domain() {
    for x in 0..=255 {
        if x < 254 {
            assert_eq!(examples::advance_two(x), examples::next(examples::next(x)));
        }
        assert_eq!(examples::saturate(x), x.saturating_add(1));
        if examples::high(x) {
            assert_eq!(examples::low_part(x), x % 128);
        }
    }
}

#[test]
#[ignore = "requires real adapter, Z3 and AnTT"]
fn checked_definitions_are_real_dependencies_for_both_backends() {
    for mode in ["z3", "antt"] {
        let rows = run(mode, DEMO, None);
        assert_eq!(rows.len(), 5, "{rows:?}");
        assert!(rows.iter().all(|r| r["status"] == "Proven"), "{rows:?}");
        assert_eq!(rows[2]["dependencies"], serde_json::json!(["next"]));
        assert_eq!(
            rows[2]["specification"]["definitions"]["next"]["spec"]["requires"],
            rows[0]["specification"]["requires"]
        );
        let broken = DEMO.replace("n + 1\n}", "n\n}");
        assert_ne!(broken, DEMO);
        let blocked = run(mode, &broken, Some("advance_two"));
        assert_eq!(blocked.len(), 2, "{blocked:?}");
        assert_eq!(blocked[0]["status"], "Disproven", "{blocked:?}");
        assert_eq!(blocked[1]["status"], "Blocked", "{blocked:?}");
        let fault = DEMO.replace("x + 2", "x + 1");
        let rows = run(mode, &fault, Some("advance_two"));
        assert_eq!(rows[1]["status"], "Disproven", "{rows:?}");
        assert!(
            rows[1]["replay"]["z3_unique_result"].is_string(),
            "{rows:?}"
        );
    }
}

#[test]
#[ignore = "requires real adapter and Z3"]
fn missing_side_conditions_and_invalid_pure_summaries_never_prove() {
    let bad = r#"
        #[pure] #[requires(n < 255)] #[ensures(result==n+1)] fn next(n:u8)->u8{n+1}
        #[pure] #[ensures(result>=n)] fn weak(n:u8)->u8{n}
        #[ensures(result==n)] fn impure(n:u8)->u8{n}
        #[pure] #[ensures(result==result)] fn circular(n:u8)->u8{n}
        #[pure] #[ensures(result==x)] fn identity(x:u8)->u8{x}
        #[ensures(result==crate::next(x))] fn domain(x:u8)->u8{if x==255 {0}else{x+1}}
        #[ensures(crate::identity(x+1)==crate::identity(x+1))] fn range(x:u8)->u8{x}
        #[ensures(result==crate::weak(x))] fn no_eq(x:u8)->u8{x}
        #[ensures(result==crate::impure(x))] fn no_pure(x:u8)->u8{x}
        #[ensures(result==crate::circular(x))] fn no_definition(x:u8)->u8{x}
        #[ensures(result==crate::not_here(x))] fn missing(x:u8)->u8{x}
        #[ensures(result==crate::next(true))] fn sort(x:u8)->u8{x}
        #[ensures(result==crate::identity(x,x))] fn extra(x:u8)->u8{x}
        #[pure] #[ensures(result==crate::bad(x))] fn bad(x:u8)->u8{x}
    "#;
    let rows = run("z3", bad, None);
    for name in [
        "domain",
        "range",
        "no_eq",
        "no_pure",
        "no_definition",
        "missing",
        "sort",
        "extra",
        "bad",
    ] {
        let r = rows
            .iter()
            .find(|row| row["function"] == name)
            .unwrap_or_else(|| panic!("{rows:?}"));
        if matches!(name, "domain" | "range") {
            assert_eq!(r["status"], "Unknown", "{r}");
            assert!(
                r["message"].as_str().unwrap().contains("definedness"),
                "{r}"
            );
        } else {
            assert_eq!(r["status"], "Unsupported", "{r}");
        }
    }
}

#[path = "../../samples/charges.rs"]
mod charges;

const CHARGES: &str = include_str!("../../samples/charges.rs");

#[test]
fn compare_charges_with_integer_accounting_for_all_byte_inputs() {
    for balance in 0..=u8::MAX {
        for amount in 0..=balance {
            let available = i16::from(balance) - i16::from(amount);
            assert_eq!(i16::from(charges::debit(balance, amount)), available);
            if amount != balance {
                assert_eq!(
                    i16::from(charges::after_fee(balance, amount)),
                    available - 1
                );
                assert_eq!(charges::keeps_reserve(balance, amount), available >= 11);
                if available >= 11 {
                    assert_eq!(i16::from(charges::settle(balance, amount)), available - 1);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires compiler adapter, Z3 and AnTT"]
fn composed_contracts_bind_every_definition_and_block_on_failed_leaves() {
    for backend in ["z3", "antt"] {
        let rows = run(backend, CHARGES, Some("settle"));
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r["status"] == "Proven"), "{rows:?}");
        assert_eq!(
            rows[3]["dependencies"],
            serde_json::json!(["after_fee", "keeps_reserve"])
        );
        let nested = &rows[3]["specification"]["definitions"]["keeps_reserve"]["spec"];
        assert_eq!(*nested, rows[2]["specification"]);
        let inner = &nested["definitions"]["after_fee"]["spec"];
        assert_eq!(*inner, rows[1]["specification"]);
        assert_eq!(
            inner["definitions"]["debit"]["spec"],
            rows[0]["specification"]
        );

        let mutant = CHARGES.replacen("    balance - amount\n", "    balance\n", 1);
        assert_ne!(mutant, CHARGES);
        let rows = run(backend, &mutant, Some("settle"));
        assert_eq!(rows[0]["status"], "Disproven");
        for row in &rows[1..] {
            assert_eq!(row["status"], "Blocked", "{row}");
        }

        let wrong = CHARGES.replace("    balance - amount - 1", "    balance - amount");
        let rows = run(backend, &wrong, Some("settle"));
        assert_eq!(rows[3]["status"], "Disproven", "{rows:?}");
        assert!(rows[3]["replay"]["z3_unique_result"].is_string());
    }
}

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn nested_requirements_do_not_leak_through_partial_inputs_or_cycles() {
    let missing = CHARGES.replace(
        "#[requires(amount < balance)]\n#[requires(crate::keeps_reserve",
        "#[requires(crate::keeps_reserve",
    );
    assert_ne!(missing, CHARGES);
    let rows = run("z3", &missing, Some("settle"));
    assert_eq!(rows[3]["status"], "Unknown", "{rows:?}");
    assert!(
        rows[3]["message"]
            .as_str()
            .unwrap()
            .contains("definedness: requires")
    );

    let cyclic = r#"
        #[pure] #[ensures(result == crate::second(x))] fn first(x:u8) -> u8 {x}
        #[pure] #[ensures(result == crate::first(x))] fn second(x:u8) -> u8 {x}
        #[ensures(result == crate::first(x))] fn root(x:u8) -> u8 {x}
    "#;
    for row in run("z3", cyclic, Some("root")) {
        assert_eq!(row["status"], "Unsupported", "{row}");
        assert!(row["message"].as_str().unwrap().contains("cyclic logical"));
    }
}

#[test]
#[ignore = "requires compiler adapter and Z3"]
fn logical_limits_reject_deep_definition_chains_and_expanding_substitution() {
    let mut source = String::from("#[pure] #[ensures(result==x)] fn f0(x:u8)->u8{x}\n");
    for n in 1..=5 {
        source.push_str(&format!(
            "#[pure] #[ensures(result==crate::f{}(x))] fn f{n}(x:u8)->u8{{x}}\n",
            n - 1
        ));
    }
    let rows = run("z3", &source, Some("f5"));
    assert!(rows[..5].iter().all(|r| r["status"] == "Proven"));
    assert_ne!(rows[5]["status"], "Proven");
    assert!(
        rows[5]["message"]
            .as_str()
            .unwrap()
            .contains("definition limit exceeded")
    );
    // Each application duplicates its argument. The definition graph has one
    // edge, so a limit on distinct dependency identities alone is insufficient.
    let nested = (0..30).fold("x".to_string(), |s, _| format!("crate::twice({s})"));
    let expanding = format!(
        r#"
        #[pure] #[requires(x < 128)] #[ensures(result == x+x)] fn twice(x:u8)->u8{{x+x}}
        #[requires(x==0)] #[ensures(result == {nested})] fn root(x:u8)->u8{{x}}
    "#
    );
    let rows = run("z3", &expanding, Some("root"));
    assert_eq!(rows[1]["status"], "Unknown");
    assert!(
        rows[1]["message"]
            .as_str()
            .unwrap()
            .contains("expansion limit exceeded")
    );
}
