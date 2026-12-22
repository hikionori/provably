use super::*;
use crate::{
    ir::{
        Expr::{self, Bool, Int, Var},
        Goal,
        Op::*,
        Sort,
    },
    mir_data::Span,
};
use std::path::PathBuf;

const LIMIT: u64 = 30_000;

fn tools() -> PathBuf {
    std::env::var_os("ANTT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/tools/antt"))
        .canonicalize()
        .expect("run scripts/bootstrap.sh or set ANTT")
}

fn goal(facts: Vec<Expr>, claim: Expr) -> Goal {
    Goal {
        kind: "test".into(),
        facts,
        claim,
        span: Span {
            file: "sample.rs".into(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 2,
        },
    }
}

fn task(goals: Vec<Goal>) -> Problem {
    Problem {
        goals,
        ..Default::default()
    }
}

#[test]
fn tactic_errors_are_not_all_search_misses() {
    let mut e = json!({"kind":"TacticRefused", "matter":{"class":"nothing-found"}});
    assert!(search_miss(&e));
    for class in [
        "kernel-refused-what-was-built",
        "call-ill-formed",
        "entry-unusable",
        "not-said",
    ] {
        e["matter"]["class"] = json!(class);
        assert!(!search_miss(&e));
    }
    assert!(!search_miss(&json!({"kind":"NoProofFound"})));
}

#[test]
fn normalized_ring_disagreement_must_still_reject_the_unit_witness() {
    let msg = "expected type `SidesDiffer {C = ℕ} left right`, but this has type `Unit {?ℓ0}`";
    assert!(Reflection::Ring.refused(msg));
    let computed = "computed as far as they go, the two types are `SidesDiffer {C = ℕ} p q` (expected) and `Unit {0}` (found): expected type `Alike {0} {R = ℕ} ℕ_setting p q`";
    assert!(Reflection::Ring.refused(computed));
    assert!(!Reflection::Ring.refused(&computed.replace("Unit", "ℕ")));
    let expanded = "expected type `Alike ℕ_setting (norm ℕ_setting (var 0)) q`, but this has type `Unit {?ℓ0}` — here `?ℓ0` is the level argument {ℓ} of `tt` (introduced at 76:393) — computed as far as it goes, the expected one begins `SidesDiffer {C = ℕ} (term …`";
    assert!(Reflection::Ring.refused(expanded));
    for changed in [
        expanded.replace("SidesDiffer", "Unknown"),
        expanded.replace("C = ℕ", "C = ℚ"),
        expanded.replace("Unit", "Pair"),
        expanded.replace("`tt`", "`other`"),
        expanded.replace("Alike", "Broken"),
    ] {
        assert!(!Reflection::Ring.refused(&changed));
    }
    assert!(!Reflection::Nlinarith.refused(msg));
    for invalid in [
        msg.replace("SidesDiffer", "Alike"),
        msg.replace("Unit", "ℕ"),
        msg.replace("ℕ", "ℚ"),
    ] {
        assert!(!Reflection::Ring.refused(&invalid));
    }
}

#[test]
fn only_a_pinned_simp_miss_in_a_generated_tactic_is_a_refusal() {
    let error = json!({
        "kind": "RewriteNoOccurrence",
        "matter": {"class": "nothing-found", "code": "simp-no-instance",
                   "tactic": {"spelled": "simp"}},
    });
    let script = Script {
        source: "goal0 x0 h0 = first_of (simp h0, omega, grind)\n".to_owned(),
        plan: Plan::default(),
    };
    assert!(simp_miss(&error, &script, 0));
    assert!(!simp_miss(&error, &script, 1));
    assert!(!simp_miss(&error, &Script::default(), 0));
    for (field, value) in [
        ("/kind", "TypeMismatch"),
        ("/matter/class", "bug"),
        ("/matter/code", "axiom-to-open"),
        ("/matter/tactic/spelled", "rw"),
    ] {
        let mut other = error.clone();
        *other.pointer_mut(field).unwrap() = json!(value);
        assert!(!simp_miss(&other, &script, 0));
    }
}

#[test]
fn typed_closed_goals_and_generated_binders_only() {
    let mut p = Problem::default();
    let x = p.fresh("bogus\ngoal999 : ⊥", Sort::Int);
    let literal = Expr::Binary(Eq, Box::new(Int(1)), Box::new(Int(1)));
    p.goals
        .push(goal(vec![x.binary(Eq, Int(i128::MIN))], literal));
    let text = encoding::module(&p, &Plan::default()).unwrap();
    assert!(text.contains("◌≡◌ {A = ℕ} 1 1"));
    assert!(text.contains(&i128::MIN.unsigned_abs().to_string()));
    assert!(!text.contains("bogus") && !text.contains("goal999"));
}

#[test]
fn malformed_and_unsupported_conditions_fail_before_spawn() {
    for p in [
        task(vec![]),
        task(vec![goal(vec![], Int(5))]),
        task(vec![goal(vec![Var(1)], Bool(true))]),
        task(vec![goal(vec![], Bool(true).binary(Le, Bool(false)))]),
    ] {
        assert!(encoding::module(&p, &Plan::default()).is_err());
    }
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let product = (0..21).fold(x.clone(), |v, _| v.binary(Mul, x.clone()));
    p.goals.push(goal(vec![], product.binary(Eq, x)));
    assert!(
        encoding::module(&p, &Plan::default())
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
}

#[test]
fn reject_missing_goals_stale_cache_and_admissions_even_on_exit_zero() {
    let module = |name: &str| {
        json!({
            "name":name,"verdict":"accepted","kernel_checked":true,"elaborated_this_run":true,
            "reused_declarations":0,"checked_file":{"found":"not-found","wrote":"a-checked-file",
                        "file_written":true,"in_part":false},
            "counts":{"admitted_by_signature":0,"axioms":0,"errors_outside":0,
                      "undetermined":0,"with_holes":0,"admitted":1,"rejected":0}
        })
    };
    let valid = json!({
        "exit_status":0,"caught":[],"started_over":false,"cache_write_failure":null,"verdict":"accepted",
        "trust":{"native_extensions":["nat"],"assumed":[],"native_warnings":[],
            "on_trust_by_module":[],"cached_with_natives":[]},
        "declared":{"provably":["goal0"]},
        "modules":[module("std.Path"),module("provably")]
    });
    let response = |v: &Value| Output {
        status: Default::default(),
        stdout: serde_json::to_vec(v).unwrap(),
        stderr: vec![],
    };
    assert!(
        report(&response(&valid), 1, &Script::default())
            .unwrap()
            .is_empty()
    );
    assert!(report(&response(&valid), 2, &Script::default()).is_err());
    for field in ["axioms", "axioms_reached"] {
        let mut v = valid.clone();
        v[field] = json!(["bad.item"]);
        assert!(report(&response(&v), 1, &Script::default()).is_err());
    }
    for (location, value) in [
        ("/trust/assumed", json!(["admit"])),
        ("/declared/provably", json!([])),
        ("/trust/cached_with_natives", json!(["std.Path"])),
        ("/modules/1/counts/admitted_by_signature", json!(1)),
        ("/modules/0/kernel_checked", json!(false)),
        ("/modules/0/counts/axioms", json!(1)),
        ("/modules/1/verdict", json!("accepted:with-holes")),
        ("/modules/0/checked_file/file_written", json!(false)),
        ("/modules/0/checked_file/in_part", json!(true)),
        ("/started_over", json!(true)),
        ("/modules/0/reused_declarations", json!(1)),
        ("/modules/1/elaborated_this_run", json!(false)),
        ("/modules/1/checked_file/found", json!("found")),
        (
            "/modules/0/checked_file/wrote",
            json!("a-checked-file-in-part"),
        ),
        ("/modules/1/kernel_checked", json!(false)),
        ("/modules/1/counts/admitted", json!(0)),
        ("/trust/native_extensions", json!(["nat", "char"])),
        ("/cache_write_failure", json!("failed")),
        ("/caught", json!([{}])),
    ] {
        let mut v = valid.clone();
        *v.pointer_mut(location).unwrap() = value;
        assert!(
            report(&response(&v), 1, &Script::default()).is_err(),
            "{location}"
        );
    }
}

#[test]
#[ignore = "requires built AnTT"]
fn signed_quotients_remainders_and_truncation_against_rust() {
    let mut p = Problem::default();
    for (a, b) in [
        (-7i128, 3i128),
        (-7, -3),
        (7, -3),
        (0, -1),
        (127, -128),
        (-128, 127),
        (i64::MIN as i128, -1),
        (i64::MAX as i128, 11),
        (-3, 0),
    ] {
        for (op, result) in [
            (Div, a.checked_div(b).unwrap_or(0)),
            (Rem, a.checked_rem(b).unwrap_or(a)),
            (NatSub, (a - b).max(0)),
            (Sub, a - b),
            (Mul, a * b),
        ] {
            p.goals.push(goal(
                vec![],
                Int(a).binary(op, Int(b)).binary(Eq, Int(result)),
            ));
        }
    }
    let refused = prove(&p, &tools(), None, LIMIT).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
#[ignore = "requires built AnTT"]
fn symbolic_signed_bounds_booleans_and_native_order() {
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let y = p.fresh("y", Sort::Int);
    let flag = p.fresh("flag", Sort::Bool);
    p.goals.push(goal(
        vec![
            Int(-128).binary(Le, x.clone()),
            x.clone().binary(Lt, Int(127)),
        ],
        x.clone().binary(Add, Int(1)).binary(Le, Int(127)),
    ));
    p.goals.push(goal(
        vec![],
        x.clone()
            .binary(Sub, y.clone())
            .binary(Add, y.clone())
            .binary(Eq, x.clone()),
    ));
    p.goals.push(goal(
        vec![x.clone().binary(Eq, Int(-2))],
        x.clone().binary(Mul, x.clone()).binary(Eq, Int(4)),
    ));
    p.goals.push(goal(
        vec![flag.clone()],
        flag.clone().ite(Int(-8), Int(17)).binary(Eq, Int(-8)),
    ));
    p.goals.push(goal(
        vec![],
        flag.clone()
            .ite(Bool(false), Bool(true))
            .binary(Eq, flag.clone().negate()),
    ));
    p.goals
        .push(goal(vec![], flag.clone().binary(Or, flag.negate())));
    let unsigned = |v: Expr| {
        Int(0)
            .binary(Le, v.clone())
            .binary(And, v.binary(Le, Int(255)))
    };
    let ranges = vec![unsigned(x.clone()), unsigned(y.clone())];
    p.goals.push(goal(
        ranges.clone(),
        x.clone().binary(Mul, y.clone()).binary(Le, Int(65535)),
    ));
    let mut nonzero = ranges;
    nonzero.push(Int(0).binary(Lt, y.clone()));
    p.goals.push(goal(
        nonzero.clone(),
        x.clone().binary(Rem, y.clone()).binary(Lt, y.clone()),
    ));
    p.goals
        .push(goal(nonzero, x.clone().binary(Div, y).binary(Le, x)));
    let refused = prove(&p, &tools(), None, LIMIT).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
#[ignore = "requires built AnTT"]
fn refusals_keep_their_indices_and_never_export_a_partial_problem() {
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let bound = Int(0).binary(Le, x.clone());
    p.goals.push(goal(vec![bound.clone()], bound.clone()));
    // The same variable may be signed on a different path.
    p.goals.push(goal(vec![], bound));
    p.goals.push(goal(
        vec![],
        Int(-7).binary(Div, Int(3)).binary(Eq, Int(-3)),
    ));
    p.goals
        .push(goal(vec![], Int(-7).binary(Rem, Int(3)).binary(Eq, Int(2))));
    p.goals
        .push(goal(vec![], Int(2).binary(Sub, Int(3)).binary(Eq, Int(0))));
    p.goals.push(goal(
        vec![],
        Int(2).binary(NatSub, Int(3)).binary(Eq, Int(0)),
    ));
    let dest = tempfile::tempdir().unwrap();
    let refused = prove(&p, &tools(), Some(dest.path()), LIMIT).unwrap();
    assert_eq!(refused, vec![1, 2, 3, 4]);
    assert!(fs::read_dir(dest.path()).unwrap().next().is_none());
}

#[test]
#[ignore = "requires built AnTT"]
fn artifact_recheck_binds_theorem_even_after_checksum_replacement() {
    use sha2::{Digest, Sha256};
    let dest = tempfile::tempdir().unwrap();
    let first = dest.path().join("one");
    let second = dest.path().join("two");
    let antt = tools();
    let save = |dir: &Path, n| {
        let p = task(vec![goal(
            vec![],
            Int(n).binary(Add, Int(1)).binary(Eq, Int(n + 1)),
        )]);
        assert!(prove(&p, &antt, Some(dir), LIMIT).unwrap().is_empty());
    };
    fs::create_dir(&first).unwrap();
    save(&first, 1);
    save(&second, 9);
    recheck(&antt, &first, LIMIT).unwrap();
    let file = "core/provably.oantt";
    let other = fs::read(second.join(file)).unwrap();
    fs::write(first.join(file), &other).unwrap();
    assert!(
        recheck(&antt, &first, LIMIT)
            .unwrap_err()
            .to_string()
            .contains("checksums")
    );
    let path = first.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["sha256"][file] = json!(format!("{:x}", Sha256::digest(other)));
    fs::write(path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    assert!(
        recheck(&antt, &first, LIMIT)
            .unwrap_err()
            .to_string()
            .contains("differ")
    );
    let p = task(vec![goal(vec![], Bool(true))]);
    assert!(
        prove(&p, &antt, Some(&first), LIMIT)
            .unwrap_err()
            .to_string()
            .contains("overwrite")
    );
}

#[test]
#[ignore = "requires built AnTT"]
fn noncanonical_signed_pairs_and_boolean_choices_match_rust() {
    // Force representations with *both* components nonzero. Division on a
    // noncanonical pair cannot be implemented componentwise without normalizing.
    let mut p = Problem::default();
    for x in -3i128..=3 {
        for y in -3i128..=3 {
            let a = Int(x + 8).binary(Sub, Int(8));
            let b = Int(y + 7).binary(Sub, Int(7));
            let compare = a.clone().binary(Lt, b.clone());
            let quotient = a.clone().binary(Div, b.clone());
            let remainder = a.clone().binary(Rem, b.clone());
            let selected = compare.clone().ite(quotient, remainder);
            let reference = if x < y {
                x.checked_div(y).unwrap_or(0)
            } else {
                x.checked_rem(y).unwrap_or(x)
            };
            let same_sign = a
                .clone()
                .binary(Lt, Int(0))
                .binary(Eq, b.clone().binary(Lt, Int(0)));
            let different = a.binary(Eq, b).negate();
            let sign_test = same_sign.clone().binary(And, different).binary(Or, compare);
            let branch = same_sign.ite(sign_test.clone(), sign_test.negate());
            let sign = (x < 0) == (y < 0);
            let test = (sign && x != y) || x < y;
            let both = selected.binary(Eq, Int(reference)).binary(
                And,
                branch.binary(Eq, Bool(if sign { test } else { !test })),
            );
            p.goals.push(goal(vec![], both));
        }
    }
    let refused = prove(&p, &tools(), None, LIMIT).unwrap();
    assert!(
        refused.is_empty(),
        "mismatched signed encodings at {refused:?}"
    );
}

#[test]
#[ignore = "requires built AnTT"]
fn proof_index_preserves_premises_and_detects_forged_dependencies() {
    use sha2::{Digest, Sha256};
    let dest = tempfile::tempdir().unwrap();
    let dir = dest.path();
    let mut p = Problem::default();
    let x = p.fresh("a", Sort::Int);
    let lower = Int(-2).binary(Le, x.clone());
    let first = x.clone().binary(Add, Int(2)).binary(Eq, Int(0)).negate();
    let stronger = Int(0).binary(Lt, x.clone());
    p.preconditions = vec![lower.clone(), stronger.clone()];
    p.goals.push(goal(p.preconditions.clone(), first.clone()));
    p.goals.push(goal(
        vec![lower, stronger, first],
        x.clone()
            .binary(Add, Int(1))
            .binary(Lt, x.binary(Add, Int(2))),
    ));
    let antt = tools();
    assert!(prove(&p, &antt, Some(dir), LIMIT).unwrap().is_empty());
    recheck_against(&antt, dir, LIMIT, &p).unwrap();
    let mut changed = p.clone();
    changed.goals[0].span.line += 1;
    assert!(
        recheck_against(&antt, dir, LIMIT, &changed)
            .unwrap_err()
            .to_string()
            .contains("differs from the current verification conditions")
    );
    let name = "proof-dependencies.json";
    let mut index: Value = serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap();
    assert_eq!(index["format"], "provably-proof-index-2");
    assert_eq!(
        index["goals"][0]["strategy"],
        json!({"kind":"first_of","candidates":["omega","grind"],"winner":null})
    );
    assert_eq!(index["goals"][0]["premises"], index["entry_conditions"]);
    assert_eq!(index["goals"][0]["claim"], index["goals"][1]["premises"][2]);
    assert!(index["definitions"].get("Prim.Native.Nat.◌+◌").is_some());
    assert_eq!(index["goals"][1]["name"], "provably.goal1");
    index["goals"][0]["premises"] = json!([]);
    let edited = serde_json::to_vec_pretty(&index).unwrap();
    fs::write(dir.join(name), &edited).unwrap();
    let path = dir.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["sha256"][name] = json!(format!("{:x}", Sha256::digest(edited)));
    fs::write(path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    assert!(
        recheck(&antt, dir, LIMIT)
            .unwrap_err()
            .to_string()
            .contains("dependency index")
    );
}

fn lookup(first: i128, last: i128) -> Expr {
    let i = Var(0);
    i.clone()
        .binary(Lt, Int(2))
        .ite(
            i.clone().binary(Lt, Int(1)).ite(Int(first), Int(1)),
            i.clone().binary(Eq, Int(2)).ite(Int(2), Int(last)),
        )
        .binary(Eq, i)
}

#[test]
fn selector_cases_require_explicit_conjunctive_ranges() {
    let mut p = Problem::default();
    let i = p.fresh("which", Sort::Int);
    let lo = Int(0).binary(Le, i.clone());
    let hi = i.clone().binary(Lt, Int(4));
    p.goals
        .push(goal(vec![lo.clone().binary(And, hi.clone())], lookup(0, 3)));
    let text = encoding::module(&p, &Plan::default()).unwrap();
    assert_eq!(text.matches("× (◌≡◌ {A = ℕ} x0 ").count(), 4);
    assert!(text.contains("(0 ≤ x0) × (x0 < 4)"));
    for facts in [
        vec![lo.clone()],
        vec![hi.clone()],
        vec![
            lo.clone(),
            hi.clone().binary(Or, i.clone().binary(Eq, Int(5))),
        ],
        vec![lo.clone().binary(Or, hi.clone())],
        vec![lo, i.binary(Lt, Int(17))],
    ] {
        p.goals[0].facts = facts;
        assert!(
            !encoding::module(&p, &Plan::default())
                .unwrap()
                .contains('×')
        );
    }
}

fn grid_cell(row: i128, col: i128, change: i128) -> Expr {
    let at = Var(0)
        .binary(Eq, Int(row))
        .binary(And, Var(1).binary(Eq, Int(col)));
    let value = Var(0)
        .binary(Add, Var(1).binary(Mul, Int(3)))
        .binary(Add, Int(change));
    let expected = Int(row + 3 * col);
    at.ite(value, expected.clone()).binary(Eq, expected)
}

fn grid() -> Problem {
    let mut p = Problem::default();
    for (name, size) in [("row", 3), ("column", 2)] {
        let index = p.fresh(name, Sort::Int);
        p.preconditions.push(Int(0).binary(Le, index.clone()));
        p.preconditions.push(index.binary(Lt, Int(size)));
    }
    p
}

#[test]
fn only_proven_joint_ranges_up_to_sixteen_cases_expand() {
    let mut p = grid();
    p.goals
        .push(goal(p.preconditions.clone(), grid_cell(2, 1, 0)));
    let text = encoding::module(&p, &Plan::default()).unwrap();
    assert!(text.contains("(0 ≤ x0) × (x0 < 3) × (0 ≤ x1) × (x1 < 2)"));
    assert_eq!(text.matches(" × (◌≡◌").count(), 6);
    for r in 0..3 {
        for c in 0..2 {
            let pair = format!(" × (◌≡◌ {{A = ℕ}} x0 {r} → ◌≡◌ {{A = ℕ}} x1 {c} → ");
            assert_eq!(text.matches(&pair).count(), 1);
        }
    }
    let lo = Int(0).binary(Le, Var(1));
    let hi = Var(1).binary(Lt, Int(2));
    for other in [
        vec![lo.clone()],
        vec![hi.clone()],
        vec![lo.clone(), hi.binary(Or, Var(1).binary(Eq, Int(2)))],
        vec![lo, Var(1).binary(Lt, Int(6))],
    ] {
        p.goals[0].facts.truncate(2);
        p.goals[0].facts.extend(other);
        let text = encoding::module(&p, &Plan::default()).unwrap();
        assert_eq!(text.matches(" × (◌≡◌").count(), 3);
        assert!(!text.contains(" × (0 ≤ x1)"));
    }
}

#[test]
#[ignore = "requires built AnTT"]
fn every_joint_case_is_rechecked_and_its_mutation_is_refused() {
    let mut p = grid();
    for r in 0..3 {
        for c in 0..2 {
            p.goals
                .push(goal(p.preconditions.clone(), grid_cell(r, c, 0)));
        }
    }
    let antt = tools();
    let dest = tempfile::tempdir().unwrap();
    assert!(
        prove(&p, &antt, Some(dest.path()), LIMIT)
            .unwrap()
            .is_empty()
    );
    recheck(&antt, dest.path(), LIMIT).unwrap();
    for r in 0..3 {
        for c in 0..2 {
            p.goals
                .push(goal(p.preconditions.clone(), grid_cell(r, c, 1)));
        }
    }
    assert_eq!(
        prove(&p, &antt, None, LIMIT).unwrap(),
        vec![6, 7, 8, 9, 10, 11]
    );
}

#[test]
#[ignore = "requires built AnTT"]
fn finite_cases_recheck_as_one_goal_and_catch_both_endpoint_mutations() {
    let mut p = Problem::default();
    let i = p.fresh("which", Sort::Int);
    let bounds = vec![Int(0).binary(Le, i.clone()), i.clone().binary(Lt, Int(4))];
    p.preconditions = bounds.clone();
    p.goals.push(goal(bounds.clone(), lookup(0, 3)));
    let dest = tempfile::tempdir().unwrap();
    let antt = tools();
    assert!(
        prove(&p, &antt, Some(dest.path()), LIMIT)
            .unwrap()
            .is_empty()
    );
    recheck(&antt, dest.path(), LIMIT).unwrap();
    p.goals.push(goal(bounds.clone(), lookup(1, 3)));
    p.goals.push(goal(bounds.clone(), lookup(0, 3)));
    p.goals.push(goal(bounds, lookup(0, 1)));
    assert_eq!(prove(&p, &antt, None, LIMIT).unwrap(), vec![1, 3]);
}

#[test]
#[ignore = "requires built AnTT"]
fn conditional_comparisons_cover_both_arms_in_both_operand_positions() {
    let mut p = Problem::default();
    let x = p.fresh("byte", Sort::Int);
    let facts = vec![Int(0).binary(Le, x.clone()), x.clone().binary(Le, Int(255))];
    let choice = |a, b| x.clone().binary(Lt, Int(128)).ite(Int(a), Int(b));
    let lower = |a, b| goal(facts.clone(), choice(a, b).binary(Le, x.clone()));
    let upper = |a, b| goal(facts.clone(), x.clone().binary(Lt, choice(a, b)));
    p.preconditions = facts.clone();
    p.goals = vec![lower(0, 128), upper(128, 256)];
    let text = encoding::module(&p, &Plan::default()).unwrap();
    assert!(text.contains("(x0 < 128 → 0 ≤ x0) × (128 ≤ x0 → 128 ≤ x0)"));
    assert!(text.contains("(x0 < 128 → x0 < 128) × (128 ≤ x0 → x0 < 256)"));
    let antt = tools();
    let dest = tempfile::tempdir().unwrap();
    assert!(
        prove(&p, &antt, Some(dest.path()), LIMIT)
            .unwrap()
            .is_empty()
    );
    recheck(&antt, dest.path(), LIMIT).unwrap();
    p.goals.extend([
        lower(1, 128),
        lower(0, 129),
        upper(127, 256),
        upper(128, 255),
    ]);
    assert_eq!(prove(&p, &antt, None, LIMIT).unwrap(), vec![2, 3, 4, 5]);
}

#[test]
fn nested_comparisons_split_repeated_tests_once_and_keep_large_choices_symbolic() {
    let mut p = Problem::default();
    let x = p.fresh("value", Sort::Int);
    let cond = |k| x.clone().binary(Lt, Int(k));
    let choice = |k| cond(k).ite(Int(10), Int(20));
    let same = choice(5).binary(Add, Int(3)).binary(Le, choice(5));
    let different = choice(5).binary(Le, choice(6));
    let mut chain = x.clone();
    for k in 1..=8 {
        chain = cond(k).ite(chain, Int(k));
    }
    let large = chain.binary(Le, x.clone());
    let make = |c| goal(vec![Int(0).binary(Le, x.clone())], c);
    p.goals = vec![make(same), make(different), make(large)];
    let src = encoding::module(&p, &Plan::default()).unwrap();
    let products = |name: &str| {
        src.lines()
            .find(|l| l.starts_with(name))
            .unwrap()
            .matches('×')
            .count()
    };
    assert_eq!(products("goal0 :"), 1);
    assert_eq!(products("goal1 :"), 3);
    assert_eq!(products("goal2 :"), 0);
    let line = src.lines().find(|l| l.starts_with("goal2 :")).unwrap();
    for k in 1..=8 {
        assert!(
            line.contains(&format!("({k} - ")) || line.contains(&format!("+ 1) - {k})")),
            "{line}"
        );
    }
}

#[test]
fn reflection_changes_only_the_selected_polynomial_proof_body() {
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let y = p.fresh("y", Sort::Int);
    let lhs = x
        .clone()
        .binary(Sub, y.clone())
        .binary(Mul, x.clone().binary(Add, y.clone()));
    let rhs = x
        .clone()
        .binary(Mul, x.clone())
        .binary(Sub, y.clone().binary(Mul, y.clone()));
    let identity = lhs.clone().binary(Eq, rhs.clone());
    assert_eq!(
        encoding::fallback(&goal(vec![], identity.clone())),
        Some(Reflection::Ring)
    );
    for invalid in [
        x.clone().binary(Eq, y.clone()),
        lhs.clone().binary(Lt, rhs.clone()),
        lhs.clone().binary(Eq, x.clone().binary(NatSub, y.clone())),
        lhs.clone().binary(Eq, x.clone().binary(Div, y.clone())),
        lhs.clone().binary(Eq, x.clone().binary(Rem, y.clone())),
        lhs.clone()
            .binary(Eq, x.clone().binary(Lt, y.clone()).ite(x, y)),
    ] {
        assert_ne!(
            encoding::fallback(&goal(vec![], invalid.clone())),
            Some(Reflection::Ring),
            "{invalid:?}"
        );
    }
    p.goals.push(goal(vec![], Bool(true)));
    p.goals.push(goal(vec![], identity));
    let fast = encoding::module(&p, &Plan::default()).unwrap();
    let reflected = encoding::module(
        &p,
        &Plan {
            tactic: Some(Reflection::Ring),
            goals: vec![1],
        },
    )
    .unwrap();
    for line in fast
        .lines()
        .filter(|line| line.starts_with("goal0 ") || line.starts_with("goal1 : "))
    {
        assert!(reflected.contains(line), "{line}");
    }
    assert_eq!(reflected.matches("= ring ").count(), 1);
    assert!(reflected.contains("goal1 x0 n0 x1 n1 = ring ⦃T = ℕ_setting⦄ (reify atoms) tt"));
}

#[test]
fn ordered_retry_requires_balanced_degrees_small_premises_and_homogeneous_refusals() {
    let x = Var(0);
    let y = Var(1);
    let square = x.clone().binary(Mul, x.clone());
    let other = y.clone().binary(Mul, y.clone());
    let range = Int(0).binary(Le, x.clone());
    let order = x.clone().binary(Le, y.clone());
    let estimate = square.clone().binary(Le, other.clone());
    let sum = x.clone().binary(Add, y.clone());
    let power = |k| (1..k).fold(sum.clone(), |acc, _| acc.binary(Mul, sum.clone()));
    let mut p = task(vec![
        goal(vec![order.clone()], estimate.clone()),
        goal(vec![range.clone()], estimate.clone()),
        goal(vec![order.clone()], square.clone().binary(Le, Int(42))),
        goal(
            vec![order.clone()],
            square.clone().binary(Eq, other.clone()),
        ),
        goal(vec![order.clone()], power(7).binary(Le, power(7))),
        goal(vec![order.clone()], power(6).binary(Le, power(6))),
        goal(
            vec![
                order.clone(),
                x.clone().binary(Rem, Int(3)).binary(Le, Int(2)),
            ],
            estimate.clone(),
        ),
        goal(vec![order.clone(); 17], estimate.clone()),
        goal(vec![order.clone(); 16], estimate.clone()),
    ]);
    p.fresh("x", Sort::Int);
    p.fresh("y", Sort::Int);
    for refused in [
        vec![],
        vec![1],
        vec![2],
        vec![5],
        vec![6],
        vec![7],
        vec![0, 1],
        vec![0, 3],
        vec![0, 4],
        vec![3, 4],
    ] {
        assert_eq!(Plan::retry(&p, &refused), None, "{refused:?}");
    }
    assert_eq!(Plan::retry(&p, &[0, 8]), Some(Reflection::Nlinarith));
    assert_eq!(Plan::retry(&p, &[4]), Some(Reflection::Linarith));
    let original = encoding::module(&p, &Plan::default()).unwrap();
    for (i, solver) in [(0, Reflection::Nlinarith), (4, Reflection::Linarith)] {
        let reflected = encoding::module(
            &p,
            &Plan {
                tactic: Some(solver),
                goals: vec![i],
            },
        )
        .unwrap();
        for line in original
            .lines()
            .filter(|line| line.starts_with("goal") && !line.starts_with(&format!("goal{i} x")))
        {
            assert!(reflected.contains(line), "{line}");
        }
        assert!(reflected.contains(&format!(
            "{} (over L & h0) (reify atoms) found tt",
            solver.name()
        )));
    }
}

#[test]
#[cfg(unix)]
fn distinguishes_exhaustion_from_elaborator_and_protocol_faults() {
    use std::os::unix::process::ExitStatusExt;
    let script = Script::default();
    let mut out = Output {
        status: std::process::ExitStatus::from_raw(3 << 8),
        stdout: vec![],
        stderr: vec![],
    };
    let exhausted = |e: anyhow::Error| e.to_string().contains("limit exceeded");
    assert!(exhausted(checked_listing(&out, &script, 1).unwrap_err()));
    assert!(!exhausted(report(&out, 1, &script).unwrap_err()));
    out.stderr = b"antt: out of room: this process holds too much memory".to_vec();
    assert!(exhausted(report(&out, 1, &script).unwrap_err()));
    out.stderr.clear();
    for (verdict, limit) in [
        ("out-of-memory", true),
        ("out-of-stack", true),
        ("memory-limit", true),
        ("step-limit", true),
        ("rejected:elaborator-bug", false),
        ("body-not-handed", false),
        ("accepted", false),
    ] {
        out.stdout = serde_json::to_vec(&json!({
            "exit_status":3, "caught":[], "started_over":false,
            "cache_write_failure":null, "verdict":verdict
        }))
        .unwrap();
        assert_eq!(
            exhausted(report(&out, 1, &script).unwrap_err()),
            limit,
            "{verdict}"
        );
    }
}

#[test]
fn core_rejects_extra_axioms_truncated_evidence_and_skipped_modules_on_exit_zero() {
    let script = Script::default();
    let listing = format!(
        "kernel: proved\n\".\": 2 modules checked; not checked: 0 files with statements alone, \
         0 second files with the same items;\nchecked: 61 items\n\
         native extensions enabled: nat; items that took an answer from native code: 3\n\n\
         -- content hash of \"Prim.Native.Nat.ℕ\": {0}\n\
         -- content hash of the statement of \"provably.goal0\": {0}; 0 level parameters\n\
         -- it rests on 10 other items; items that took an answer from native code: 2; axioms: none\npassed\n",
        "1".repeat(64)
    );
    let parse = |message: &str| {
        checked_listing(
            &Output {
                status: Default::default(),
                stdout: message.as_bytes().to_vec(),
                stderr: vec![],
            },
            &script,
            1,
        )
    };
    assert!(parse(&listing).is_ok());
    for (from, to) in [
        ("kernel: proved", "kernel: new"),
        ("2 modules", "1 modules"),
        ("0 files with statements", "1 files with statements"),
        ("0 second files", "1 second files"),
        (
            "native extensions enabled: nat;",
            "native extensions enabled: nat, char;",
        ),
        ("provably.goal0", "provably.goal1"),
        ("axioms: none", "axioms: unchecked.axiom"),
        (
            "passed",
            "-- it rests on 1 item; axioms: unchecked.axiom\npassed",
        ),
        ("passed", ""),
    ] {
        assert!(parse(&listing.replace(from, to)).is_err(), "{from}");
    }
}

#[test]
#[ignore = "requires built AnTT"]
fn real_step_limits_never_pass_or_become_counterexamples() {
    let p = task(vec![goal(vec![], Bool(true))]);
    let antt = tools();
    let attempt = solve(&p, &antt, LIMIT).unwrap();
    assert!(attempt.refused.is_empty());
    let dir = attempt.project.path();
    let fresh = tempfile::tempdir().unwrap();
    let limited = run(
        Command::new(antt.join("target/release/antt"))
            .current_dir(dir)
            .env("ANTT_CACHE_DIR", fresh.path().canonicalize().unwrap())
            .args([
                "report",
                "--declared",
                "--step-limit",
                "1",
                "-j",
                "1",
                "src",
            ]),
        LIMIT,
    )
    .unwrap();
    assert!(
        report(&limited, 1, &attempt.script)
            .unwrap_err()
            .to_string()
            .contains("limit exceeded (step-limit)")
    );
    let limited = run(
        Command::new(antt.join("target/release/antt-core"))
            .current_dir(dir.join("core"))
            .args([
                "--allow-native-ext",
                "nat",
                "--kernel",
                "proved",
                "--step-limit",
                "1",
                ".",
            ]),
        LIMIT,
    )
    .unwrap();
    assert!(
        checked_listing(&limited, &attempt.script, 1)
            .unwrap_err()
            .to_string()
            .contains("limit exceeded")
    );
}

fn independent_problems() -> Vec<Problem> {
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let bounds = vec![Int(0).binary(Le, x.clone()), x.clone().binary(Eq, Int(3))];
    p.goals
        .push(goal(bounds.clone(), x.clone().binary(Lt, Int(4))));
    p.goals
        .push(goal(bounds, x.clone().binary(Mul, x).binary(Eq, Int(9))));

    // Same variable name and index, different domain and hypotheses.
    let mut q = Problem::default();
    let x = q.fresh("x", Sort::Int);
    q.goals.push(goal(
        vec![x.clone().binary(Eq, Int(-2))],
        x.binary(Lt, Int(0)),
    ));

    let mut r = Problem::default();
    let x = r.fresh("x", Sort::Bool);
    r.goals
        .push(goal(vec![], x.clone().binary(Or, x.clone().negate())));
    r.goals.push(goal(vec![x.clone()], x));
    vec![p, q, r]
}

#[test]
fn batch_assigns_every_goal_once_and_preserves_scopes_and_statements() {
    let plan = Plan::default();
    let problems = independent_problems();
    let refs = problems.iter().collect::<Vec<_>>();
    assert_eq!(
        encoding::candidates(&refs[0].goals[0]),
        ["simp h1", "omega", "grind"]
    );
    let combined = encoding::encode(&refs, &plan).unwrap();
    assert_eq!(combined.owners, [(0, 0), (0, 1), (1, 0), (2, 0), (2, 1)]);
    for (i, &(owner, local)) in combined.owners.iter().enumerate() {
        let single = encoding::module(refs[owner], &plan).unwrap();
        let name = format!("goal{local} ");
        for line in single.lines().filter(|line| line.starts_with(&name)) {
            assert!(
                combined
                    .source
                    .contains(&line.replacen(&name, &format!("goal{i} "), 1))
            );
        }
    }
    assert!(encoding::encode(&[], &plan).is_err());
    assert!(encoding::encode(&[refs[0], &Problem::default()], &plan).is_err());
    let invalid = task(vec![goal(vec![Var(0)], Bool(true))]);
    assert!(encoding::encode(&[refs[2], &invalid], &plan).is_err());
    let reflection = Plan {
        tactic: Some(Reflection::Ring),
        goals: vec![1],
    };
    assert!(encoding::encode(&refs, &reflection).is_err());
}

#[test]
#[ignore = "requires built AnTT"]
fn kernel_statement_hashes_match_in_batches_and_isolated_checks() {
    let antt = tools();
    let problems = independent_problems();
    let refs = problems.iter().collect::<Vec<_>>();
    let hashes = |group: &[&Problem]| {
        let plan = Plan::default();
        let encoding::Encoded { source, owners } = encoding::encode(group, &plan).unwrap();
        let script = Script { source, plan };
        let dir = tempfile::tempdir().unwrap();
        let count = owners.len();
        assert!(
            check(&antt, dir.path(), &script, count, LIMIT)
                .unwrap()
                .is_empty()
        );
        let checked = core(&antt, &dir.path().join("core"), &script, count, LIMIT).unwrap();
        let result = checked
            .text
            .lines()
            .filter(|line| line.starts_with("-- content hash of the statement of "))
            .map(|line| line.split_once(": ").unwrap().1.to_string())
            .collect::<Vec<_>>();
        assert_eq!(result.len(), count);
        result
    };
    let individual = refs.iter().flat_map(|p| hashes(&[*p])).collect::<Vec<_>>();
    assert_eq!(hashes(&refs), individual);
}

#[test]
#[ignore = "requires built AnTT"]
fn partial_batches_keep_failures_local_and_recheck_the_rest() {
    let antt = tools();
    let problems = independent_problems();
    let mut wrong_sign = problems[1].clone();
    wrong_sign.goals[0].claim = Int(0).binary(Le, Var(0));
    let mut mistakes = problems[0].clone();
    mistakes.goals.push(goal(vec![], Int(0).binary(Le, Var(0))));
    mistakes.goals.push(goal(vec![], Int(0).binary(Lt, Int(1))));
    mistakes.goals.push(goal(vec![], Bool(false)));
    let group = [
        &problems[0],
        &wrong_sign,
        &problems[1],
        &mistakes,
        &problems[2],
    ];
    let expected = vec![vec![], vec![0], vec![], vec![2, 4], vec![]];
    assert_eq!(batch(&group, &antt, LIMIT).unwrap(), expected);
    assert_eq!(
        batch(&[&mistakes, &wrong_sign], &antt, LIMIT).unwrap(),
        [vec![2, 4], vec![0]]
    );
    assert!(batch(&[&problems[0], &Problem::default()], &antt, LIMIT).is_err());
}

#[test]
#[cfg(unix)]
#[ignore = "requires built AnTT"]
fn a_partial_refusal_cannot_bypass_the_other_functions_core_check() {
    use std::os::unix::fs::symlink;
    let antt = tools();
    let missing = tempfile::tempdir().unwrap();
    let bin = missing.path().join("target/release");
    fs::create_dir_all(&bin).unwrap();
    symlink(antt.join("target/release/antt"), bin.join("antt")).unwrap();
    symlink(antt.join("lib"), missing.path().join("lib")).unwrap();
    // The real elaborator is present. Deliberately omit the second checker.
    let good = task(vec![goal(vec![], Bool(true))]);
    let bad = task(vec![goal(vec![], Bool(false))]);
    for group in [vec![&good], vec![&good, &bad], vec![&bad, &good]] {
        let error = batch(&group, missing.path(), LIMIT).unwrap_err();
        assert!(error.to_string().contains("antt-core"), "{error}");
    }
}

#[test]
fn misplaced_summaries_and_conflicting_transitive_digests_are_rejected() {
    let header =
        "12 items\nnative extensions enabled: nat; items that took an answer from native code: 1";
    let statement = |goal, digit: &str| {
        format!(
            "-- built in\n-- content hash of \"Prim.Native.Nat.ℕ\": {}\n\
         -- content hash of the statement of \"provably.goal{goal}\": {}; 0 level parameters",
            digit.repeat(64),
            "b".repeat(64)
        )
    };
    let end =
        "-- it rests on 2 other items; items that took an answer from native code: 1; axioms: none";
    let parse = |s: &str| provenance::parse(&format!("{header}\n\n{s}\npassed\n"), 2);
    let a = statement(0, "0");
    let b = statement(1, "0");
    let conflict = statement(1, "1");
    assert!(parse(&format!("{a}\n{end}\n\n{b}\n{end}")).is_ok());
    for body in [
        format!("{a}\n{end}\n{end}\n\n{b}"),
        format!("{a}\n\n{b}\n{end}\n{end}"),
        format!("{a}\n{end}\n\n{conflict}\n{end}"),
        format!("{b}\n{end}\n\n{a}\n{end}"),
        format!("{a}\n{end}\n\n{a}\n{end}"),
        format!("{a}\n{end}\n\n{b}\n{end}\n\nadditional"),
    ] {
        assert!(parse(&body).is_err(), "{body}");
    }
}
