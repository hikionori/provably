use super::*;
use serde_json::json;
use tempfile::TempDir;

fn workspace() -> Result<(TempDir, Options)> {
    let dir = tempfile::Builder::new()
        .prefix("provably cargo ")
        .tempdir()?;
    let write = |name: &str, text: &str| -> Result<()> {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, text)?;
        Ok(())
    };
    write(
        "Cargo.toml",
        r#"[workspace]
members = ["math", "ui"]
default-members = ["math"]
resolver = "3"

[workspace.metadata.provably]
timeout-ms = 50
jobs = 2
"#,
    )?;
    write(
        "math/Cargo.toml",
        r#"[package]
name = "checked-math"
version = "0.1.0"
edition = "2024"

[features]
default = ["normal"]
normal = []
strict = []

[package.metadata.provably]
max-steps = 100
jobs = 1

[[bin]]
name = "math-cli"
path = "src/run.rs"
required-features = ["strict"]
"#,
    )?;
    write(
        "math/src/lib.rs",
        r#"mod nested;
#[cfg(feature = "strict")]
pub fn strict_only(x: u8) -> u8 { nested::calculate(x) }
#[cfg(not(feature = "strict"))]
pub fn normal_only(x: u8) -> u8 { nested::calculate(x) }
"#,
    )?;
    write("math/src/nested.rs", "pub fn calculate(x: u8) -> u8 { x }")?;
    write(
        "math/src/run.rs",
        "fn main() { checked_math::strict_only(1); }",
    )?;
    write(
        "ui/Cargo.toml",
        r#"[package]
name = "ui"
version = "0.1.0"
edition = "2024"

[dependencies]
checked-math = { path = "../math", features = ["strict"] }
"#,
    )?;
    write(
        "ui/src/main.rs",
        "#[cfg(enabled)] fn main() { checked_math::strict_only(3); }",
    )?;
    write(
        "ui/build.rs",
        r#"fn main() { println!("cargo:rustc-cfg=enabled"); }"#,
    )?;
    let options = Options {
        manifest_path: Some(dir.path().join("Cargo.toml")),
        ..Options::default()
    };
    Ok((dir, options))
}

#[test]
fn selected_member_uses_its_overrides_and_implicit_targets() -> Result<()> {
    let (dir, opts) = workspace()?;
    let p = discover(&opts)?;
    assert_eq!(p.root, dir.path().canonicalize()?);
    assert_eq!(p.root, workspace_root(&opts)?);
    assert_eq!(p.config.max_steps, Some(100));
    assert_eq!(p.config.timeout_ms, Some(50));
    assert_eq!(p.config.jobs, Some(1));
    assert_eq!(p.targets.len(), 1);
    assert_eq!(p.targets[0].package, "checked-math");
    assert_eq!(p.targets[0].features, ["default", "normal"]);
    Ok(())
}

#[test]
fn unified_features_activate_a_required_binary() -> Result<()> {
    let (_dir, mut opts) = workspace()?;
    opts.workspace = true;
    let p = discover(&opts)?;
    let names: Vec<_> = p.targets.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["math-cli", "checked_math", "ui"]);
    assert_eq!(p.config.jobs, Some(2));
    assert_eq!(p.config.max_steps, None);
    assert!(p.targets[1].features.iter().any(|s| s == "strict"));
    Ok(())
}

#[test]
fn roots_exclude_library_dependencies_and_build_scripts() -> Result<()> {
    let (_dir, mut opts) = workspace()?;
    opts.package = Some("ui".to_owned());
    let p = discover(&opts)?;
    assert_eq!(p.targets.len(), 1);
    assert_eq!(p.targets[0].kind, "bin");
    assert_eq!(p.targets[0].name, "ui");
    Ok(())
}

#[test]
fn explicitly_requested_binary_requires_the_correct_features() -> Result<()> {
    let (_dir, mut opts) = workspace()?;
    opts.bin = Some("math-cli".to_owned());
    assert!(discover(&opts).unwrap_err().to_string().contains("strict"));
    opts.features.push("checked-math/strict".to_owned());
    opts.no_default_features = true;
    let p = discover(&opts)?;
    assert_eq!(p.targets.len(), 1);
    assert_eq!(p.targets[0].features, ["strict"]);
    opts.features.clear();
    opts.all_features = true;
    assert_eq!(discover(&opts)?.targets.len(), 1);
    Ok(())
}

