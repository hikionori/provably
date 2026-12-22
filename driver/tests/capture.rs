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
        impl Service for S { fn apply(x:u8)->u8{0} }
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
        "pub fn maximum()->usize{usize::MAX}",
        &["--target=i686-unknown-linux-gnu"],
    );
    assert_eq!(k.pointer_width, 32);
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
