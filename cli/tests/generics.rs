//! Concrete generic bodies and inherited promises are checked independently.
#[path = "../../samples/generics.rs"]
mod examples;

use serde_json::Value;
use std::{fs, process::Command};

fn verify(source: &str, backend: &str, success: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("generics.rs");
    fs::write(&input, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-provably"))
        .arg("check")
        .arg(&input)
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
    assert_eq!(out.status.success(), success, "{}", diagnostics());
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", diagnostics()))
}

fn row<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["function"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {report}"))
}

#[test]
fn compiled_examples_cover_the_declared_machine_domains() {
    for x in u8::MIN..=u8::MAX {
        if x < u8::MAX {
            assert_eq!(examples::next_byte(x), x + 1);
        }
        for y in u8::MIN..=u8::MAX {
            assert_eq!(examples::high_water(x, y), x.max(y));
        }
    }
    for x in [i16::MIN, -1, 0, 1, i16::MAX] {
        for y in [i16::MIN, -1, 0, 1, i16::MAX] {
            assert_eq!(examples::warmer(x, y), x.max(y));
        }
    }
    assert_eq!(examples::header([255, 0, 1, 2]), 255);
}

#[test]
#[ignore = "requires the compiler adapter, AnTT and Z3"]
fn both_backends_check_the_observed_instances_and_inherited_promises() {
    for backend in ["antt", "z3"] {
        let report = verify(include_str!("../../samples/generics.rs"), backend, true);
        for name in [
            "larger::<u8>",
            "larger::<i16>",
            "first::<4>",
            "advance::<u8>",
            "<u8 as Tick>::tick",
        ] {
            assert_eq!(row(&report, name)["status"], "Proven", "{name}");
        }
        let implementation = row(&report, "<u8 as Tick>::tick");
        assert_eq!(
            implementation["specification"]["requires"],
            serde_json::json!(["self < 255"])
        );
        assert_eq!(
            row(&report, "next_byte")["dependencies"],
            serde_json::json!(["advance::<u8>"])
        );
        assert_eq!(
            row(&report, "advance::<u8>")["dependencies"],
            serde_json::json!(["<u8 as Tick>::tick"])
        );
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn stricter_preconditions_are_goals_and_failed_implementations_block_dependents() {
    let report = verify(
        r#"
        trait Service {
            #[requires(x<255)] #[ensures(result>x)] fn apply(x:u8)->u8;
            #[ensures(result==x)] fn other(x:u8)->u8;
        }
        struct A;
        struct B;
        impl Service for A {
            #[requires(x<10)] fn apply(x:u8)->u8{x+1}
            fn other(x:u8)->u8{x}
        }
        impl Service for B {
            fn apply(x:u8)->u8{x+1}
            fn other(x:u8)->u8{0}
        }
        #[requires(x<255)] #[ensures(result>x)] fn bad(x:u8)->u8{A::apply(x)}
        #[requires(x<255)] #[ensures(result>x)] fn good(x:u8)->u8{B::apply(x)}
        #[ensures(result==x)] fn indirect(x:u8)->u8{B::other(x)}
    "#,
        "z3",
        false,
    );
    let a = row(&report, "<A as Service>::apply");
    assert_eq!(a["status"], "Unknown");
    assert!(a["message"].as_str().unwrap().contains("proof hint"));
    assert_eq!(
        a["specification"]["requires"],
        serde_json::json!(["x < 255"])
    );
    assert_eq!(row(&report, "bad")["status"], "Blocked");
    assert_eq!(row(&report, "<A as Service>::other")["status"], "Proven");
    assert_eq!(row(&report, "<B as Service>::other")["status"], "Unknown");
    assert_eq!(row(&report, "indirect")["status"], "Blocked");
    assert_eq!(row(&report, "good")["status"], "Proven");
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn defaults_aliasing_and_implicit_strengthening_cannot_skip_checks() {
    let report = verify(
        r#"
        trait Trait {#[ensures(result == 1)] fn value(&self)->u8;}
        struct A;
        struct B;
        impl Trait for A {#[assumes(false)] fn value(&self)->u8{0}}
        impl Trait for B {#[ghost(g=1)] fn value(&self)->u8{1}}
        #[derive(Verify)] #[invariant(self.n>0)] struct Counter {n:u8}
        impl Trait for Counter {fn value(&self)->u8{self.n}}
        #[ensures(result==1)] fn dynamic(x:&dyn Trait)->u8{x.value()}
        #[ensures(result==x)] fn unused<T>(x:T)->T{x}
        trait Empty {#[ensures(result==x)] fn noop(x:u8)->u8;}
        trait Defaulted {#[ensures(result==x)] fn noop(x:u8)->u8{x}}
        impl Defaulted for B {}
        #[ensures(result==x)] fn dispatch(x:u8)->u8{B::noop(x)}
    "#,
        "z3",
        false,
    );
    for name in [
        "<A as Trait>::value",
        "<B as Trait>::value",
        "<Counter as Trait>::value",
        "dynamic",
        "unused",
        "Empty::noop",
        "Defaulted::noop",
        "dispatch",
    ] {
        assert_eq!(row(&report, name)["status"], "Unsupported", "{name}");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn arithmetic_models_must_discharge_overflow_and_division_safety() {
    let report = verify(
        r#"
        #[ensures(result==x+y)] fn plus<T: std::ops::Add<Output=T>>(x:T,y:T)->T{x+y}
        #[ensures(result==x+y)] fn plus8(x:u8,y:u8)->u8{plus(x,y)}
        #[ensures(result==x-y)] fn minus<T: std::ops::Sub<Output=T>>(x:T,y:T)->T{x-y}
        #[ensures(result==x-y)] fn minus8(x:i8,y:i8)->i8{minus(x,y)}
        #[ensures(result==x/y)] fn divide<T: std::ops::Div<Output=T>>(x:T,y:T)->T{x/y}
        #[ensures(result==x/y)] fn divide8(x:i8,y:i8)->i8{divide(x,y)}
        #[requires(y!=0)] #[ensures(result==x%y)] fn rem<T: std::ops::Rem<Output=T>>(x:T,y:T)->T{x%y}
        #[requires(y!=0)] #[ensures(result==x%y)] fn rem8(x:i8,y:i8)->i8{rem(x,y)}
    "#,
        "z3",
        false,
    );
    for (name, caller, reason) in [
        ("plus::<u8>", "plus8", "Add"),
        ("minus::<i8>", "minus8", "Sub"),
        ("divide::<i8>", "divide8", "zero divisor"),
        ("rem::<i8>", "rem8", "signed division"),
    ] {
        let r = row(&report, name);
        assert_eq!(r["status"], "Unknown", "{r}");
        assert!(r["message"].as_str().unwrap().contains(reason), "{r}");
        assert_eq!(row(&report, caller)["status"], "Blocked");
    }
}

#[test]
#[ignore = "requires the compiler adapter and Z3"]
fn inherited_purity_and_nested_instance_failures_propagate_only_along_real_edges() {
    let report = verify(
        r#"
        trait Count { #[pure] #[ensures(result == x)] fn count(x:u8)->u8; }
        struct Counter;
        impl Count for Counter {fn count(x:u8)->u8{helper(x)}}
        #[ensures(result == x)] fn helper(x:u8)->u8{x}
        #[ensures(result == x)] fn call(x:u8)->u8{Counter::count(x)}
        #[ensures(result == x && result < 255)] fn identity<T>(x:T)->T{x}
        #[ensures(result == x)] fn relay<T>(x:T)->T{identity(x)}
        #[ensures(result == x)] fn affected(x:u8)->u8{relay(x)}
        #[ensures(result == x)] fn okay(x:i8)->i8{relay(x)}
    "#,
        "z3",
        false,
    );
    assert_eq!(
        row(&report, "<Counter as Count>::count")["status"],
        "Unsupported"
    );
    assert_eq!(row(&report, "identity::<u8>")["status"], "Unknown");
    for name in ["call", "affected", "relay::<u8>"] {
        assert_eq!(row(&report, name)["status"], "Blocked", "{name}");
    }
    for name in ["helper", "okay", "relay::<i8>", "identity::<i8>"] {
        assert_eq!(row(&report, name)["status"], "Proven", "{name}");
    }
}