#[test]
fn missing_or_ambiguous_requests_never_succeed() -> Result<()> {
    let (_dir, base) = workspace()?;
    for opts in [
        Options {
            package: Some("missing".into()),
            ..base.clone()
        },
        Options {
            package: Some("checked-*".into()),
            ..base.clone()
        },
        Options {
            target: Some("x86_64-unknown-linux-gnu.json".into()),
            ..base.clone()
        },
        Options {
            bin: Some("missing".into()),
            ..base.clone()
        },
        Options {
            features: vec!["missing".into()],
            ..base.clone()
        },
        Options {
            lib: true,
            bin: Some("math-cli".into()),
            ..base.clone()
        },
        Options {
            workspace: true,
            package: Some("ui".into()),
            ..base
        },
    ] {
        assert!(discover(&opts).is_err(), "accepted {opts:?}");
    }
    Ok(())
}

#[test]
fn locked_does_not_silently_create_a_lock_file() -> Result<()> {
    let (dir, mut opts) = workspace()?;
    opts.locked = true;
    assert!(discover(&opts).is_err());
    assert!(!dir.path().join("Cargo.lock").exists());
    opts.locked = false;
    discover(&opts)?;
    opts.locked = true;
    discover(&opts)?;
    Ok(())
}

#[test]
fn invalid_or_zero_limits_are_diagnostics() {
    for settings in [
        json!({"jobs":0}),
        json!({"timeout-ms":0}),
        json!({"max-steps":0}),
        json!({"timeout-ms":-1}),
        json!({"jobs":"2"}),
        json!({"timeout":1}),
    ] {
        assert!(Config::read(&json!({"provably":settings})).is_err());
    }
}

