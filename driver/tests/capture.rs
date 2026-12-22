//! Run the real pinned compiler, including type-check and borrow-check failures.
#[path = "../../cli/src/mir_data.rs"]
mod mir_data;

use mir_data::*;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
    sync::OnceLock,
};

fn invoke(dir: &Path, src: &str, args: &[&str]) -> Output {
    let input = dir.join("fixture.rs");
    let output = dir.join("fixture.json");
    fs::write(&input, src).unwrap();
    static SYSROOT: OnceLock<String> = OnceLock::new();
    let root = SYSROOT.get_or_init(|| {
        let o = Command::new("rustc")
            .args(["--print", "sysroot"])
            .output()
            .unwrap();
        assert!(o.status.success());
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    });
    Command::new(env!("CARGO_BIN_EXE_provably-driver"))
        .arg("rustc")
        .args([
            "--edition=2024",
            "--crate-type=lib",
            "--emit=metadata",
            "-Coverflow-checks=yes",
            "-Zmir-opt-level=0",
        ])
        .arg(format!("-Zdump-mir-dir={}.mir", output.display()))
        .args(args)
        .arg(input)
        .current_dir(dir)
        .env("PROVABLY_OUTPUT", output)
        .env("LD_LIBRARY_PATH", format!("{root}/lib"))
        .output()
        .unwrap()
}

fn capture(dir: &Path, src: &str, args: &[&str]) -> Crate {
    let o = invoke(dir, src, args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let krate: Crate =
        serde_json::from_slice(&fs::read(dir.join("fixture.json")).unwrap()).unwrap();
    assert_eq!(krate.version, VERSION);
    assert_eq!(krate.name, "fixture");
    assert_eq!(Path::new(&krate.source), dir.join("fixture.rs"));
    krate
}

fn case(src: &str) -> Crate {
    capture(tempfile::tempdir().unwrap().path(), src, &[])
}

fn body<'a>(k: &'a Crate, name: &str) -> &'a Body {
    let b = k.bodies.iter().find(|b| b.name == name).unwrap();
    assert!(b.error.is_none(), "{name}: {:?}", b.error);
    b
}

fn terms<'a>(k: &'a Crate, name: &str) -> impl Iterator<Item = &'a Term> {
    body(k, name).blocks.iter().map(|b| &b.term)
}

fn values<'a>(k: &'a Crate, name: &str) -> impl Iterator<Item = &'a Rvalue> {
    body(k, name)
        .blocks
        .iter()
        .flat_map(|b| b.assigns.iter().map(|a| &a.value))
}

#[test]
fn constant_signs_casts_and_switch_bit_patterns() {
    let k = case(
        r#"
        fn lower()->i128{i128::MIN}
        fn upper()->u128{u128::MAX}
        fn truncate(x:i16)->u8{x as u8}
        fn flag(x:bool)->u8{x as u8}
        fn sign(x:i8)->u8{match x {-128=>0,-1=>1,_=>2}}
    "#,
    );
    assert!(k.host_target);
    assert!(!k.target.is_empty());
    for (name, value, ty) in [
        ("lower", i128::MIN.to_string(), "i128"),
        ("upper", u128::MAX.to_string(), "u128"),
    ] {
        assert_eq!(
            values(&k, name).next(),
            Some(&Rvalue::Use(Op::Const(value, Ty::Int(ty.into()))))
        );
    }
    for name in ["truncate", "flag"] {
        assert!(values(&k, name).any(|v| matches!(v,Rvalue::Cast(_,Ty::Int(t)) if t=="u8")));
    }
    let Some(Term::Switch(_, cases, _)) = terms(&k, "sign").next() else {
        panic!("missing switch")
    };
    assert_eq!(
        cases.iter().map(|(v, _)| v.as_str()).collect::<Vec<_>>(),
        ["128", "255"]
    );
}

#[test]
fn all_checked_operations_have_their_safety_edges() {
    let k = case(
        r#"
        fn checked(x:i8,y:i8)->i8 {-x+y-x*y}
        fn div(x:i8,y:i8)->i8 {x/y}
        fn rem(x:i8,y:i8)->i8 {x%y}
        fn get(x:[u8;4],i:usize)->u8{x[i]}
    "#,
    );
    for (name, count) in [("checked", 4), ("div", 2), ("rem", 2), ("get", 1)] {
        assert_eq!(
            terms(&k, name)
                .filter(|t| matches!(t, Term::Assert(..)))
                .count(),
            count
        );
    }
    for name in ["div", "rem"] {
        assert!(values(&k, name).any(|v| matches!(v,Rvalue::Binary(op,_,_) if op=="BitAnd")));
    }
    assert!(terms(&k, "get").any(|t| matches!(t, Term::Assert(_, true, _, _))));
}

