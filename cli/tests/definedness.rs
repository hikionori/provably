//! Partial mathematical expressions carry proof obligations even in assumptions.
use serde_json::Value;
use std::process::Command;

fn run(source: &str, mode: &str) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.rs");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&path)
        .args([
            "--backend",
            mode,
            "--format",
            "json",
            "--timeout-ms",
            "90000",
        ])
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    result["results"].as_array().unwrap().clone()
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn lazy_guards_and_independently_validated_inputs() {
    for mode in ["z3", "antt"] {
        let results = run(include_str!("../../samples/definedness.rs"), mode);
        assert_eq!(results.len(), 4, "{results:?}");
        for row in results {
            assert_eq!(row["status"], "Proven", "{row}");
        }
    }
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn partial_contracts_cannot_discharge_their_own_guards() {
    let input = r#"
#[ensures(result == x / 0)] fn zero(x:u32)->u32 {0}
#[ensures(result == x % 0)] fn rem(x:u32)->u32 {x}
#[requires(10/x > 1)] #[ensures(result == x)] fn assumes_nonzero(x:u32)->u32 {x}
#[assumes(x / x == 1)] #[ensures(result == x)] fn circular(x:u8)->u8 {x}
#[hint(0 / x == 0)] #[ensures(result == x)] fn unused_hint(x:u8)->u8 {x}
#[ghost(q = x / x)] #[ensures(result == x)] fn unused_ghost(x:u8)->u8 {x}
#[ensures(x.is_none() && x.unwrap() == 1 || result == 0)] fn none(x:Option<u8>)->u8 {0}
#[ensures(!x.is_ok() || result == 0 || x.unwrap() == 0)] 
#[ensures(x.unwrap() == x.unwrap())] fn error(x:Result<u8,u8>)->u8 {0}
"#;
    for mode in ["z3", "antt"] {
        let results = run(input, mode);
        assert_eq!(results.len(), 8, "{results:?}");
        for row in results {
            assert_eq!(row["status"], "Unknown", "{row}");
            assert!(
                row["message"].as_str().unwrap().contains("definedness:"),
                "{row}"
            );
            assert!(row["replay"].is_null(), "{row}");
        }
    }
}

#[test]
#[ignore = "requires compiler driver and Z3"]
fn guard_domains_at_loops_recursion_and_adt_boundaries() {
    let input = r#"
#[derive(Verify)]
#[invariant(self.num/self.denom == 0)]
struct Frac { num:u8, denom:u8 }
#[ensures(result == f.num)] fn read(f:Frac)->u8{ f.num }

#[decreases(n / x)] #[ensures(result == 0)]
fn recurse(n:u8,x:u8)->u8{ if n==0 {0} else {recurse(n-1,x)} }

#[decreases(math_sub(n,i))] #[loop_invariant(i<=n && 0/i == 0)] #[ensures(result == n)]
fn counter(n:u8)->u8 {let mut i=0;while i<n{i+=1}i}

#[requires(y != 0 && x / y == 3)] #[ensures(result == 3)]
fn short_circuit(x:u8,y:u8)->u8{x / y}

#[ensures(true || x / 0 == 1)] fn lazy(x:u8)->u8{x}
#[ensures(true || x / false == 1)] fn ill_typed(x:u8)->u8{x}
"#;
    let rows = run(input, "z3");
    for (name, status) in [
        ("read", "Unknown"),
        ("recurse", "Unknown"),
        ("counter", "Unknown"),
        ("short_circuit", "Proven"),
        ("lazy", "Proven"),
        ("ill_typed", "Unsupported"),
    ] {
        let row = rows
            .iter()
            .find(|r| r["function"] == name)
            .unwrap_or_else(|| panic!("{rows:?}"));
        assert_eq!(row["status"], status, "{row}");
        if status == "Unknown" {
            assert!(
                row["message"].as_str().unwrap().contains("definedness:"),
                "{row}"
            );
        }
    }
}

#[test]
#[ignore = "requires compiler, Z3 and AnTT"]
fn conditionals_are_typed_and_lazy() {
    let source = r#"
#[ensures(result == if d == 0 {0} else {n / d})]
fn safe(n:u8,d:u8)->u8 {if d==0 {0} else {n/d}}
#[ensures(if x.is_some() {x.unwrap()==result} else if result>0 {false} else {true})]
fn payload(x:Option<u8>)->u8 {match x {None=>0,Some(v)=>v}}
#[ensures(result == if d == 0 {n/d} else {0})]
fn wrong(n:u8,d:u8)->u8 {0}
#[ensures(if true { true } else { 0 })] fn sorts()->bool{true}
#[ensures(if true { true })] fn missing()->bool{true}
#[ensures(if true { let a = false; a } else { true })] fn extra()->bool{true}
"#;
    for mode in ["z3", "antt"] {
        let rows = run(source, mode);
        assert_eq!(rows.len(), 6, "{rows:?}");
        for (r, expected) in rows.iter().zip([
            "Proven",
            "Proven",
            "Unknown",
            "Unsupported",
            "Unsupported",
            "Unsupported",
        ]) {
            assert_eq!(r["status"], expected, "{r}");
        }
    }
}
