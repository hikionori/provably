//! Whole-collection observations, conditional definedness and broken twins.
use super::{check_failure, row, verify};
use std::collections::{HashMap, HashSet};

#[path = "../../../samples/logical.rs"]
mod logical;
const LOGICAL: &str = include_str!("../../../samples/logical.rs");

#[test]
fn compiled_observations_cover_boolean_domains_and_byte_pairs() {
    use logical::*;
    for a in 0..4 {
        let pair = |bits: u8| [bits & 1 != 0, bits & 2 != 0];
        let domain = |bits: u8| {
            [false, true]
                .into_iter()
                .filter(|x| pair(bits)[*x as usize])
                .collect::<HashSet<_>>()
        };
        for b in 0..4 {
            assert_eq!(same_pair(&pair(a), &pair(b)), a == b);
            let (left, right) = (domain(a), domain(b));
            if left.is_subset(&right) {
                assert!(ordered(&left, &right));
            }
            if left.is_disjoint(&right) {
                for k in [false, true] {
                    assert!(!both(&left, &right, k));
                }
            }
        }
    }
    let prices = HashMap::from([(false, u16::MAX), (true, u16::MAX - 1)]);
    assert_eq!(bundle(&prices), 2 * u16::MAX as u32 - 1);
    for k in [false, true] {
        assert_eq!(quote(&prices, k), prices[&k]);
    }
    assert_eq!(short_sum(&[]), 0);
    for a in 0..=u8::MAX {
        assert_eq!(short_sum(&[a]), a as u16);
        for b in 0..=u8::MAX {
            let pair = [a, b];
            assert_eq!(either(&pair, 127), pair.contains(&127));
            assert_eq!(short_sum(&pair), a as u16 + b as u16);
            let signed = [a as i8, b as i8, -1];
            assert_eq!(
                sum_triplet(signed),
                signed.iter().map(|x| *x as i16).sum::<i16>()
            );
            let mut input = [a, b, 1, 255];
            let i = usize::from(b % 4);
            let old = input;
            assert_eq!(replace_byte(&mut input, i, 41), old[i]);
            assert_eq!(input[i], 41);
        }
    }
    let mut data = [2u8; 255];
    for i in 0..16 {
        let old = data;
        write_after_prefix(&mut data, i, i as u8);
        assert_eq!(&data[..i], &old[..i]);
        assert_eq!(at_or(&data, i, 64), i as u8);
    }
    assert_eq!(at_or(&data, usize::MAX, 64), 64);
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn all_observations_hold_on_both_backends() {
    for backend in ["z3", "antt"] {
        let r = verify(LOGICAL, backend, true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), 11);
        assert!(rows.iter().all(|item| item["status"] == "Proven"));
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn broken_observations_expose_wrong_answers_or_frames() {
    let src = LOGICAL
        .replace("a[1] as i16", "0")
        .replace("a[0] == x || a[1] == x", "a[0] == x")
        .replace("a[1] == b[1]", "a[1] == b[0]")
        .replace("a[i] = value;", "a[0] = value;")
        .replace("data[1] as u16", "data[0] as u16")
        .replace("{ default }", "{ 0 }")
        .replace(
            "    data[i] = value;",
            "    if i > 0 {data[0]=0;} data[i] = value;",
        )
        .replace("small.len() <= large.len()", "small.len() < large.len()")
        .replace(
            "left.contains(&key) && right.contains(&key)",
            "left.contains(&key) || right.contains(&key)",
        )
        .replace("    prices[&key]", "    0")
        .replace("prices[&premium] as u32", "prices[&standard] as u32");
    let r = verify(&src, "z3", false);
    for f in [
        "sum_triplet",
        "either",
        "same_pair",
        "replace_byte",
        "short_sum",
        "at_or",
        "ordered",
        "both",
        "quote",
        "bundle",
    ] {
        check_failure(&r, f, "ensures");
    }
    check_failure(&r, "write_after_prefix", "ensures #2");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn missing_tail_and_absent_cells_require_definedness() {
    let r = verify(
        r#"
    #[requires(xs.len()==17)]
    #[ensures(xs.sum() == xs.sum())]
    fn unsound_sum(xs:&[u8]) {}
    #[requires(xs.len()==17)]
    #[ensures(xs.contains(2) || !xs.contains(2))]
    fn short_contains(xs:&Vec<u8>){}
    #[ensures(xs.ext_eq(xs))]
    fn equality(xs:&[bool]){}
    #[requires(xs.len() == 17)]
    #[ensures(xs.prefix_eq(xs,17))]
    fn prefix(xs:&[u8]){}
    #[requires(xs.len() > 16 && i==16)]
    #[ensures(xs.get(i).unwrap_or(1) <= 255)]
    fn fallback(xs:&[u8],i:usize){}
    #[requires(i<0)]
    #[ensures(xs[i] <= 255)]
    fn negative(xs:&[u8;4],i:i16){}
    #[requires(!xs.contains_key(k))]
    #[ensures(xs[k] <= 255)]
    fn missing(xs:&std::collections::HashMap<bool,u8>,k:bool){}
    #[requires(m.is_empty())]
    #[ensures(m.get(k).unwrap() <= 255)]
    fn required(m:&std::collections::HashMap<bool,u8>,k:bool){}
    #[requires(xs[i] == 2)]
    #[ensures(result == 2)]
    fn circular(xs:&[u8],i:usize)->u8{2}
    "#,
        "z3",
        false,
    );
    for f in [
        "unsound_sum",
        "short_contains",
        "equality",
        "prefix",
        "fallback",
        "negative",
        "missing",
        "required",
        "circular",
    ] {
        check_failure(&r, f, "definedness");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn extensional_equality_ignores_padding_but_observes_present_data() {
    let r = verify(
        r#"
    #[requires(a.is_empty() && b.is_empty())]
    #[ensures(a.ext_eq(b) && !a.contains(0) && a.sum()==0)]
    fn empty(a:&[i8],b:&Vec<i8>){}
    #[ensures(a.sum()==0 && !a.contains(0) && a.get(i).unwrap_or(12)==12)]
    fn zero(a:&[i8;0],i:i8){}
    #[requires(a.len()==1 && b.len()==1 && a[0] == b[0])]
    #[ensures(a.ext_eq(b))]
    fn single(a:&[i8],b:&[i8;1]){}
    #[requires(a.len()==1 && b.len()==1)]
    #[ensures(a.ext_eq(b))]
    fn different(a:&[i8],b:&[i8;1]){}
    #[requires(a.is_empty() && b.is_empty())]
    #[ensures(a.ext_eq(b) && a.same_keys(b) && !a.contains_value(0) && a.sum_values()==0)]
    fn empty_map(a:&std::collections::HashMap<bool,i8>,b:&std::collections::HashMap<bool,i8>){}
    #[requires(a.same_keys(b) && a.len()==1)]
    #[ensures(a.ext_eq(b))]
    fn different_map(a:&std::collections::HashMap<bool,i8>,b:&std::collections::HashMap<bool,i8>){}
    #[requires(a.is_subset(b) && b.is_subset(a))]
    #[ensures(a.ext_eq(b))]
    fn same_set(a:&std::collections::HashSet<bool>,b:&std::collections::HashSet<bool>){}
    #[requires(xs.len()>=16)]
    #[ensures(xs.prefix_eq(xs,16) && xs[15]==xs.get(15).unwrap())]
    fn large(xs:&[u8]){}
    #[requires(xs.len()<=16 && i>=xs.len())]
    #[ensures(xs.get(i).unwrap_or(9)==9)]
    fn absent(xs:&[u8],i:usize){}
    #[ensures(xs.get(i).is_none() || xs.get(i).unwrap()==xs[i])]
    fn guarded(xs:&[u8;4],i:i8){}
    "#,
        "z3",
        false,
    );
    for f in [
        "empty",
        "zero",
        "single",
        "empty_map",
        "same_set",
        "large",
        "absent",
        "guarded",
    ] {
        assert_eq!(row(&r, f)["status"], "Proven", "{}", row(&r, f));
    }
    for f in ["different", "different_map"] {
        check_failure(&r, f, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn unsupported_collection_sorts_do_not_become_tautologies() {
    let r = verify(
        r#"
    #[ensures(a.sum() >= 0)] fn bool_sum(a:&[bool;3]){}
    #[ensures(a.ext_eq(b))] fn wrong_elements(a:&[i8;3],b:&[u8;3]){}
    #[ensures(a.contains(true))] fn wrong_member(a:&[u8;0]){}
    #[ensures(a.ext_eq(a))] fn text(a:&str){}
    #[ensures(a[false]==0)] fn bool_index(a:&[u8;4]){}
    #[ensures(a[0]==0)] fn numeric_key(a:&std::collections::HashMap<bool,u8>){}
    #[ensures(a.sum_values()==0)] fn flags(a:&std::collections::HashMap<bool,bool>){}
    "#,
        "z3",
        false,
    );
    for f in [
        "bool_sum",
        "wrong_elements",
        "wrong_member",
        "text",
        "bool_index",
        "numeric_key",
        "flags",
    ] {
        assert_eq!(row(&r, f)["status"], "Unsupported", "{f}");
    }
}
