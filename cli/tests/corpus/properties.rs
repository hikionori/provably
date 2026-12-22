//! Generate signed, branched programs with a deterministic seed. The expected
//! safety verdict and output interval come from Rust's checked arithmetic.
use super::{output, verify};
use serde_json::Value;
use std::{collections::BTreeMap, fmt::Write};

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 56) as u8
    }

    fn pipeline(&mut self, mut value: i8, mut code: Option<&mut String>) -> Option<i8> {
        let mut ok = true;
        for _ in 0..3 {
            let bound = self.next() as i8;
            let divisor = [-7, -3, -2, -1, 2, 3, 5, 8][(self.next() % 8) as usize];
            let (op, rhs, checked) = match self.next() % 6 {
                0 => ("+", bound, value.checked_add(bound)),
                1 => ("-", bound, value.checked_sub(bound)),
                2 => ("*", divisor, value.checked_mul(divisor)),
                3 => ("/", divisor, value.checked_div(divisor)),
                _ => ("%", divisor, value.checked_rem(divisor)),
            };
            if let Some(src) = &mut code {
                writeln!(src, "v = v {op} ({rhs});").unwrap();
            }
            if let Some(v) = checked {
                value = v;
            } else {
                ok = false;
            }
        }
        ok.then_some(value)
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn generated_programs_agree_with_checked_i8_arithmetic() {
    let mut stream = Seed(0x55_77_11_99);
    let mut programs = BTreeMap::new();
    let mut source = String::new();
    for i in 0..24 {
        let name = format!("generated_{i}");
        let cutoff = (stream.next() % 127) as i8 - 63;
        let (mut a, mut b) = (String::new(), String::new());
        let left = stream.0;
        stream.pipeline(0, Some(&mut a));
        let right = stream.0;
        stream.pipeline(0, Some(&mut b));
        let mut failures = vec![];
        let (mut min, mut max) = (i8::MAX, i8::MIN);
        for x in i8::MIN..=i8::MAX {
            let mut seed = Seed(if x < cutoff { left } else { right });
            match seed.pipeline(x, None) {
                Some(y) => {
                    min = min.min(y);
                    max = max.max(y);
                }
                None => failures.push(x),
            }
        }
        // An expression can panic on *every* input. Its normal output set is
        // empty, but the safety obligations still have to reject the program.
        let post = if min > max {
            "false".to_owned()
        } else {
            format!("result >= {min} && result <= {max}")
        };
        let function = format!(
            r#"
            #[ensures({post})]
            fn {name}(x:i8)->i8 {{
                let mut v = x;
                if x < {cutoff} {{ {a} }} else {{ {b} }}
                v
            }}
        "#
        );
        source.push_str(&function);
        programs.insert(name, (failures, function));
    }
    assert!(programs.values().any(|(xs, _)| xs.is_empty()));
    assert!(programs.values().any(|(xs, _)| !xs.is_empty()));
    let out = verify(&source);
    assert_eq!(out.status.code(), Some(1), "{}", output(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    for row in report["results"].as_array().unwrap() {
        let name = row["function"]
            .as_str()
            .unwrap()
            .rsplit("::")
            .next()
            .unwrap();
        let (failures, function) = programs.remove(name).unwrap();
        if failures.is_empty() {
            assert_eq!(row["status"], "Proven", "{function}\n{row}");
        } else {
            assert!(
                matches!(row["status"].as_str(), Some("Unknown" | "Disproven")),
                "{function}\n{row}"
            );
            let x: i8 = row["counterexample"]["x"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!(failures.contains(&x), "{function}\n{row}");
        }
    }
    assert!(
        programs.is_empty(),
        "missing generated results: {programs:?}"
    );
}
