//! Real end-to-end verification and replay, separate from the exhaustive
//! arithmetic differential tests in execute::bits.
use serde_json::Value;
use std::{collections::BTreeMap, process::Command};

fn check(source: &str, backend: &str, success: bool) -> BTreeMap<String, Value> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bits.rs");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg(&file)
        .args([
            "--backend",
            backend,
            "--no-cache",
            "--format",
            "json",
            "--timeout-ms",
            "90000",
        ])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "missing report: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let rows = report["results"].as_array().unwrap();
    let mut functions = BTreeMap::new();
    for row in rows {
        let name = row["function"].as_str().unwrap().to_owned();
        assert!(
            functions.insert(name, row.clone()).is_none(),
            "duplicated {row}"
        );
    }
    assert_eq!(output.status.success(), success, "{backend}: {rows:?}");
    functions
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn mathematical_contracts_for_machine_bit_operations() {
    let boundary = r#"
        #[requires(x == u128::MAX)]
        #[ensures(result == 170141183460469231731687303715884105728)]
        fn top_bit(x:u128)->u128{x<<127u8}
        #[requires(x == i128::MIN)] #[ensures(result == -1)]
        fn sign(x:i128)->i128{x >> 127}
        #[requires(x == i128::MAX)] #[ensures(result == i128::MIN)]
        fn left_neg(x:i128)->i128{x << 127}
        #[ensures(result == 0)] fn cancel(x:u128)->u128{x ^ x}
        #[ensures(result + x == u128::MAX)]
        fn complement(x:u128)->u128{x^u128::MAX}
        #[ensures(result + x == -1)] fn signed_complement(x:i128)->i128{x ^ -1}
        #[requires(x == u128::MAX)]
        #[ensures(result == 170141183460469231731687303715884105731)]
        fn both_ends(x:u128)->u128{x & 0x80000000000000000000000000000003}
        #[ensures(result == x / 4)] fn count(x:usize)->usize{x>>2u8}
        #[ensures(result + x == -1)] fn signed_pointer(x:isize)->isize{!x}
    "#;
    for backend in ["z3", "antt"] {
        for (source, total) in [(include_str!("../../samples/bits.rs"), 14), (boundary, 9)] {
            let functions = check(source, backend, true);
            assert_eq!(functions.len(), total);
            for row in functions.values() {
                assert_eq!(row["status"], "Proven", "{backend}: {row}");
            }
        }
    }
}

#[test]
#[ignore = "requires compiler driver, Z3 and AnTT"]
fn mutations_and_invalid_shift_counts_replay_against_compiled_rust() {
    let source = r#"
        #[requires(x==128)] #[ensures(result==x*2)] fn shift(x:u8)->u8{x<<1}
        #[requires(x==-7)] #[ensures(result==x/2)] fn arith(x:i8)->i8{x>>1u64}
        #[requires(x==-1)] #[ensures(result==x%16)] fn low(x:i8)->i8{x&15}
        #[requires(x==u128::MAX)] #[ensures(result==0)] fn overflow(x:u128)->u128{x<<127}
        #[requires(x==255)] #[ensures(result==x)] fn bad_tag(x:u8)->u8{x^128}
        #[requires(x==-1)] #[ensures(result==0)] fn bad_neg(x:i8)->i8{x<<2}
        #[requires(x==-128)] #[ensures(result==-127)] fn bad_or(x:i8)->i8{x | 3}
        #[requires(x==i128::MIN)] #[ensures(result==0)] fn invert(x:i128)->i128{!x}
        #[requires(x==128)] #[ensures(result == if x<=128{x+128}else{x-128})]
        fn wrong_cut(x:u8)->u8{x^128}
        #[requires(x==0)] #[ensures(result==0)]
        fn left(x:u8)->u8{let k=if x==0{8u32}else{1u32}; x<<k}
        #[requires(x==1)] #[ensures(result==0)]
        fn right(x:i8)->i8{let k=if x==1{-1i8}else{1i8}; x>>k}
    "#;
    for backend in ["z3", "antt"] {
        let functions = check(source, backend, false);
        let values = [
            ("shift", "0u8"),
            ("arith", "-4i8"),
            ("low", "15i8"),
            ("overflow", "170141183460469231731687303715884105728u128"),
            ("bad_tag", "127u8"),
            ("bad_neg", "-4i8"),
            ("bad_or", "-125i8"),
            ("invert", "170141183460469231731687303715884105727i128"),
            ("wrong_cut", "0u8"),
        ];
        assert_eq!(functions.len(), values.len() + 2);
        for row in functions.values() {
            assert_eq!(row["status"], "Disproven", "{backend}: {row}");
        }
        for (name, expected) in values {
            let replay = &functions[name]["replay"];
            assert_eq!(replay["outcome"], "value", "{backend}: {name}");
            assert_eq!(replay["value"], expected, "{backend}: {name}");
        }
        for name in ["left", "right"] {
            assert_eq!(
                functions[name]["replay"]["outcome"], "panic",
                "{backend}: {name}"
            );
        }
    }
}

#[test]
#[ignore = "requires compiler driver and Z3"]
fn reject_dynamic_operands_and_unverified_methods() {
    let source = r#"
        #[ensures(result==x)] fn and(x:u8,y:u8)->u8{x&y}
        #[ensures(result==x)] fn or(x:u8,y:u8)->u8{x|y}
        #[ensures(result==x)] fn xor(x:u8,y:u8)->u8{x^y}
        #[ensures(result==x)] fn left(x:u8,y:u32)->u8{x<<y}
        #[ensures(result==x)] fn right(x:i64,y:i8)->i64{x>>y}
        #[ensures(result==x)] fn wrapping(x:u32)->u32{x.wrapping_shl(5)}
    "#;
    let functions = check(source, "z3", false);
    assert_eq!(functions.len(), 6);
    for name in ["and", "or", "xor", "left", "right"] {
        let row = &functions[name];
        assert_eq!(row["status"], "Unsupported", "{row}");
        assert!(
            row["message"].as_str().unwrap().contains("constant"),
            "{row}"
        );
    }
    assert_eq!(functions["wrapping"]["status"], "Blocked");
}
