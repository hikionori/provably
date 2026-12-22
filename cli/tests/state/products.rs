use super::{check_failure, row, verify};

#[path = "../../../samples/quotas.rs"]
mod quotas;
const QUOTAS: &str = include_str!("../../../samples/quotas.rs");

#[test]
fn compiled_quota_updates_preserve_every_sibling_and_limit() {
    use quotas::*;
    for slot in 0..3 {
        for limit in [0, 1, 254, u16::MAX] {
            let mut accounts = std::array::from_fn(|_| Quota {
                used: 0,
                limit,
                suspended: false,
            });
            reserve(&mut accounts, slot, limit);
            assert_eq!(available(&accounts, slot), 0);
            for (j, q) in accounts.iter().enumerate() {
                assert_eq!(q.used, if j == slot { limit } else { 0 });
                assert_eq!(q.limit, limit);
            }
            suspend(&mut accounts, slot);
            assert_eq!(available(&accounts, slot), 0);
            for (j, q) in accounts.iter().enumerate() {
                assert_eq!(q.used, 0);
                assert_eq!(q.limit, limit);
                assert_eq!(q.suspended, j == slot);
            }
        }
        for zone in 0..2 {
            let mut audit = [[(10, false), (20, true)]; 3];
            let mut expected = audit;
            expected[slot][zone].0 = u16::MAX;
            record(&mut audit, slot, zone, u16::MAX);
            assert_eq!(audit, expected);
        }
    }
}

#[test]
#[ignore = "requires the compiler adapter, Z3 and AnTT"]
fn dynamic_borrows_and_whole_struct_updates() {
    for backend in ["z3", "antt"] {
        let r = verify(QUOTAS, backend, true);
        let rows = r["results"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(
            rows.iter()
                .all(|v| v["status"] == "Proven" && v["obligations"].as_u64().unwrap() > 0)
        );
    }
    let r = verify(
        &QUOTAS.replace(
            "quota.used += amount;",
            "quota.used += amount;quota.limit=quota.used;",
        ),
        "z3",
        false,
    );
    check_failure(&r, "charge", "frame");
    assert_eq!(row(&r, "reserve")["status"], "Blocked");
    let broken = QUOTAS
        .replace(
            "charge(&mut accounts[slot], amount);",
            "charge(&mut accounts[0], amount);",
        )
        .replace("suspended: true", "suspended: false")
        .replace("account.limit - account.used", "account.limit")
        .replace("&mut audit[i][zone].0", "&mut audit[0][zone].0");
    let r = verify(&broken, "z3", false);
    check_failure(&r, "reserve", "call charge");
    for name in ["suspend", "available", "record"] {
        check_failure(&r, name, "ensures");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn nested_indices_keep_both_guards_and_every_invariant() {
    let r = verify(
        r#"
        #[derive(Verify)]
        #[invariant(self.used <= self.limit)]
        struct Counter { used:u8,limit:u8 }
        #[requires(i < 4)]
        #[ensures(x[i].used == n)]
        fn invalid(x:&mut [Counter;4],i:usize,n:u8){x[i].used=n;}
        #[requires(i < 4)]
        #[requires(x[i].used < x[i].limit)]
        #[ensures(x[i].used == old(x[i].used) + 1)]
        fn increase(x:&mut [Counter;4],i:usize){
            let entry=&mut x[i]; let field=&mut entry.used; *field+=1;
        }
        #[requires(i < 2)]
        #[ensures(result<=255)]
        fn out_of_bounds(a:&[[(u8,bool);3];2],i:usize,j:usize)->u8 {a[i][j].0}
        #[requires(i < 2)]
        #[ensures(a[i][j].0 <= 255)]
        fn invalid_spec(a:&[[(u8,bool);3];2],i:usize,j:usize){}
        #[requires(i < 2)]
        #[ensures(a[i].0 == n && a[i].1 == old(a[i].1))]
        fn pair(a:&mut [(u8,bool);2],i:usize,n:u8){a[i]=(n,a[i].1);}
        #[requires(i < 2)]
        #[ensures(a[i].used == old(a[i].limit))]
        #[ensures(a[1-i].used == 0)]
        fn captured(a:&mut [Counter;2],mut i:usize){
            let slot=&mut a[i];
            i=1-i;
            slot.used=slot.limit;
            a[i].used=0;
        }
        #[requires(i < 3)]
        #[ensures(result <= 255)]
        fn variants(a:&[Option<u8>;3],i:usize)->u8{a[i].unwrap_or(0)}
    "#,
        "z3",
        false,
    );
    check_failure(&r, "invalid", "invariant");
    check_failure(&r, "out_of_bounds", "index out of bounds");
    check_failure(&r, "invalid_spec", "definedness");
    for name in ["increase", "pair", "captured"] {
        assert_eq!(row(&r, name)["status"], "Proven", "{}", row(&r, name));
    }
    assert_eq!(row(&r, "variants")["status"], "Unsupported");
}
