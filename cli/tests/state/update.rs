use super::{check_failure, row, verify};
use std::collections::{HashMap, HashSet};

#[path = "../../../samples/shrink.rs"]
mod shrink;
const SHRINK: &str = include_str!("../../../samples/shrink.rs");

#[test]
fn compiled_removals_cover_all_key_domains_and_tail_boundaries() {
    use shrink::*;
    for mask in 0..4 {
        let input: HashSet<_> = [false, true]
            .into_iter()
            .filter(|&k| mask & (1u8 << k as u8) != 0)
            .collect();
        for key in [false, true] {
            let mut flags = input.clone();
            let mut prices = flags
                .iter()
                .map(|&k| (k, if k { 255 } else { 0 }))
                .collect::<HashMap<_, _>>();
            let old = prices.clone();
            assert_eq!(remove_flag(&mut flags, key), input.contains(&key));
            assert_eq!(remove_price(&mut prices, key), old.get(&key).copied());
            assert_eq!(prices.get(&!key), old.get(&!key));
            assert_eq!(flags.contains(&!key), input.contains(&!key));
            assert!(!prices.contains_key(&key) && !flags.contains(&key));
            clear_flags(&mut flags);
            assert!(flags.is_empty());
            let mut fees: HashMap<_, _> = old.iter().map(|(&k, &v)| (k, v as i16)).collect();
            clear_prices(&mut fees);
            assert!(fees.is_empty());
        }
    }
    for n in [0usize, 1, 2, 15, 16, 17, 127] {
        let mut bytes = (0..n as u8).collect();
        if n <= 16 {
            assert_eq!(take_last(&mut bytes), n.checked_sub(1).map(|v| v as u8));
            assert_eq!(bytes.len(), n.saturating_sub(1));
        }
        reset(&mut bytes);
        assert!(bytes.is_empty());
        let items = (0..n as i16).collect::<Vec<_>>();
        for k in [0, 1, 15, 16, 17, usize::MAX] {
            let mut reduced = items.clone();
            shorten(&mut reduced, k);
            assert_eq!(reduced, items[..k.min(n)]);
        }
    }
    let mut text = String::from("abc∅");
    erase(&mut text);
    assert!(text.is_empty());
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn modeled_transitions_are_visible_to_both_backends() {
    for backend in ["z3", "antt"] {
        let r = verify(SHRINK, backend, true);
        assert_eq!(r["results"].as_array().unwrap().len(), 8);
    }
    let src = SHRINK
        .replace("xs.clear();", "")
        .replace("xs.truncate(n);", "xs.truncate(0);")
        .replace("    xs.pop()", "    None")
        .replace("text.clear();", "")
        .replace("prices.remove(&key)", "prices.remove(&!key)")
        .replace("flags.remove(&key)", "flags.remove(&!key)")
        .replace("prices.clear();", "")
        .replace("flags.clear();", "");
    let r = verify(&src, "z3", false);
    for name in [
        "reset",
        "shorten",
        "take_last",
        "erase",
        "remove_price",
        "remove_flag",
        "clear_prices",
        "clear_flags",
    ] {
        check_failure(&r, name, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn updates_preserve_unobserved_tail_and_propagate_through_calls() {
    let src = format!(
        "{SHRINK}\n{}",
        r#"
        #[ensures(prices.is_empty())]
        fn delegated(prices:&mut std::collections::HashMap<bool,i16>){clear_prices(prices);}
        #[ensures(text.is_empty())]
        fn delegated_text(text:&mut String){erase(text);}
        #[requires(xs.len()>16)]
        #[ensures(result.is_some())]
        #[ensures(xs.len()==15 && xs.prefix_eq(old(xs),15))]
        fn clipped(xs:&mut Vec<u8>)->Option<u8>{xs.truncate(16);take_last(xs)}
        #[requires(xs.len()==17)]
        #[ensures(result.is_some())]
        fn too_long(xs:&mut Vec<u8>)->Option<u8>{xs.pop()}
        #[ensures(result.is_none())]
        fn clear_pop(xs:&mut Vec<u8>)->Option<u8>{xs.clear();xs.pop()}
        #[ensures(result.is_none() && !m.contains_key(key))]
        fn remove_twice(m:&mut std::collections::HashMap<bool,u8>,key:bool)->Option<u8>{
            remove_price(m,key); remove_price(m,key)
        }
        #[ensures(text.is_empty())]
        fn not_utf8_safe(text:&mut String){text.truncate(1);}
        #[ensures(xs.is_empty())]
        fn writes_in_loop(xs:&mut Vec<u8>){while !xs.is_empty(){xs.clear();}}
    "#
    );
    let r = verify(&src, "z3", false);
    for name in [
        "delegated",
        "delegated_text",
        "clipped",
        "clear_pop",
        "remove_twice",
    ] {
        assert_eq!(row(&r, name)["status"], "Proven", "{}", row(&r, name));
    }
    check_failure(&r, "too_long", "pop outside modeled sequence prefix");
    for name in ["not_utf8_safe", "writes_in_loop"] {
        assert_ne!(row(&r, name)["status"], "Proven");
    }
}
