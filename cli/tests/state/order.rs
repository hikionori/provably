//! Half-open order observations, both sides of the prefix boundary and
//! a differential check against the standard library on all signed byte pairs.
use super::{check_failure, row, verify};

#[allow(clippy::ptr_arg, clippy::manual_swap)]
#[path = "../../../samples/ordering.rs"]
mod sample;
const ORDER: &str = include_str!("../../../samples/ordering.rs");
const BACKENDS: [&str; 2] = ["z3", "antt"];

#[test]
fn compiled_ordering_matches_rust() {
    use sample::*;
    assert!(nondecreasing(&[]));
    assert!(nondecreasing(&[i16::MIN]));
    assert!(unanimous(&vec![]));
    for first in [false, true] {
        assert!(unanimous(&vec![first]));
        for second in [false, true] {
            assert_eq!(unanimous(&vec![first, second]), first == second);
        }
    }
    for x in i8::MIN..=i8::MAX {
        for y in i8::MIN..=i8::MAX {
            let mut expected = [x, y];
            expected.sort();
            assert_eq!(ordered_pair(x, y), expected);
            let samples = [i16::from(x), i16::from(y)];
            assert_eq!(nondecreasing(&samples), samples.is_sorted());
            let readings = [x as u16, y as u16, u16::MAX];
            assert_eq!(rising(&readings), readings.windows(2).all(|p| p[0] < p[1]));
            let mut packet = vec![42, x, y, -55];
            assert_eq!(valid_bounds(&packet), packet[1..3].is_sorted());
            assert_eq!(touches_bound(&packet, 42), packet[1..3].contains(&42));
            assert_eq!(single_point(&packet), x == y);
            assert_eq!(increasing_bounds(&packet), x < y);
            normalize_bounds(&mut packet);
            assert_eq!(packet, [42, expected[0], expected[1], -55]);
        }
    }
    let mut long = vec![0; 1024];
    long[14] = 1;
    for i in 0..15 {
        assert_eq!(ordered_window(&long, i), long[i..i + 2].is_sorted());
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn fixed_whole_and_dynamic_windows() {
    for backend in BACKENDS {
        let r = verify(ORDER, backend, true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), 10);
        assert!(rows.iter().all(|f| f["status"] == "Proven"));
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn order_mutations_and_repeated_entries() {
    let broken = ORDER
        .replace("if x <= y", "if x >= y")
        .replace("readings[1] < readings[2]", "readings[1] <= readings[2]")
        .replace("samples[0] <=", "samples[0] <")
        .replace("flags[0] ==", "flags[0] !=")
        .replace("packet[1] <=", "packet[0] <=")
        .replace("x == packet[1] || x == packet[2]", "x == packet[1]")
        .replace("packet[1] == packet[2]", "packet[1] != packet[2]")
        .replace("packet[1] < packet[2]", "packet[1] <= packet[2]")
        .replace("packet[2] = prior;", "packet[2] = packet[1];")
        .replace("packet[i] <= packet[i + 1]", "packet[i] <= packet[i]");
    for backend in BACKENDS {
        let r = verify(&broken, backend, false);
        for name in [
            "ordered_pair",
            "rising",
            "nondecreasing",
            "unanimous",
            "valid_bounds",
            "touches_bound",
            "single_point",
            "increasing_bounds",
            "ordered_window",
        ] {
            check_failure(&r, name, "ensures");
        }
        // Writing the lower bound twice preserves order but loses a value.
        check_failure(&r, "normalize_bounds", "ensures #2");
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn exterior_values_and_padding_are_inactive() {
    let src = r#"
    #[ensures(xs.is_sorted() && xs.is_strictly_sorted() && xs.all_equal() && !xs.contains(0))]
    fn zero(xs:&[i8;0]){}
    #[requires(xs.len() > 16 && xs[0] > xs[1])]
    #[ensures(xs.is_strictly_sorted() && xs.all_equal() && !xs.contains(old(xs[1])))]
    fn truncate(xs:&mut Vec<u8>){xs.truncate(1);}
    #[requires(xs.len() > 16)]
    #[ensures(xs.is_sorted() && xs.is_strictly_sorted() && xs.all_equal() && !xs.contains(0))]
    fn clear(xs:&mut Vec<i8>){xs.clear();}
    #[requires(i <= 16 && i <= xs.len())]
    #[ensures(xs.range_is_sorted(i,i))]
    #[ensures(!xs.range_contains(i,i,0))]
    fn empty(xs:&[u8],i:usize){}
    #[requires(i < 16 && i < xs.len())]
    #[ensures(xs.range_contains(i, i + 1, result))]
    #[ensures(xs.range_is_strictly_sorted(i, i + 1))]
    fn singleton(xs:&[u8],i:usize)->u8{xs[i]}
    #[requires(a.len()>16 && a[13]==9 && a[14]==2 && a[15]==2)]
    #[ensures(a.range_all_equal(14,16) && !a.range_contains(14,16,9))]
    #[ensures(!a.range_is_strictly_sorted(14,16))]
    fn last_pair(a:&[i8]){}
    #[requires(a[19] < a[20])]
    #[ensures(a.range_is_strictly_sorted(19,21))]
    fn beyond_prefix(a:&[i8;32]){}
    "#;
    for backend in BACKENDS {
        let r = verify(src, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 7);
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn undefined_windows_need_independent_guards() {
    let src = r#"
    #[requires(xs.len() == 17)]
    #[ensures(xs.is_sorted() || !xs.is_sorted())]
    fn unknown_tail(xs:&[u8]){}
    #[requires(xs.len() == 17)]
    #[ensures(xs.range_is_sorted(16,17))]
    fn beyond_prefix(xs:&Vec<i8>){}
    #[requires(xs.len() == 17)]
    #[ensures(!xs.range_contains(17,17,3))]
    fn empty_too_far(xs:&[u8]){}
    #[requires(xs.len() == 1)]
    #[ensures(xs.range_all_equal(1,2))]
    fn absent(xs:&[bool]){}
    #[ensures(xs.range_is_strictly_sorted(2,1))]
    fn reversed(xs:&[i8;2]){}
    #[requires(start < 0)]
    #[ensures(xs.range_is_sorted(start,0))]
    fn negative(xs:&[i8;1],start:i16){}
    #[requires(xs.is_sorted())]
    #[ensures(true)]
    fn unchecked_pre(xs:&[i8]){}
    "#;
    for backend in BACKENDS {
        let r = verify(src, backend, false);
        for f in [
            "unknown_tail",
            "beyond_prefix",
            "empty_too_far",
            "absent",
            "reversed",
            "negative",
            "unchecked_pre",
        ] {
            check_failure(&r, f, "definedness");
        }
        // A model boundary cannot establish a Rust panic or wrong result.
        for f in ["unknown_tail", "beyond_prefix", "empty_too_far"] {
            assert_eq!(row(&r, f)["status"], "Unknown", "{}", row(&r, f));
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn invalid_observations_cannot_be_vacuously_true() {
    let src = r#"
    #[ensures(a.is_sorted())] fn unordered(a:&[bool;0]){}
    #[ensures(a.range_all_equal(0,0))] fn product(a:&[(u8,u8);1]){}
    #[ensures(a.range_is_sorted(0,true))] fn bad_index(a:&[u8;1]){}
    #[ensures(a.range_contains(0,0,true))] fn bad_item(a:&[u8;1]){}
    #[ensures(a.range_is_sorted(0))] fn missing_end(a:&[u8;1]){}
    #[ensures(a.is_strictly_sorted(0,0))] fn too_many(a:&[u8;1]){}
    #[ensures(a.range_all_equal(0,0))] fn text(a:&str){}
    "#;
    for backend in BACKENDS {
        let r = verify(src, backend, false);
        for f in [
            "unordered",
            "product",
            "bad_index",
            "bad_item",
            "missing_end",
            "too_many",
            "text",
        ] {
            assert_eq!(row(&r, f)["status"], "Unsupported", "{}", row(&r, f));
        }
    }
}