#[test]
fn incomplete_builds_or_mismatched_evidence_are_rejected() -> Result<()> {
    assert!(artifacts(b"").is_err());
    assert!(artifacts(br#"{"reason":"build-finished","success":false}"#).is_err());
    let (dir, mut opts) = workspace()?;
    opts.target = Some("x86_64-unknown-linux-gnu".into());
    let p = discover(&opts)?;
    let target = &p.targets[0];
    let mut art = Artifact {
        filenames: vec![],
        package_id: target.package_id.clone(),
        manifest_path: target.manifest.clone(),
        target: CargoTarget {
            name: target.name.clone(),
            src_path: target.src.clone(),
            kind: target.kinds.clone(),
        },
        features: target.features.clone(),
        fresh: true,
    };
    let reject = |a: &Artifact| {
        target
            .capture(dir.path(), std::slice::from_ref(a))
            .unwrap_err()
            .to_string()
    };
    assert!(reject(&art).contains("planned features"));
    art.fresh = false;
    assert!(reject(&art).contains("capture"));
    art.features.push("stale".to_owned());
    assert!(reject(&art).contains("planned features"));
    art.features.pop();
    let captured = dir.path().join(&target.package).join("lib.json");
    fs::create_dir_all(captured.parent().unwrap())?;
    let mut krate = Crate {
        source: target.src.display().to_string(),
        name: "wrong_name".to_owned(),
        version: crate::mir_data::VERSION,
        pointer_width: 64,
        target: "x86_64-unknown-linux-gnu".into(),
        host_target: true,
        linkage: Default::default(),
        bodies: vec![],
        adts: vec![],
    };
    fs::write(&captured, serde_json::to_vec(&krate)?)?;
    assert!(reject(&art).contains("crate name"));
    krate.name.clone_from(&target.name);
    krate.source = target.manifest.display().to_string();
    fs::write(&captured, serde_json::to_vec(&krate)?)?;
    assert!(reject(&art).contains("root differs"));
    krate.source = target.src.display().to_string();
    krate.target = "i686-unknown-linux-gnu".to_owned();
    fs::write(&captured, serde_json::to_vec(&krate)?)?;
    assert!(reject(&art).contains("differs from requested --target"));
    Ok(())
}

#[test]
#[ignore = "requires the pinned compiler driver"]
fn real_capture_binds_module_edits_cfg_and_build_scripts() -> Result<()> {
    let (dir, mut opts) = workspace()?;
    let p = discover(&opts)?;
    let before = compile(&opts, &p)?;
    let bodies = &before[0].bodies;
    assert!(bodies.iter().any(|b| b.name.ends_with("nested::calculate")));
    assert!(bodies.iter().any(|b| b.name.ends_with("normal_only")));
    assert!(!bodies.iter().any(|b| b.name.ends_with("strict_only")));
    assert_eq!(before, compile(&opts, &p)?);
    let nested = dir.path().join("math/src/nested.rs");
    // Even an edit with identical byte length and file timestamp must be visible.
    let stamp = fs::metadata(&nested)?.modified()?;
    fs::write(&nested, "pub fn calculate(x: u8) -> u8 { 0 }")?;
    fs::File::open(&nested)?.set_modified(stamp)?;
    assert_ne!(before, compile(&opts, &p)?);
    opts.workspace = true;
    let workspace = discover(&opts)?;
    let crates = compile(&opts, &workspace)?;
    assert_eq!(crates.len(), 3);
    assert!(
        crates[1]
            .bodies
            .iter()
            .any(|b| b.name.ends_with("strict_only"))
    );
    fs::write(nested, "pub fn calculate(x: u8) -> u8 { false }")?;
    assert!(compile(&opts, &workspace).is_err());
    Ok(())
}

#[test]
#[ignore = "requires the pinned compiler driver"]
fn proc_macro_checked_as_member_and_built_as_dependency() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let manifest = root.join("Cargo.toml");
    fs::create_dir_all(root.join("src"))?;
    fs::create_dir_all(root.join("markers/src"))?;
    fs::write(
        &manifest,
        r#"[workspace]
members = ["markers"]
[package]
name = "consumer"
version = "0.1.0"
edition = "2024"
[dependencies]
markers = { path = "markers" }
"#,
    )?;
    fs::write(
        root.join("markers/Cargo.toml"),
        r#"[package]
name = "markers"
edition = "2024"
version = "0.1.0"
[lib]
proc-macro = true
"#,
    )?;
    fs::write(
        root.join("markers/src/lib.rs"),
        r#"use proc_macro::TokenStream;
#[proc_macro_attribute]
pub fn identity(_: TokenStream, item: TokenStream) -> TokenStream { item }
"#,
    )?;
    fs::write(
        root.join("src/lib.rs"),
        "#[markers::identity] pub fn ok() -> u8 { 42 }",
    )?;
    let opts = Options {
        workspace: true,
        manifest_path: Some(manifest),
        ..Options::default()
    };
    let crates = compile(&opts, &discover(&opts)?)?;
    assert_eq!(crates.len(), 2);
    assert!(crates[0].bodies.iter().any(|b| b.name.ends_with("ok")));
    assert!(
        crates[1]
            .bodies
            .iter()
            .any(|b| b.name.ends_with("identity"))
    );
    Ok(())
}

#[test]
#[ignore = "requires the pinned compiler driver"]
fn only_link_to_matching_compiler_metadata_from_this_selection() -> Result<()> {
    let (_dir, mut opts) = workspace()?;
    opts.workspace = true;
    let p = discover(&opts)?;
    let captures = compile(&opts, &p)?;
    let mut targets = captures
        .into_iter()
        .map(|c| (c.name.clone(), c))
        .collect::<Vec<_>>();
    let linked = linkage::resolve(&targets)?;
    for caller in [0, 2] {
        assert_eq!(linked[caller].len(), 1);
        let (idx, name) = linked[caller].values().next().unwrap();
        assert_eq!(*idx, 1);
        assert_eq!(name, "strict_only");
    }
    assert!(linked[1].is_empty());
    let mut duplicate = targets.clone();
    duplicate.push(targets[1].clone());
    assert!(linkage::resolve(&duplicate).is_err());

    let good = targets[1].1.clone();
    targets[1].1.pointer_width = 32;
    assert!(linkage::resolve(&targets).is_err());
    targets[1].1 = good.clone();
    targets[1].1.linkage.svh = "stale".to_owned();
    assert!(linkage::resolve(&targets).is_err());
    targets[1].1 = good.clone();
    targets[1].1.linkage.rmeta = Some("different.rmeta".into());
    assert!(
        linkage::resolve(&targets)?
            .iter()
            .all(linkage::Imports::is_empty)
    );
    targets[1].1 = good.clone();
    targets[1].1.linkage.exports.clear();
    assert!(
        linkage::resolve(&targets)?
            .iter()
            .all(linkage::Imports::is_empty)
    );
    targets[1].1 = good;
    targets[0]
        .1
        .linkage
        .imports
        .values_mut()
        .next()
        .unwrap()
        .signature[0] = crate::mir_data::Ty::Bool;
    assert!(linkage::resolve(&targets).is_err());
    Ok(())
}
