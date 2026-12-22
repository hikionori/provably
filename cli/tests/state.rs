//! Real state-transition proofs and broken twins. The two sample modules
//! are also compiled normally to exercise the marker macros.
use serde_json::Value;
use std::{fs, process::Command};

#[path = "../../samples/storage.rs"]
mod storage;
// The explicit matches exercise enum payloads and both control-flow arms.
#[allow(
    clippy::manual_unwrap_or_default,
    clippy::manual_unwrap_or,
    clippy::redundant_pattern_matching
)]
#[path = "../../samples/telemetry.rs"]
mod telemetry;

const STORAGE: &str = include_str!("../../samples/storage.rs");
const TELEMETRY: &str = include_str!("../../samples/telemetry.rs");

fn verify(src: &str, backend: &str, expected_success: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.rs");
    fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(&file)
        .args(["--backend", backend, "--format", "json", "--no-cache"])
        .output()
        .unwrap();
    let diagnostics = || {
        format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    assert_eq!(out.status.success(), expected_success, "{}", diagnostics());
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", diagnostics()))
}

fn row<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["function"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {r}"))
}

fn check_failure(r: &Value, name: &str, reason: &str) {
    let f = row(r, name);
    assert!(
        matches!(f["status"].as_str(), Some("Unknown" | "Disproven")),
        "{f}"
    );
    assert!(f["message"].as_str().unwrap().contains(reason), "{f}");
    assert!(f["counterexample"].is_object(), "{f}");
}

#[test]
fn compiled_storage_transitions_and_telemetry_boundaries() {
    use storage::*;
    use telemetry::*;
    let mut pool = Pool {
        primary: Storage::new(u64::MAX),
        spare: Storage::new(7),
    };
    reserve(&mut pool, u64::MAX);
    assert_eq!(pool.primary.remaining(), 0);
    pool.primary.release(u64::MAX);
    assert_eq!(pool.primary.remaining(), u64::MAX);
    pool.primary.reset();
    assert_eq!(pool.primary.remaining(), 0);
    assert_eq!(pool.spare.remaining(), 7);
    assert!(provision(0, false).is_none());
    assert_eq!(provision(100, true).unwrap().remaining(), 100);
    let mut frame = [0, 10, 20, 30];
    for x in 0..=255 {
        assert_eq!(channel_or_zero(Some(x)), x);
        assert_eq!(sample_or_zero(Event::Sample(x)), x as u16);
        assert_eq!(is_fault(three_bits(x)), x > 7);
        assert_eq!(three_bits(x).ok(), (x <= 7).then_some(x));
        for i in 0..4 {
            let before = frame;
            write_byte(&mut frame, i, x);
            for (j, prior) in before.into_iter().enumerate() {
                assert_eq!(read_byte(&frame, j), if i == j { x } else { prior });
            }
        }
        for y in 0..=255 {
            assert_eq!(in_range(&x, &y), x <= y);
            let mut pair = (x, y);
            reverse(&mut pair);
            assert_eq!(pair, (y, x));
            route(&mut pair.0, &mut pair.1, x < y, 3);
            assert_eq!(pair, if x < y { (3, x) } else { (y, 3) });
            assert_eq!(
                total(Reading {
                    low: Channel(x),
                    high: Channel(y)
                }),
                x as u16 + y as u16
            );
        }
    }
    assert_eq!(channel_or_zero(None), 0);
    assert_eq!(sample_or_zero(Event::Missing), 0);
    assert_eq!(sample_or_zero(Event::Error), 0);
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn all_data_examples_prove_with_z3() {
    for (src, n) in [(STORAGE, 7), (TELEMETRY, 10)] {
        let r = verify(src, "z3", true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), n);
        assert!(
            rows.iter()
                .all(|v| v["status"] == "Proven" && v["obligations"].as_u64().unwrap() > 0)
        );
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn storage_proofs_recheck_and_failed_frames_block_the_caller() {
    let r = verify(STORAGE, "antt", true);
    assert_eq!(r["results"].as_array().unwrap().len(), 7);
    assert_eq!(row(&r, "reserve")["status"], "Proven");
    let mutant = STORAGE.replace(
        "self.used += amount;",
        "self.used += amount; self.capacity = self.used;",
    );
    let r = verify(&mutant, "antt", false);
    check_failure(&r, "Storage::allocate", "ensures #2");
    assert_eq!(row(&r, "reserve")["status"], "Blocked");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn state_mutations_produce_candidates() {
    let src = TELEMETRY
        .replace("*destination = byte;", "*destination = 0;")
        .replace("frame[index]\n}", "frame[0]\n}")
        .replace("(pair.1, pair.0)", "(pair.1, pair.1)")
        .replace("if primary { a } else { b }", "if primary { b } else { a }")
        .replace("    *reading <= *limit\n", "    *reading < *limit\n")
        .replace("low.0 as u16 + reading.high.0", "low.0 as u16 + low.0")
        .replace("Event::Error => 0", "Event::Error => 256")
        .replace("if sample <= 7", "if sample <= 8")
        .replace("None => 0", "None => 1")
        .replace("Err(_) => true", "Err(_) => false");
    let r = verify(&src, "z3", false);
    for f in [
        "write_byte",
        "read_byte",
        "reverse",
        "route",
        "in_range",
        "total",
        "sample_or_zero",
        "three_bits",
        "channel_or_zero",
        "is_fault",
    ] {
        check_failure(&r, f, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn invariants_cover_nested_values_and_only_active_variants() {
    let r = verify(
        r#"
        #[derive(Verify)]
        #[invariant(self.used <= self.limit)]
        struct Bound { used:u8, limit:u8 }

        struct Outer { value:Bound }

        #[ensures(result.value.used == 3)]
        fn bad_struct()->Outer { Outer{value:Bound{used:3,limit:2}} }

        #[ensures(result.1 == 5)]
        fn bad_tuple()->(Bound,u8) { (Bound{used:4,limit:3},5) }

        #[ensures(result.len()==1)]
        fn bad_array()->[Bound;1] { [Bound{used:7,limit:6}] }

        #[ensures(result.is_some())]
        fn bad_option()->Option<Bound> { Some(Bound{used:9,limit:8}) }

        #[ensures(b.limit == 0)]
        fn bad_early(b:&mut Bound, stop:bool) {
            b.limit=0;
            if stop {return}
            b.used=0;
        }

        #[derive(Verify)]
        #[invariant(self.0 > 255)]
        struct Impossible(u8);

        #[ensures(input.is_none())]
        fn inactive(input:Option<Impossible>)->u8 { 0 }
        #[ensures(result.is_none())]
        fn empty()->Option<Impossible> { None }

        #[derive(Verify)]
        #[invariant(self.missing == 0)]
        struct Typo(u8);
        #[ensures(result.is_none())]
        fn malformed()->Option<Typo> { None }

        #[repr(u128)]
        enum Wide { Vacant=0, Stored(Bound)=u128::MAX }
        #[ensures(true)]
        fn vacant()->Wide { Wide::Vacant }
        #[ensures(true)]
        fn stored(x:u8)->Wide { Wide::Stored(Bound{used:x,limit:255}) }
        #[ensures(true)]
        fn invalid_stored(x:u8)->Wide { Wide::Stored(Bound{used:255,limit:x}) }
        #[ensures(result)]
        fn wide_tag(input:Wide)->bool {
            match input {
                Wide::Vacant=>true,
                Wide::Stored(b)=>b.used<=b.limit,
            }
        }
        #[ensures(result)]
        fn broken_wide_tag(input:Wide)->bool {
            match input {
                Wide::Vacant=>true,
                Wide::Stored(b)=>b.used<b.limit,
            }
        }
    "#,
        "z3",
        false,
    );
    for name in [
        "bad_struct",
        "bad_tuple",
        "bad_array",
        "bad_option",
        "bad_early",
    ] {
        check_failure(&r, name, "invariant");
    }
    check_failure(&r, "invalid_stored", "invariant");
    for name in ["inactive", "empty", "wide_tag", "vacant", "stored"] {
        assert_eq!(row(&r, name)["status"], "Proven", "{}", row(&r, name));
    }
    assert_eq!(row(&r, "malformed")["status"], "Unsupported");
    check_failure(&r, "broken_wide_tag", "ensures");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn invariant_arithmetic_depends_on_the_declaring_type() {
    let r = verify(
        r#"
        #[derive(Verify)]
        #[invariant(self.a - self.b == 0)]
        struct Unsigned { a:u8, b:u8 }

        #[ensures(result.a == 1)]
        fn with_signed_parameter(n:i8)->Unsigned {Unsigned{a:1,b:2}}

        struct Signed(i8);
        #[derive(Verify)]
        #[invariant(self.inner.0 - 2 == -3)]
        struct Nested { inner:Signed }

        #[ensures(result.inner.0 == -1)]
        fn nested()->Nested {Nested{inner:Signed(-1)}}
    "#,
        "z3",
        true,
    );
    let s = &row(&r, "with_signed_parameter")["specification"];
    assert_eq!(s["signed"], true);
    assert_eq!(s["types"]["Unsigned"]["signed"], false);
    assert_eq!(
        row(&r, "nested")["specification"]["types"]["Nested"]["signed"],
        true
    );
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn reject_escaping_references_and_interior_mutability() {
    let r = verify(
        r#"
        #[ensures(result == x)]
        fn escape(x:&u8)->&u8 {x}

        #[ensures(result == 0)]
        fn interior(x:&std::cell::Cell<u8>)->u8 {0}

        #[ensures(result == 0)]
        fn nested(x:&&u8)->u8 {0}

        #[ensures(result == 0)]
        fn raw(x:*mut u8)->u8 {0}
    "#,
        "z3",
        false,
    );
    for name in ["escape", "interior", "nested", "raw"] {
        assert_eq!(row(&r, name)["status"], "Unsupported", "{name}");
    }
}

// Exact library signatures are intentional: replacing &Vec with a slice
// would fail to exercise the Vec method and Index implementations.
#[allow(
    clippy::ptr_arg,
    clippy::borrowed_box,
    clippy::manual_slice_size_calculation
)]
#[path = "../../samples/collections.rs"]
mod collections;
const COLLECTIONS: &str = include_str!("../../samples/collections.rs");

#[test]
fn compiled_collection_observations() {
    use collections::*;
    assert_eq!(first(&[], 27), 27);
    assert_eq!(first(&[2], 4), 2);
    let mut v = vec![99];
    assert_eq!(second(&v), 0);
    v.push(255);
    assert_eq!(second(&v), 255);
    let text = String::from("∅");
    assert_eq!(utf8_bytes(&text), 3);
    assert!(!empty(&text));
    assert!(empty(""));
    assert_eq!(bytes(&[10, 20, 30]), 12);
    let numbers = [i16::MIN; 16];
    assert_eq!(prefix(&numbers, 15), i16::MIN);
    assert_eq!(value(None, 87), 87);
    assert_eq!(value(Some(2), 87), 2);
    assert!(failed(Err(-1)));
    assert!(!failed(Ok(0)));
    let mut x = Box::new(253);
    twice(&mut x);
    assert_eq!(boxed(&x), 255);
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn collection_proofs_use_real_backends() {
    for backend in ["z3", "antt"] {
        let r = verify(COLLECTIONS, backend, true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), 11);
        assert!(rows.iter().all(|v| v["status"] == "Proven"));
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn antt_rechecks_symbolic_array_reads_and_writes() {
    let r = verify(TELEMETRY, "antt", true);
    for f in ["read_byte", "write_byte"] {
        assert_eq!(row(&r, f)["status"], "Proven");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn sequences_do_not_imply_a_small_length_or_make_empty_reads_safe() {
    let r = verify(
        r#"
        #[ensures(result <= 16)] fn wrong_limit(xs:&[u8])->usize { xs.len() }
        #[ensures(result == xs.get(0).unwrap_or(0))]
        fn missing_check(xs:&[u8])->u8 { xs[0] }

        #[requires(i < xs.len())]
        #[ensures(result <= 255)]
        fn unrepresented(xs:&Vec<u8>,i:usize)->u8 { xs[i] }

        #[ensures(result == xs[0])]
        fn partial_spec(xs:&[u8])->u8 { 0 }

        #[requires(xs.len()==0)]
        #[ensures(result == xs.get(0).unwrap_or(7))]
        fn empty_fallback(xs:&[u8])->u8 { 7 }

        #[requires(xs.len() > isize::MAX / 4)]
        #[ensures(result == 1)]
        fn impossible_allocation(xs:&[u32])->u8 { 0 }
    "#,
        "z3",
        false,
    );
    check_failure(&r, "wrong_limit", "ensures");
    check_failure(&r, "missing_check", "index out of bounds");
    check_failure(&r, "unrepresented", "modeled sequence prefix");
    check_failure(&r, "partial_spec", "definedness");
    assert_eq!(row(&r, "partial_spec")["counterexample"]["xs.len"], "0");
    assert_eq!(row(&r, "empty_fallback")["status"], "Proven");
    assert_eq!(row(&r, "impossible_allocation")["status"], "Blocked");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn borrowed_box_mutations_are_visible_to_lenders() {
    let mutant = COLLECTIONS.replace("*nested += 1;", "*nested = 1;");
    let r = verify(&mutant, "z3", false);
    check_failure(&r, "bump", "ensures #1");
    assert_eq!(row(&r, "twice")["status"], "Blocked");
    let r = verify(
        r#"
        #[ensures(result == **x)]
        fn explicit(x:&Box<i8>)->i8 { *std::ops::Deref::deref(x) }

        #[ensures(**x == value)]
        fn set(x:&mut Box<i8>, value:i8) { *std::ops::DerefMut::deref_mut(x)=value; }

        #[ensures(result == **x)]
        fn direct(x:&Box<i8>)->i8 { **x }

        #[ensures(result == 0)]
        fn owned(x:Box<u8>)->u8 { 0 }

        #[ensures(result == 0)]
        fn nested(x:&Box<Box<u8>>)->u8 { 0 }
    "#,
        "z3",
        false,
    );
    for name in ["explicit", "set", "owned"] {
        assert_eq!(row(&r, name)["status"], "Proven", "{name}");
    }
    for name in ["direct", "nested"] {
        assert_ne!(row(&r, name)["status"], "Proven", "{name}");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn read_only_collection_faults_have_models() {
    let src = COLLECTIONS
        .replace("data[0]", "fallback")
        .replace("data[index]", "data[0]")
        .replace("samples.len() * 4\n", "samples.len() * 2\n")
        .replace("data[1]", "data[0]")
        .replace("    name.len()\n", "    0\n")
        .replace("    text.is_empty()\n", "    !text.is_empty()\n")
        .replace("sample.unwrap_or(fallback)", "sample.unwrap_or(0)")
        .replace("!response.is_ok()", "response.is_ok()")
        .replace("*x.as_ref()", "1");
    let r = verify(&src, "z3", false);
    for name in [
        "first",
        "prefix",
        "bytes",
        "second",
        "utf8_bytes",
        "empty",
        "value",
        "failed",
        "boxed",
    ] {
        check_failure(&r, name, "ensures");
    }
}

#[path = "../../samples/maps.rs"]
mod maps;
const MAPS: &str = include_str!("../../samples/maps.rs");

#[test]
fn compiled_observations_cover_every_boolean_domain() {
    use std::collections::{HashMap, HashSet};
    for mask in 0..4 {
        let keys: HashSet<bool> = [false, true]
            .into_iter()
            .filter(|&k| mask & (1 << (k as u8)) != 0)
            .collect();
        let flags: HashMap<bool, bool> = keys.iter().map(|&k| (k, !k)).collect();
        let prices: HashMap<bool, u16> = keys
            .iter()
            .map(|&k| (k, if k { u16::MAX } else { 0 }))
            .collect();
        assert_eq!(maps::count(&keys), keys.len());
        for key in [false, true] {
            assert_eq!(maps::other(&keys, key), keys.contains(&!key));
            if keys.contains(&key) {
                assert_eq!(maps::require_flag(&flags, key), !key);
            }
            assert_eq!(
                maps::lookup(&prices, key, 123),
                prices.get(&key).copied().unwrap_or(123)
            );
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn exact_map_domain_and_index_guards() {
    for backend in ["z3", "antt"] {
        let r = verify(MAPS, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 4);
    }
    let r = verify(
        &MAPS
            .replace("#[requires(enabled.contains_key(key))]", "")
            .replace("prices[&premium]", "default")
            .replace("flags.contains(&!key)", "flags.contains(&key)")
            .replace("    flags.len()", "    0"),
        "z3",
        false,
    );
    check_failure(&r, "require_flag", "map key absent");
    for f in ["lookup", "count", "other"] {
        check_failure(&r, f, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn map_model_rejects_custom_hashers_other_keys_and_insertions() {
    let r = verify(
        r#"
    #[ensures(result <= 2)]
    fn custom(m:&std::collections::HashMap<bool,u8,std::hash::BuildHasherDefault<std::hash::DefaultHasher>>)->usize {m.len()}
    #[ensures(result <= 2)]
    fn other_keys(m:&std::collections::HashSet<u8>)->usize {m.len()}
    #[ensures(result <= 2)]
    fn mutable(m:&mut std::collections::HashMap<bool,u8>)->usize {m.len()}
    #[ensures(result <= 2)]
    fn insert(m:&mut std::collections::HashMap<bool,u8>,key:bool)->usize {m.insert(key,1);m.len()}
    #[ensures(result==m.get(0).unwrap_or(1))]
    fn bad_spec(m:&std::collections::HashMap<bool,u8>)->u8{0}
    "#,
        "z3",
        false,
    );
    assert_eq!(row(&r, "mutable")["status"], "Proven");
    for name in ["custom", "other_keys", "insert", "bad_spec"] {
        assert_ne!(row(&r, name)["status"], "Proven", "{name}");
    }
}

#[allow(clippy::ptr_arg)]
#[path = "../../samples/vector.rs"]
mod vector;
const VECTOR: &str = include_str!("../../samples/vector.rs");

#[test]
fn vector_updates_preserve_the_unmodeled_tail_in_rust() {
    for n in [2, 15, 16, 17, 255] {
        for i in 0..n.min(16) {
            let mut data: Vec<_> = (0..n as u8).collect();
            let mut expected = data.clone();
            let old = vector::replace(&mut data, i, 255);
            assert_eq!(old, expected[i]);
            expected[i] = 255;
            assert_eq!(data, expected);
            assert_eq!(vector::clear_head(&mut data), expected[0]);
            assert_eq!(vector::write_second(&mut data, 42), 0);
            assert_eq!(data[1], 42);
            assert_eq!(&data[2..], &expected[2..]);
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn vector_loans_and_modular_frames() {
    for backend in ["z3", "antt"] {
        let r = verify(VECTOR, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 3);
    }
    let r = verify(
        &VECTOR
            .replace("*slot = value;", "*slot = previous;")
            .replace("*selected = byte;", "*selected = 0;"),
        "z3",
        false,
    );
    check_failure(&r, "replace", "ensures");
    check_failure(&r, "write_second", "ensures");
    assert_eq!(row(&r, "clear_head")["status"], "Blocked");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn vector_writes_check_length_and_representation_and_require_explicit_frames() {
    let r = verify(
        r#"
    #[ensures(data.len() == old(data.len()))]
    fn empty(data:&mut Vec<bool>) { data[0]=true; }

    #[requires(i < data.len())]
    #[ensures(data.len() == old(data.len()))]
    fn unrepresented(data:&mut Vec<bool>,i:usize) { data[i]=true; }

    #[requires(data.len() > 0)]
    #[ensures(data.get(0).unwrap_or(false))]
    fn brief(data:&mut Vec<bool>) { data[0]=true; }

    #[requires(data.len() > 0)]
    #[ensures(data.len() == old(data.len()))]
    fn undocumented(data:&mut Vec<bool>) { brief(data); }

    #[ensures(data.len()==old(data.len())+1)]
    fn resize(data:&mut Vec<u8>,x:u8){ data.push(x); }
    "#,
        "z3",
        false,
    );
    check_failure(&r, "empty", "index out of bounds");
    check_failure(&r, "unrepresented", "modeled sequence prefix");
    assert_eq!(row(&r, "brief")["status"], "Proven");
    check_failure(&r, "undocumented", "ensures");
    assert_ne!(row(&r, "resize")["status"], "Proven");
}

#[path = "../../samples/fallible.rs"]
mod fallible;
const FALLIBLE: &str = include_str!("../../samples/fallible.rs");

#[test]
fn compiled_unwrap_boundaries() {
    assert_eq!(fallible::present(Some(u16::MAX)), u16::MAX);
    assert!(fallible::accepted(Ok(true)));
    assert!(!fallible::accepted(Ok(false)));
    assert_eq!(fallible::read_or_zero(Err(u8::MAX)), 0);
    for i in i8::MIN..=i8::MAX {
        assert_eq!(fallible::read_or_zero(Ok(i)), i);
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn unwrap_requires_the_success_variant_on_every_path() {
    for backend in ["z3", "antt"] {
        let r = verify(FALLIBLE, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 3);
    }
    let src = FALLIBLE
        .replace("value.is_some()", "value.is_none()")
        .replace("reply.is_ok()", "reply.is_err()")
        .replace("input.is_err()", "input.is_ok()");
    let r = verify(&src, "z3", false);
    for f in ["present", "accepted", "read_or_zero"] {
        check_failure(&r, f, "unwrap on None or Err");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn unwrap_checks_known_absence_and_rejects_unsupported_payloads() {
    let r = verify(
        r#"
    #[ensures(result == x)]
    fn absent(x:u8) -> u8 { let v:Option<u8>=None; v.unwrap() }
    #[ensures(result)]
    fn error(x:i8) -> bool { let v:Result<bool,i8>=Err(x); v.unwrap() }
    #[requires(x.is_some())]
    #[ensures(result == 1)]
    fn pairs(x: Option<(u8,u8)>)->u8 { x.unwrap().0 }
    #[requires(x.is_ok())]
    #[ensures(result == 1)]
    fn custom(x: Result<u8,(u8,u8)>)->u8 { x.unwrap() }
    "#,
        "z3",
        false,
    );
    for f in ["absent", "error"] {
        check_failure(&r, f, "unwrap on None or Err");
    }
    for f in ["pairs", "custom"] {
        assert_ne!(row(&r, f)["status"], "Proven");
    }
}

#[allow(clippy::manual_swap)]
#[path = "../../samples/slices.rs"]
mod slices;
const SLICES: &str = include_str!("../../samples/slices.rs");

#[test]
fn compiled_slice_transitions_check_the_full_small_domain() {
    for x in 0..=u8::MAX {
        if x < 255 {
            let mut data = [x];
            slices::increment(&mut data);
            assert_eq!(data, [x + 1]);
        }
        for y in 0..=u8::MAX {
            let mut data = [x, y, 17];
            slices::swap_head(&mut data);
            assert_eq!(data, [y, x, 17]);
            let i = usize::from(x % 3);
            let mut expected = data;
            expected[i] = y;
            assert_eq!(slices::replace(&mut data, i, y), [y, x, 17][i]);
            assert_eq!(data, expected);
        }
    }
    let mut wide = [i16::MIN, 0];
    slices::reborrow(&mut wide, i16::MAX);
    assert_eq!(wide, [i16::MIN, i16::MAX]);
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn checked_slice_writes_and_borrowed_elements() {
    for backend in ["z3", "antt"] {
        let r = verify(SLICES, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 4);
    }
    let r = verify(
        &SLICES
            .replace("bytes[i] = value;", "bytes[i] = 0;")
            .replace("bytes[1] = first;", "bytes[1] = bytes[0];")
            .replace("bytes[0] += 1;", "bytes[0] += 2;")
            .replace("*nested = n;", "*nested = 0;"),
        "z3",
        false,
    );
    for f in ["replace", "swap_head", "reborrow"] {
        check_failure(&r, f, "ensures");
    }
    check_failure(&r, "increment", "AddWithOverflow");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn slice_writes_require_valid_loans_and_defined_metadata() {
    let r = verify(
        r#"
    #[ensures(a.len()==old(a.len()))]
    fn empty(a:&mut [u8]){a[0]=1;}
    #[requires(i < a.len())]
    #[ensures(a.len()==old(a.len()))]
    fn unknown_index(a:&mut [u8],i:usize){a[i]=1;}
    #[requires(i < a.len())]
    #[ensures(a.len()==old(a.len()))]
    fn borrowed(a:&mut [u8],i:usize){let p=&mut a[i];*p=42;}
    #[requires(a.len()>0)]
    #[ensures(a.get(0).unwrap_or(false))]
    fn explicit(a:&mut [bool]){*std::ops::IndexMut::index_mut(a,0)=true;}
    #[ensures(result==a.len())]
    fn handwritten(a:&mut [u8])->usize{let p=&raw const *a;p.len()}
    #[ensures(a.len()==old(a.len()))]
    fn repeated(a:&mut [u8]){let mut i=0; while i<a.len(){a[i]=0;i+=1;}}
    "#,
        "z3",
        false,
    );
    check_failure(&r, "empty", "index out of bounds");
    for f in ["unknown_index", "borrowed"] {
        check_failure(&r, f, "modeled sequence prefix");
    }
    assert_eq!(row(&r, "explicit")["status"], "Proven");
    for f in ["handwritten", "repeated"] {
        assert_eq!(row(&r, f)["status"], "Unsupported");
    }
}

// Passing by value is exactly the case under test for moves and drop glue.
#[allow(clippy::boxed_local, clippy::needless_pass_by_value)]
#[path = "../../samples/owners.rs"]
mod owners;
const OWNERS: &str = include_str!("../../samples/owners.rs");

#[test]
fn compiled_owner_branches_and_utf8_drop() {
    assert_eq!(owners::sample_count(Vec::new()), 0);
    assert_eq!(owners::sample_count(vec![i8::MIN; i8::MAX as usize]), 127);
    assert_eq!(owners::message_bytes(String::from("∅")), 3);
    for x in 0..=u8::MAX {
        assert_eq!(owners::moved_twice(Box::new(x)), x);
        assert_eq!(owners::choose(Box::new(x), Box::new(!x), true), x);
        assert_eq!(owners::choose(Box::new(x), Box::new(!x), false), !x);
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn owner_moves_retirement_and_call_dependencies() {
    for backend in ["z3", "antt"] {
        let r = verify(OWNERS, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 6);
    }
    let r = verify(
        &OWNERS
            .replace("*x.as_ref()", "0")
            .replace("    samples.len()", "    0")
            .replace("let bytes = message.len();", "let bytes = 0;")
            .replace(
                "if use_left { left } else { right }",
                "if use_left { right } else { left }",
            ),
        "z3",
        false,
    );
    for f in ["take", "sample_count", "message_bytes", "choose"] {
        check_failure(&r, f, "ensures");
    }
    assert_eq!(row(&r, "moved_twice")["status"], "Blocked");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn reject_custom_destructors_and_nested_owners() {
    let r = verify(
        r#"
    struct Ticket(u8);
    impl Drop for Ticket {
        #[ensures(true)]
        fn drop(&mut self) {assert!(self.0 > 0);}
    }
    #[ensures(result==0)]
    fn user(t:Ticket)->u8{0}
    #[ensures(result==0)]
    fn nested(t:Box<Ticket>)->u8{0}
    #[ensures(result==0)]
    fn embedded(t:(Vec<u8>,u8))->u8{0}
    #[ensures(result==0)]
    fn complex(t:Vec<Box<u8>>)->u8{0}
    #[ensures(result==0)]
    fn explicit(t:Ticket)->u8{drop(t);0}
    #[ensures(result==0)]
    fn projected(dest:&mut Box<u8>,src:Box<u8>)->u8{*dest=src;0}
    "#,
        "z3",
        false,
    );
    for name in [
        "user",
        "nested",
        "embedded",
        "complex",
        "explicit",
        "projected",
    ] {
        assert_ne!(row(&r, name)["status"], "Proven", "{name}");
    }
}

#[path = "state/logic.rs"]
mod logic;

#[path = "state/update.rs"]
mod update;

#[path = "state/products.rs"]
mod products;

#[path = "state/order.rs"]
mod order;