#[test]
fn resolve_calls_by_compiler_identity_and_recognize_the_real_panic() {
    let k = case(
        r#"
        fn f(x:u8)->u8 {x}
        mod sub { pub fn f(x:u8)->u8 {0} }
        use sub::f as alias;
        fn caller(x:u8)->u8{f(alias(x))}
        fn nested(x:u8)->u8 { fn panic()->u8{42} assert!(x>0); panic() }
        fn raw(r#result:u8)->u8 {r#result}
    "#,
    );
    let calls = |name| {
        terms(&k, name)
            .filter_map(|t| {
                if let Term::Call(n, ..) = t {
                    Some(n.as_str())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(calls("caller"), ["sub::f", "f"]);
    assert!(calls("nested").contains(&"nested::panic"));
    assert!(calls("nested").contains(&"::<builtin>::panic"));
    assert_eq!(body(&k, "raw").arg_names, ["result"]);
}

#[test]
fn cfg_and_modules_follow_rustc_and_keep_the_original_locations() {
    let dir = tempfile::tempdir().unwrap();
    let external = dir.path().join("other.rs");
    fs::write(
        &external,
        r#"
#[cfg(enabled)]
#[doc = "provably:ensures(result == x)"]
pub fn one(x:u8)->u8 {x}
#[cfg(not(enabled))]
pub fn two(x:u8)->u8 {0}
    "#,
    )
    .unwrap();
    let k = capture(dir.path(), "mod other;", &["--cfg", "enabled"]);
    assert_eq!(k.bodies.len(), 1);
    let b = body(&k, "other::one");
    assert_eq!(b.docs, ["provably:ensures(result == x)"]);
    assert_eq!(Path::new(&b.span.file), external);
    assert_eq!((b.span.line, b.span.column), (4, 1));
}

#[test]
fn derive_helper_and_signed_variant_layout_come_from_expanded_types() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("helper.rs");
    fs::write(&source,r#"
        extern crate proc_macro;
        #[proc_macro_derive(Verify, attributes(invariant))]
        pub fn verify(_:proc_macro::TokenStream)->proc_macro::TokenStream{proc_macro::TokenStream::new()}
    "#).unwrap();
    assert!(
        Command::new("rustc")
            .arg("--crate-type=proc-macro")
            .arg(&source)
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success()
    );
    let k = capture(
        dir.path(),
        r#"
        #[derive(helper::Verify)]
        #[invariant(self.used <= self.capacity)]
        pub struct Storage { used:u8, capacity:u8 }
        macro_rules! counter { ($e:expr) => {
            #[derive(helper::Verify)]
            #[invariant(self.value == (2 * $e))]
            pub struct Counter { pub value:u8 }
        } }
        counter!(1 + 1);
        impl Storage { fn allocate(&mut self,n:u8) { let dest=&mut self.used; *dest+=n; } }
        #[repr(i8)] enum Signed { Before=-1, Zero=0 }
        fn optional(x:u8)->Option<u8>{if x>0 {Some(x)}else{None}}
        struct Dropper;
        impl Drop for Dropper {fn drop(&mut self){}}
    "#,
        &["--extern", "helper=libhelper.so"],
    );
    let adt = |name| k.adts.iter().find(|a| a.name == name).unwrap();
    assert_eq!(
        adt("Storage").docs,
        ["provably:invariant(self.used <= self.capacity)"]
    );
    assert_eq!(
        adt("Counter").docs[0]
            .split_whitespace()
            .collect::<String>(),
        "provably:invariant(self.value==(2*(1+1)))"
    );
    assert_eq!(adt("Signed").variants[0].discriminant, "-1");
    assert_eq!(adt("Signed").discriminant_ty, Ty::Int("i8".into()));
    assert!(adt("Dropper").needs_drop);
    assert_eq!(adt("core::option::Option<u8>").variants.len(), 2);
    assert!(
        values(&k, "Storage::allocate")
            .any(|v| matches!(v,Rvalue::Ref(p,true) if p.projection==[Proj::Deref,Proj::Field(0)]))
    );
}

#[test]
fn misplaced_function_contract_on_unused_type_is_an_error() {
    for item in ["struct S(u8);", "enum S { A, B }", "union S { x:u8 }"] {
        let source = format!(
            r#"
            #[doc="provably:ensures(false)"] {item}
            #[doc="provably:ensures(result == x)"] fn id(x:u8)->u8{{x}}
        "#
        );
        let result = invoke(tempfile::tempdir().unwrap().path(), &source, &[]);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("unsupported function contract on type S")
        );
    }
}

#[test]
fn unsupported_bodies_are_retained_with_errors() {
    let k = case(
        r#"
        #[doc="provably:ensures(result == x)"] unsafe fn bad(x:u8)->u8{x}
        fn bad_block(x:u8)->u8 {unsafe{x}}
        fn indirect(f:fn(u8)->u8,x:u8)->u8{f(x)}
        fn pattern((x,_):(u8,u8))->u8{x}
        fn generic<T>(x:T)->T{x}
        trait Service {fn apply(x:u8)->u8{x}}
        struct S;
        impl Service for S {}
        fn dispatch(x:u8)->u8{S::apply(x)}
    "#,
    );
    for name in [
        "bad",
        "bad_block",
        "indirect",
        "pattern",
        "generic",
        "Service::apply",
        "dispatch",
    ] {
        let b = k.bodies.iter().find(|b| b.name == name).unwrap();
        assert!(b.error.is_some(), "silently accepted {name}");
    }
    assert_eq!(
        k.bodies
            .iter()
            .find(|b| b.name == "bad")
            .unwrap()
            .docs
            .len(),
        1
    );
}

#[test]
fn do_not_export_a_failed_compilation_or_overwrite_a_capture() {
    let d = tempfile::tempdir().unwrap();
    let output = d.path().join("fixture.json");
    for src in [
        "fn duplicate() {} fn duplicate() {}",
        "fn wrong()->bool{5}",
        "fn reserved()->usize { env!(\"PROVABLY_OUTPUT\").len() }",
        "fn alias(x:&mut u8){let a=&mut *x; let b=&mut *x; *a+=*b;}",
        "#[doc=\"provably:ensures(true)\"] mod misplaced {}",
    ] {
        assert!(!invoke(d.path(), src, &[]).status.success());
        assert!(!output.exists());
    }
    let good = "fn good(x:u8)->u8{x}";
    for flag in [
        "-Coverflow-checks=off",
        "-Zmir-opt-level=1",
        "-Zunsound-mir-opts=yes",
        "-Zmir-enable-passes=+GVN",
    ] {
        let o = invoke(d.path(), good, &[flag]);
        assert!(!o.status.success(), "{flag}");
        assert!(!output.exists());
    }
    fs::write(&output, "stale data").unwrap();
    assert!(!invoke(d.path(), good, &[]).status.success());
    assert_eq!(fs::read(&output).unwrap(), b"stale data");
}

#[test]
#[ignore = "requires rustup target add i686-unknown-linux-gnu"]
fn target_width_is_independent_of_host() {
    let dir = tempfile::tempdir().unwrap();
    let k = capture(
        dir.path(),
        r#"
            pub fn maximum()->usize{usize::MAX}
            pub fn next(mut iter:std::ops::RangeInclusive<isize>)->Option<isize>{iter.next()}
        "#,
        &["--target=i686-unknown-linux-gnu"],
    );
    assert_eq!(k.pointer_width, 32);
    assert!(values(&k,"next").any(|v| matches!(v,Rvalue::Binary(op,_,Op::Const(n,Ty::Int(ty))) if op=="Eq" && ty=="isize" && *n==i32::MAX.to_string())));
    assert!(values(&k,"next").any(|v| matches!(v,Rvalue::Use(Op::Const(n,Ty::Int(ty))) if ty=="isize" && *n==i32::MIN.to_string())));
    assert_eq!(k.target, "i686-unknown-linux-gnu");
    assert_eq!(k.host_target, k.target == case("fn probe() {}").target);
    assert_eq!(
        values(&k, "maximum").next(),
        Some(&Rvalue::Use(Op::Const(
            u32::MAX.to_string(),
            Ty::Int("usize".into())
        )))
    );
}

#[test]
fn loop_bindings_must_be_unique_and_unprojected() {
    let k = case(
        r#"
        fn direct(n:u8)->u8{let mut i=0;while i<n {i+=1;} i}
        fn shadow(n:u8)->u8{let n=n; let i=n; let mut i=i;while i>0{i-=1;} i}
    "#,
    );
    let b = body(&k, "direct");
    assert_eq!(b.local_names.len(), b.locals.len());
    assert_eq!(b.local_names[1].as_deref(), Some("n"));
    assert!(b.local_names.iter().any(|s| s.as_deref() == Some("i")));
    assert!(body(&k, "shadow").local_names.iter().all(Option::is_none));
}

#[path = "fixtures/range.rs"]
mod range_fixture;

/// Execute the emitted transition on concrete 8-bit inputs. This deliberately
/// interprets fields, branch targets and checked increments in the capture,
/// so a mutation such as returning the updated start changes the result.
fn step(b: &Body, start: i16, end: i16, max: i16, exhausted: bool) -> (Option<i16>, i16, bool) {
    let mut values = vec![[None; 3]; b.locals.len()];
    values[1] = [Some(start), Some(end), Some(i16::from(exhausted))];
    let slot = |p: &Place| match p.projection.as_slice() {
        [] => 0,
        [Proj::Field(i)] => *i,
        _ => panic!("unexpected projection"),
    };
    let mut pc = 0;
    for _ in 0..b.blocks.len() {
        let bb = &b.blocks[pc];
        let eval = |o: &Op, values: &[[Option<i16>; 3]]| match o {
            Op::Const(n, Ty::Bool) => Some(i16::from(n.parse::<bool>().unwrap())),
            Op::Const(n, _) => Some(n.parse::<i16>().unwrap()),
            Op::Copy(p) | Op::Move(p) => values[p.local][slot(p)],
        };
        for a in &bb.assigns {
            let val = |o: &Op| eval(o, &values).unwrap();
            let result = match &a.value {
                Rvalue::Use(o) => eval(o, &values),
                Rvalue::Unary(op, o) if op == "Not" => Some(i16::from(val(o) == 0)),
                Rvalue::Binary(op, l, r) if op == "BitAnd" => Some(val(l) & val(r)),
                Rvalue::Binary(op, l, r) if op == "Le" => Some(i16::from(val(l) <= val(r))),
                Rvalue::Binary(op, l, r) if op == "Eq" => Some(i16::from(val(l) == val(r))),
                Rvalue::Binary(op, l, r) if op == "Lt" => Some(i16::from(val(l) < val(r))),
                Rvalue::Binary(op, l, r) if op == "AddWithOverflow" => {
                    let sum = val(l) + val(r);
                    values[a.dest.local][1] = Some(i16::from(sum > max));
                    Some(sum)
                }
                Rvalue::Aggregate(tag, fields) if tag == "adt:0" && fields.is_empty() => None,
                Rvalue::Aggregate(tag, fields) if tag == "adt:1" && fields.len() == 1 => {
                    Some(val(&fields[0]))
                }
                Rvalue::Aggregate(tag, fields) if tag == "tuple" && fields.len() == 2 => {
                    let fields = [eval(&fields[0], &values), eval(&fields[1], &values), None];
                    values[a.dest.local] = fields;
                    continue;
                }
                other => panic!("unexpected assignment {other:?}"),
            };
            values[a.dest.local][slot(&a.dest)] = result;
        }
        pc = match &bb.term {
            Term::Goto(dest) => *dest,
            Term::Switch(o, arms, otherwise) => {
                let v = eval(o, &values).unwrap();
                arms.iter()
                    .find(|(n, _)| n.parse::<i16>().unwrap() == v)
                    .map_or(*otherwise, |a| a.1)
            }
            Term::Assert(o, expected, _, next) => {
                assert_eq!(eval(o, &values), Some(i16::from(*expected)));
                *next
            }
            Term::Return => {
                assert_eq!(values[1][1], Some(end));
                if matches!(b.locals[0], Ty::Tuple(_)) {
                    assert_eq!(values[0][1], values[1][0]);
                }
                return (values[0][0], values[1][0].unwrap(), values[1][2] == Some(1));
            }
            other => panic!("unexpected terminator {other:?}"),
        }
    }
    panic!("unexpected cycle")
}

#[test]
fn integer_next_matches_compiled_rust_for_all_8_bit_ranges() {
    let k = case(include_str!("fixtures/range.rs"));
    let signed = body(&k, "next_i8");
    let unsigned = body(&k, "next_u8");
    for start in 0..=u8::MAX {
        for end in 0..=u8::MAX {
            let (next, cursor) = range_fixture::next_u8(start..end);
            assert_eq!(
                step(unsigned, start.into(), end.into(), 255, false),
                (next.map(i16::from), cursor.into(), false)
            );
            let (start, end) = (start as i8, end as i8);
            let (next, cursor) = range_fixture::next_i8(start..end);
            assert_eq!(
                step(signed, start.into(), end.into(), 127, false),
                (next.map(i16::from), cursor.into(), false)
            );
        }
    }
}

#[test]
fn for_loops_use_only_std_integer_ranges_and_respect_shadowing() {
    let k = case(
        r#"
        fn count(n:usize)->usize {let mut k=0;for _ in 0..n{k+=1;} k}
        fn shadow(iter:u8)->u8 {let mut k=0;for _ in 0..iter{k+=1;} k}
        fn inclusive(n:u8){for _ in 0..=n{}}
        fn inclusive_char(n:char){for _ in 'a'..=n{}}
        fn escaped_inclusive(r:&mut std::ops::RangeInclusive<u8>)->Option<u8>{r.next()}
        fn inclusive_rev(n:u8){for _ in (0..=n).rev(){}}
        fn letters(n:char){for _ in 'a'..n{}}
        fn escaped(r:&mut std::ops::Range<u8>)->Option<u8>{r.next()}
        struct Range {start:u8,end:u8}
        impl Iterator for Range {
            type Item=u8;
            fn next(&mut self)->Option<u8>{None}
        }
        fn fake(r:Range){for _ in r{}}
    "#,
    );
    let b = body(&k, "count");
    let iter = b
        .local_names
        .iter()
        .position(|n| n.as_deref() == Some("iter"))
        .unwrap();
    assert!(matches!(&b.locals[iter],Ty::Adt(name) if name=="core::ops::range::Range<usize>"));
    assert!(terms(&k, "count").all(|t| !matches!(t, Term::Call(..))));
    assert!(
        terms(&k, "count").any(|t| matches!(t,Term::Assert(_,false,s,_) if s.contains("Range")))
    );
    assert!(
        body(&k, "shadow")
            .local_names
            .iter()
            .all(|n| n.as_deref() != Some("iter"))
    );
    assert!(terms(&k, "inclusive").all(|t| !matches!(t, Term::Call(..))));
    assert!(values(&k,"inclusive").any(|v|matches!(v,Rvalue::Aggregate(tag,args) if tag=="adt:0" && args.len()==3 && args[2]==Op::Const("false".into(),Ty::Bool))));
    for unsupported in [
        "inclusive_char",
        "escaped_inclusive",
        "inclusive_rev",
        "letters",
        "escaped",
        "fake",
    ] {
        let b = k.bodies.iter().find(|b| b.name == unsupported).unwrap();
        assert!(b.error.is_some(), "unexpected model for {unsupported}");
    }
}

#[test]
fn slice_indexing_and_calls_require_resolved_primitive_models() {
    let k = case(
        r#"
        fn slice(s:&[u8],n:usize)->u8{s[n]}
        fn vec(v:&Vec<i8>,n:usize)->i8{v[n]}
        fn length(s:&str)->usize{s.len()}
        fn optional(x:Option<u8>,d:u8)->u8{x.unwrap_or(d)}
        fn result(x:Result<bool,u8>)->bool{x.is_ok()}
        struct Custom;
        impl Custom { fn len(&self)->usize{7} }
        fn local(x:&Custom)->usize{x.len()}
        struct MustDrop;
        impl Drop for MustDrop {fn drop(&mut self){panic!()}}
        fn unsafe_fallback(x:Result<u8,MustDrop>)->u8{x.unwrap_or(42)}
    "#,
    );
    let models = |name| {
        values(&k, name)
            .filter_map(|v| {
                if let Rvalue::Model(m, ..) = v {
                    Some(m.as_str())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(models("slice"), ["len", "index"]);
    assert!(terms(&k, "slice").any(|t| matches!(t, Term::Assert(_, true, ..))));
    assert_eq!(models("vec"), ["index_ref"]);
    assert_eq!(models("length"), ["len"]);
    assert_eq!(models("optional"), ["unwrap_or"]);
    assert_eq!(models("result"), ["is_ok"]);
    assert!(models("local").is_empty());
    assert!(terms(&k, "local").any(|t| matches!(t,Term::Call(n,..) if n=="Custom::len")));
    let d = k
        .bodies
        .iter()
        .find(|b| b.name == "unsafe_fallback")
        .unwrap();
    assert!(d.error.is_some());
    assert!(d.blocks.iter().any(|b| matches!(b.term, Term::Call(..))));
}

#[test]
fn same_spelled_user_adts_do_not_acquire_library_models() {
    let k = case(
        r#"
        mod core { pub mod option { pub enum Option<T> { Some(T), None } } }
        fn spoof(v:core::option::Option<u8>)->bool{true}
    "#,
    );
    assert!(matches!(&body(&k, "spoof").locals[1], Ty::Unsupported(_)));
}

#[test]
fn nested_specializations_are_distinct_and_use_typed_mir() {
    let k = case(
        r#"
        fn identity<T>(x:T)->T{x}
        fn relay<T>(x:T)->T{identity(x)}
        fn signed(x:i16)->i16{identity(x)}
        fn flag(x:bool)->bool{relay(x)}
        fn byte(x:u8)->u8{relay(relay(x))}
        #[doc="provably:ensures(result == N)"]
        fn size<const N:usize>(a: [u8;N])->usize{N}
        fn four(a:[u8;4])->usize{size(a)}
    "#,
    );
    for (name, ty) in [
        ("identity::<i16>", Ty::Int("i16".into())),
        ("identity::<u8>", Ty::Int("u8".into())),
        ("identity::<bool>", Ty::Bool),
    ] {
        let b = body(&k, name);
        assert_eq!(b.locals[0], ty);
        assert_eq!(b.locals[1], ty);
    }
    assert!(terms(&k, "relay::<u8>").any(|t| matches!(t,Term::Call(n,..) if n=="identity::<u8>")));
    assert_eq!(
        k.bodies.iter().filter(|b| b.name == "relay::<u8>").count(),
        1
    );
    assert!(
        body(&k, "size::<4>")
            .docs
            .iter()
            .any(|s| s == "provably:ghost(N = 4)")
    );
    assert_eq!(
        body(&k, "size::<4>").locals[1],
        Ty::Array(Box::new(Ty::Int("u8".into())), 4)
    );
}

#[test]
fn specialization_failures_do_not_hide_unsupported_types_or_abstract_methods() {
    let k = case(
        r#"
        fn unused<T: Copy>(x:T)->T{x}
        fn id<T>(x:T)->T{x}
        fn ok(x:u8)->u8{id(x)}
        fn rejected(x:f32)->f32{id(x)}
        fn byte<const N:u8>()->u8{N}
        fn call()->u8{byte::<7>()}
        trait Abstract { fn f(x:u8)->u8; }
        trait Dyn { fn f(&self)->u8; }
        impl Dyn for u8 {fn f(&self)->u8{*self}}
        fn dyn_call(d:&dyn Dyn)->u8{d.f()}
    "#,
    );
    body(&k, "id::<u8>");
    for name in [
        "unused",
        "id",
        "rejected",
        "byte",
        "call",
        "Abstract::f",
        "Dyn::f",
        "dyn_call",
    ] {
        let b = k.bodies.iter().find(|b| b.name == name).unwrap();
        assert!(b.error.is_some(), "missing explicit failure for {name}");
    }
}

#[test]
fn trait_obligations_follow_the_exact_implementation_including_uncalled_methods() {
    let k = case(
        r#"
        trait Step {
            #[doc="provably:pure()"]
            #[doc="provably:requires(x < 255)"]
            #[doc="provably:ensures(result > x)"]
            fn f(x:u8)->u8;
        }
        struct A;
        struct B;
        struct C;
        impl Step for A {
            #[doc="provably:requires(x < 10)"]
            #[doc="provably:ensures(result == x + 1)"]
            fn f(x:u8)->u8 {x+1}
        }
        impl Step for B {fn f(x:u8)->u8 {0}}
        impl Step for C {fn f(renamed:u8)->u8 {0}}
        impl A {fn f(x:u8)->u8{x}}
        fn same(x:u8)->u8{A::f(x)}
        fn selected(x:u8)->u8{<A as Step>::f(x)}
    "#,
    );
    assert!(terms(&k, "same").any(|t| matches!(t,Term::Call(n,..) if n=="A::f")));
    assert!(terms(&k, "selected").any(|t| matches!(t,Term::Call(n,..) if n=="<A as Step>::f")));
    assert_eq!(
        body(&k, "<A as Step>::f").docs,
        [
            "provably:hint(x < 10)",
            "provably:ensures(result == x + 1)",
            "provably:pure()",
            "provably:requires(x < 255)",
            "provably:ensures(result > x)"
        ]
    );
    assert_eq!(body(&k, "<B as Step>::f").docs.len(), 3);
    let mismatched = k
        .bodies
        .iter()
        .find(|b| b.name == "<C as Step>::f")
        .unwrap();
    assert!(
        mismatched
            .error
            .as_ref()
            .unwrap()
            .contains("argument names")
    );
    assert!(!k.bodies.iter().any(|b| b.name == "Step::f"));
}

#[test]
fn primitive_operator_models_reject_overloads() {
    let k = case(
        r#"
        fn sum<T:std::ops::Add<Output=T>>(x:T,y:T)->T{x+y}
        fn larger<T:Ord+Copy>(x:T,y:T)->T{if x>y{x}else{y}}
        fn signed(x:i8,y:i8)->i8{sum(x,y)}
        fn unsigned(x:u64,y:u64)->u64{larger(x,y)}
        struct Evil(u8);
        impl std::ops::Add for Evil {type Output=Self;fn add(self,other:Self)->Self{other}}
        fn overloaded(x:Evil,y:Evil)->Evil{x+y}
    "#,
    );
    assert!(values(&k, "sum::<i8>").any(|v| matches!(v,Rvalue::Binary(op,..) if op=="Add")));
    assert!(values(&k, "larger::<u64>").any(|v| matches!(v,Rvalue::Binary(op,..) if op=="Gt")));
    assert!(
        k.bodies
            .iter()
            .find(|b| b.name == "overloaded")
            .unwrap()
            .error
            .is_some()
    );
}

#[test]
fn slice_metadata_rewrite_is_limited_to_compiler_fake_temporaries() {
    let k = case(
        r#"
        fn write(s:&mut [u8],i:usize,x:u8){s[i]=x;}
        fn increment(s:&mut [u8],i:usize){s[i]+=1;}
        fn loan(s:&mut [i16],i:usize,x:i16){let p=&mut s[i]; *p=x;}
        fn shared(s:&[u8],i:usize)->u8{let p=&s[i];*p}
        fn raw(s:&mut [u8])->usize{let ptr=&raw const *s;ptr.len()}
        fn raw_mut(s:&mut [u8])->usize{let ptr=&raw mut *s;ptr.len()}
    "#,
    );
    let models = |name| {
        values(&k, name)
            .filter_map(|v| match v {
                Rvalue::Model(m, _) => Some(m.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(models("write"), ["len", "index_mut"]);
    assert_eq!(models("increment"), ["len", "index", "index_mut"]);
    assert_eq!(models("loan"), ["len", "index_mut"]);
    assert_eq!(models("shared"), ["len", "index_ref"]);
    for f in ["write", "increment", "loan"] {
        let b = body(&k, f);
        assert_eq!(b.local_names.len(), b.locals.len());
        assert!(
            b.blocks
                .iter()
                .flat_map(|b| &b.assigns)
                .any(|a| a.dest.projection == [Proj::Deref])
        );
        assert!(terms(&k, f).any(|t| matches!(t, Term::Assert(_, true, ..))));
    }
    for f in ["raw", "raw_mut"] {
        let b = k.bodies.iter().find(|b| b.name == f).unwrap();
        assert!(b.error.is_some(), "{f}");
    }
}

#[test]
fn concrete_references_inside_unverified_callers_still_count() {
    let k = case(
        r#"
        #[doc="provably:ensures(result < 255)"] fn id<T>(x:T)->T{x}
        fn direct(x:i8)->i8{id(x)}
        fn hidden(x:u8)->u8{(||id(x))()}
        unsafe fn skipped(x:u16)->u16{id(x)}
        fn pointer(x:u32)->u32{let f:fn(u32)->u32=id; f(x)}
        fn pattern((x,_):(u64,u8))->u64{id(x)}
        fn hidden_generic<T>(x:T)->T{(||id(x))()}
        fn nested(x:u128)->u128{hidden_generic(x)}
    "#,
    );
    for kind in ["i8", "u8", "u16", "u32", "u64", "u128"] {
        let b = body(&k, &format!("id::<{kind}>"));
        assert_eq!(b.locals[0], Ty::Int(kind.into()));
    }
    for name in [
        "hidden",
        "skipped",
        "pointer",
        "pattern",
        "hidden_generic::<u128>",
    ] {
        let b = k.bodies.iter().find(|b| b.name == name).unwrap();
        assert!(b.error.is_some(), "caller {name} should remain unsupported");
    }
}

#[test]
fn generic_field_projection_and_signed_enum_discriminants_match_the_concrete_layout() {
    let k = case(
        r#"
        trait Field { type Scalar; }
        impl Field for u8 { type Scalar = i16; }
        #[doc="provably:invariant(self.low <= self.high)"]
        struct Pair<T:Field> { low:T::Scalar, high:T::Scalar }
        #[doc="provably:ensures(result <= p.high)"]
        fn read(p:Pair<u8>)->i16{p.low}
        #[repr(i8)] enum Digit<T>{Empty=-128,Ready(T)=42}
        fn score<T>(x:Digit<T>)->u8{match x{Digit::Empty=>0,Digit::Ready(_)=>1}}
        fn byte(x:Digit<u8>)->u8{score(x)}
    "#,
    );
    let pair = k.adts.iter().find(|a| a.name == "Pair<u8>").unwrap();
    assert_eq!(
        pair.variants[0].fields[0],
        ("low".to_string(), Ty::Int("i16".into()))
    );
    let digit = k.adts.iter().find(|a| a.name == "Digit<u8>").unwrap();
    assert_eq!(digit.discriminant_ty, Ty::Int("i8".into()));
    assert_eq!(digit.variants[0].discriminant, "-128");
    assert_eq!(digit.variants[1].discriminant, "42");
    assert!(
        terms(&k, "score::<u8>")
            .any(|t| matches!(t,Term::Switch(_,arms,_) if arms.iter().any(|(s,_)|s=="128")))
    );
}

#[test]
fn unsupported_generic_shapes_and_dormant_invariants_are_explicit() {
    let k = case(
        r#"
        struct Resource;
        impl Drop for Resource {fn drop(&mut self){panic!()}}
        struct Borrowed<'a>(&'a u8);
        fn id<T>(x:T)->T{x}
        fn bad(x:Resource)->Resource{id(x)}
        fn borrow(x:Borrowed<'_>)->Borrowed<'_>{id(x)}
        fn good(x:Result<u8,bool>)->Result<u8,bool>{id(x)}
    "#,
    );
    body(&k, "id::<core::result::Result<u8, bool>>");
    for name in ["bad", "borrow", "id"] {
        let b = k.bodies.iter().find(|b| b.name == name).unwrap();
        assert!(
            b.error
                .as_ref()
                .unwrap()
                .contains("unsupported generic type argument")
        );
    }
    let result = invoke(
        tempfile::tempdir().unwrap().path(),
        r#"
        #[doc="provably:invariant(self.0 > 0)"] struct Unused<T>(T);
        #[doc="provably:ensures(result == x)"] fn identity(x:u8)->u8{x}
    "#,
        &[],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("no concrete contract boundary"));
}

#[test]
fn inclusive_next_matches_compiled_rust_even_on_the_wrapping_step() {
    use std::ops::RangeInclusive;
    fn check<T>(b: &Body, start: T, end: T, max: T, compiled: fn(RangeInclusive<T>) -> Option<T>)
    where
        T: Copy + Into<i16> + std::fmt::Debug + PartialOrd,
        RangeInclusive<T>: Iterator<Item = T>,
    {
        let mut range = start..=end;
        let next = compiled(range.clone());
        assert_eq!(next, range.next());
        let (out, cursor, exhausted) = step(b, start.into(), end.into(), max.into(), false);
        assert_eq!(out, next.map(Into::into));
        assert_eq!(cursor, (*range.start()).into());
        assert_eq!(exhausted || cursor > end.into(), range.is_empty());
        assert_eq!(
            step(b, cursor, end.into(), max.into(), exhausted).0,
            range.next().map(Into::into)
        );
    }
    let k = case(include_str!("fixtures/range.rs"));
    let signed = body(&k, "next_inclusive_i8");
    let unsigned = body(&k, "next_inclusive_u8");
    for start in 0..=u8::MAX {
        for end in 0..=u8::MAX {
            check(
                unsigned,
                start,
                end,
                u8::MAX,
                range_fixture::next_inclusive_u8,
            );
            check(
                signed,
                start as i8,
                end as i8,
                i8::MAX,
                range_fixture::next_inclusive_i8,
            );
        }
    }
}

#[test]
fn recursively_changing_reference_fields_stop_at_the_unsupported_boundary() {
    let k = case(
        r#"
        struct Node<T: 'static> {
            value:T,
            next:Option<&'static Node<Option<T>>>,
        }
        fn read(node:&Node<u8>)->u8{node.value}
        fn independent(x:u8)->u8{x}
    "#,
    );
    let nodes: Vec<_> = k
        .adts
        .iter()
        .filter(|a| a.name.starts_with("Node<"))
        .collect();
    assert_eq!(nodes.len(), 1);
    let fields = &nodes[0].variants[0].fields;
    assert_eq!(fields[0].1, Ty::Int("u8".into()));
    assert!(matches!(&fields[1].1,Ty::Unsupported(reason) if reason.contains("reference")));
    body(&k, "independent");
}
