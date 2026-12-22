//! Regression tests from a separate review of verifier correctness. These
//! deliberately mix valid and invalid programs so that a successful sibling
//! cannot hide an unsupported or unproved function.
use serde_json::Value;
use std::{collections::BTreeMap, fs, process::Command};

struct Run(BTreeMap<String, Value>);

impl Run {
    fn check(source: &str, timeout: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("case.rs");
        fs::write(&file, source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
            .arg("check")
            .arg(&file)
            .args([
                "--backend",
                "z3",
                "--format",
                "json",
                "--jobs",
                "2",
                "--no-cache",
            ])
            .arg("--timeout-ms")
            .arg(timeout.to_string())
            .output()
            .unwrap();
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{e}: {} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert_eq!(doc["schema_version"], 1);
        let mut rows = BTreeMap::new();
        for row in doc["results"].as_array().unwrap() {
            let name = row["function"].as_str().unwrap();
            assert!(
                rows.insert(name.to_owned(), row.clone()).is_none(),
                "duplicate result for {name}"
            );
        }
        assert!(
            matches!(out.status.code(), Some(1 | 2)),
            "expected failing batch: {doc}"
        );
        Self(rows)
    }

    fn expect(&self, name: &str, expected: &str) -> &Value {
        let row = self
            .0
            .get(name)
            .unwrap_or_else(|| panic!("missing {name}: {:?}", self.0));
        assert_eq!(row["status"], expected, "{row}");
        if expected == "Disproven" {
            assert!(row["replay"].is_object(), "{row}");
        } else {
            assert!(row["replay"].is_null(), "{row}");
        }
        row
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn initiation_preservation_and_exit_edges_are_separate_obligations() {
    let r = Run::check(
        r#"
        #[ensures(result == n)]
        fn inferred(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }
        #[loop_invariant(i <= n)]
        #[loop_invariant(i < n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn misses_empty(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }
        #[loop_invariant(i <= n)]
        #[loop_invariant(i != 1)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn not_inductive(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }
        #[loop_invariant(i <= n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn short_exit(n: u8) -> u8 {
            let mut i = 0;
            while i < n {
                if i == 2 { break; }
                i += 1;
            }
            i
        }
        #[requires(n <= 127)]
        #[loop_invariant(i <= n && total == 2 * i)]
        #[decreases(n - i)]
        #[ensures(result == 2 * n)]
        fn safe_double(n: u8) -> u8 {
            let mut i = 0;
            let mut total = 0;
            while i < n { total += 2; i += 1; }
            total
        }
        #[loop_invariant(i <= n && total == 2 * i)]
        #[decreases(n - i)]
        #[ensures(result == 2 * n)]
        fn late_overflow(n: u8) -> u8 {
            let mut i = 0;
            let mut total = 0;
            while i < n { total += 2; i += 1; }
            total
        }
        #[loop_invariant(i <= n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn early_return(n:u8) -> u8 {
            let mut i = 0;
            loop {
                if i == n { break; }
                if i == 19 { return i; }
                i += 1;
            }
            i
        }
    "#,
        10_000,
    );
    r.expect("inferred", "Proven");
    r.expect("safe_double", "Proven");
    let empty = r.expect("misses_empty", "Unknown");
    assert_eq!(empty["counterexample"]["n"], "0");
    assert!(empty["message"].as_str().unwrap().contains("initiation"));
    let preservation = r.expect("not_inductive", "Unknown");
    assert!(
        preservation["message"]
            .as_str()
            .unwrap()
            .contains("preservation")
    );
    let overflow = r.expect("late_overflow", "Disproven");
    assert_eq!(overflow["replay"]["outcome"], "panic");
    assert!(integer(overflow, "n") >= 128);
    for (name, limit) in [("short_exit", 2), ("early_return", 19)] {
        let row = r.expect(name, "Disproven");
        assert!(integer(row, "n") > limit);
        assert_eq!(row["replay"]["outcome"], "value");
    }
}

fn integer(row: &Value, param: &str) -> i128 {
    row["counterexample"][param]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn recursive_summaries_require_decrease_valid_calls_and_a_correct_base() {
    let r = Run::check(
        r#"
        #[decreases(n)] #[ensures(result == n)]
        fn countdown(n: u8) -> u8 {
            if n == 0 { 0 } else { countdown(n - 1) + 1 }
        }
        #[decreases(0)] #[ensures(result == n)]
        fn bad_measure(n: u8) -> u8 {
            if n == 0 { 0 } else { bad_measure(n - 1) + 1 }
        }
        #[decreases(n)] #[ensures(result == n)]
        fn bad_base(n: u8) -> u8 {
            if n == 0 { 1 } else { bad_base(n - 1) + 1 }
        }
        #[ensures(result == n)]
        fn relies(n: u8) -> u8 { bad_base(n) }

        #[requires(n > 0)] #[decreases(n)] #[ensures(result == n)]
        fn bad_call(n: u8) -> u8 {
            if n == 1 { 1 } else { bad_call(n - 2) + 2 }
        }
        #[ensures(result == n)]
        fn no_measure(n: u8) -> u8 {
            if n == 0 { 0 } else { no_measure(n - 1) + 1 }
        }
        #[decreases(n)] #[ensures(result == n)]
        fn left(n: u8) -> u8 { right(n) }
        #[decreases(n)] #[ensures(result == n)]
        fn right(n: u8) -> u8 { left(n) }
    "#,
        10_000,
    );
    r.expect("countdown", "Proven");
    let measure = r.expect("bad_measure", "Unknown");
    assert!(integer(measure, "n") > 0);
    let base = r.expect("bad_base", "Disproven");
    assert_eq!(integer(base, "n"), 0);
    let call = r.expect("bad_call", "Disproven");
    assert_eq!(integer(call, "n"), 2);
    assert_eq!(call["replay"]["outcome"], "panic");
    for name in ["relies", "no_measure", "left", "right"] {
        r.expect(name, "Blocked");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn stalled_paths_are_never_reported_as_verified_or_replayed_violations() {
    // If a backend attempts a replay for a nondecreasing loop, its process
    // must still be bounded. A timeout cannot demonstrate a Rust panic.
    let r = Run::check(
        r#"
        #[loop_invariant(i <= n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn stalls(n: u8) -> u8 {
            let mut i = 0;
            while i < n {
                if i == 3 { continue; }
                i += 1;
            }
            i
        }
        #[decreases(*x)] #[ensures(result == *x)]
        fn recurs(x: &u8) -> u8 {
            if *x == 0 { 0 } else { recurs(x) }
        }
    "#,
        1500,
    );
    let stalled = r.expect("stalls", "Unknown");
    assert!(integer(stalled, "n") > 3, "{stalled}");
    let recurs = r.expect("recurs", "Unknown");
    assert!(integer(recurs, "x") > 0, "{recurs}");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn integer_witnesses_retain_machine_boundaries() {
    let r = Run::check(
        r#"
        #[ensures(result > n)]
        fn overflow(n: u64) -> u64 { n + 1 }
        #[ensures(result == -n)]
        fn negate(n: i64) -> i64 { -n }
        #[requires(d != 0)]
        #[ensures(result == n / d)]
        fn divide(n: i64, d: i64) -> i64 { n / d }
        #[requires(d != 0)]
        #[ensures(result == n % d)]
        fn remainder(n: i64, d: i64) -> i64 { n % d }
        #[ensures(result > n)]
        fn pointer_overflow(n: usize) -> usize { n + 1 }
        #[ensures(result == -n)]
        fn pointer_negate(n: isize) -> isize { -n }
    "#,
        10_000,
    );
    for (name, value) in [
        ("overflow", u64::MAX as i128),
        ("negate", i64::MIN as i128),
        ("divide", i64::MIN as i128),
        ("remainder", i64::MIN as i128),
        ("pointer_overflow", usize::MAX as i128),
        ("pointer_negate", isize::MIN as i128),
    ] {
        let row = r.expect(name, "Disproven");
        assert_eq!(integer(row, "n"), value, "{row}");
        assert_eq!(row["replay"]["outcome"], "panic", "{row}");
        if matches!(name, "divide" | "remainder") {
            assert_eq!(integer(row, "d"), -1);
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn reborrows_frames_and_open_invariants_are_checked_at_calls() {
    let r = Run::check(
        r#"
        #[ensures(*dst == value)]
        fn put(dst: &mut u8, value: u8) { *dst = value; }

        #[ensures(pair.0 == x && pair.1 == old(pair.1))]
        fn put_left(pair: &mut (u8, u8), x: u8) { put(&mut pair.0, x) }

        #[ensures(pair.0 == old(pair.0))]
        fn stale(pair: &mut (u8, u8), x: u8) { put(&mut pair.0, x) }

        #[ensures(true)]
        fn opaque(dst: &mut u8) { *dst = 0; }

        #[ensures(*x == old(*x))]
        fn relies_opaque(x: &mut u8) { opaque(x) }

        #[ensures(*a == old(*a) && *b == 1)]
        fn redirect<'a>(mut a: &'a mut u8, b: &'a mut u8) { a = b; *a = 1; }

        #[ensures(*a == 1)]
        fn confused<'a>(mut a: &'a mut u8, b: &'a mut u8) { a = b; *a = 1; }

        #[requires(i < 2)]
        #[ensures((i == 0 && x[0] == 42 && x[1] == 0) || (i == 1 && x[0] == 0 && x[1] == 42))]
        fn captured(mut i: usize, x: &mut [u8; 2]) { let cur = &mut x[i]; i = 1 - i; *cur = 42; x[i] = 0; }

        #[derive(Verify)]
        #[invariant(self.low <= self.high)]
        struct Range { low: u8, high: u8 }
        impl Range {
            #[ensures(result + self.low == self.high)]
            fn width(&self) -> u8 { self.high - self.low }

            #[ensures(self.high == 0 && self.low == 0)]
            fn restore(&mut self) { self.high = 0; self.low = 0; }

            #[ensures(self.high == 0 && self.low == 0)]
            fn observe_open(&mut self) { self.high = 0; let _ = self.width(); self.low = 0; }
        }
    "#,
        10_000,
    );

    for name in [
        "put",
        "put_left",
        "opaque",
        "redirect",
        "captured",
        "Range::width",
        "Range::restore",
    ] {
        r.expect(name, "Proven");
    }
    for name in ["stale", "relies_opaque", "confused", "Range::observe_open"] {
        let row = r.expect(name, "Unknown");
        // Generated callee outputs and arbitrary poststates are not inputs.
        assert!(
            row["counterexample"]
                .as_object()
                .unwrap()
                .keys()
                .all(|s| !s.contains("post") && !s.contains("result")),
            "{row}"
        );
    }
    let open = r.expect("Range::observe_open", "Unknown");
    assert!(open["message"].as_str().unwrap().contains("invariant"));
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn signed_ranges_preserve_the_upper_bound_and_expose_break_edges() {
    let r = Run::check(
        r#"
        #[requires(lo <= hi)]
        #[loop_invariant(iter.end == hi)]
        #[loop_invariant(iter.start <= hi)]
        #[loop_invariant(iter.start == lo + count)]
        #[decreases(math_sub(hi, iter.start))]
        #[ensures(result == hi - lo)]
        fn range_count(lo: i8, hi: i8) -> u16 {
            let mut count = 0;
            for _ in lo..hi {
                count += 1;
            }
            count
        }

        #[requires(lo <= hi)]
        #[loop_invariant(iter.end == hi)]
        #[loop_invariant(iter.start <= hi)]
        #[loop_invariant(iter.start == lo + count)]
        #[decreases(math_sub(hi, iter.start))]
        #[ensures(result == hi - lo)]
        fn bad_range(lo: i8, hi: i8) -> u16 {
            let mut count = 0;
            for _ in lo..hi {
                count += 1;
                if count == 1 {break;}
            }
            count
        }
    "#,
        10_000,
    );

    r.expect("range_count", "Proven");
    let bad = r.expect("bad_range", "Disproven");
    assert!(integer(bad, "hi") - integer(bad, "lo") > 1);
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn loop_arguments_are_current_locals_and_old_names_are_snapshots() {
    let r = Run::check(
        r#"
        #[loop_invariant(n + consumed == old(n))]
        #[decreases(n)]
        #[ensures(result == n)]
        fn drain(mut n: u8) -> u8 {
            let mut consumed = 0;
            while n > 0 {
                consumed += 1;
                n -= 1;
            }
            consumed
        }

        #[loop_invariant(n + consumed == n)]
        #[decreases(n)]
        #[ensures(result == n)]
        fn stale(mut n: u8) -> u8 {
            let mut consumed = 0;
            while n > 0 {
                n -= 1;
                consumed += 1;
            }
            consumed
        }

        #[loop_invariant(i <= n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn ambiguous(n: u8) -> u8 {
            let i = n;
            let mut i = 0;
            while i < n { i += 1; }
            i
        }

        #[decreases(old(i))]
        #[ensures(result == n)]
        fn missing_at_entry(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }
    "#,
        10_000,
    );
    r.expect("drain", "Proven");
    let stale = r.expect("stale", "Unknown");
    assert!(stale["message"].as_str().unwrap().contains("preservation"));
    r.expect("ambiguous", "Unsupported");
    r.expect("missing_at_entry", "Unsupported");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn reject_unmodeled_loop_effects_and_invalid_termination_markers() {
    let r = Run::check(
        r#"
        #[decreases(*n)]
        #[ensures(*n == 0)]
        fn through_ref(n: &mut u8) {
            while *n > 0 { *n -= 1; }
        }

        #[loop_invariant(i <= n)]
        #[decreases(n - i)]
        #[ensures(result == n)]
        fn multiple_loops(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            while i > 0 { i -= 1; }
            i
        }

        #[decreases(n)] #[decreases(n + 1)]
        #[ensures(result == n)]
        fn ambiguous_measure(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }

        #[ensures(result == n)] #[decreases(n)]
        fn unused_measure(n: u8) -> u8 { n }

        #[loop_invariant(i)] #[decreases(n - i)]
        #[ensures(result == n)]
        fn invalid_invariant(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }

        #[loop_invariant(i <= n)] #[decreases(i < n)]
        #[ensures(result == n)]
        fn boolean_measure(n: u8) -> u8 {
            let mut i = 0;
            while i < n { i += 1; }
            i
        }
    "#,
        10_000,
    );
    // The loop writes directly through a stable mutable input. Its complete
    // referent is now arbitrary at the inductive header.
    r.expect("through_ref", "Proven");
    for name in [
        "multiple_loops",
        "ambiguous_measure",
        "unused_measure",
        "invalid_invariant",
        "boolean_measure",
    ] {
        r.expect(name, "Unsupported");
    }
}
