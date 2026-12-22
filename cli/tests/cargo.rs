//! Full Cargo + proc macro + compiler + solver boundary. Run with --include-ignored.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const BANK: &str = r#"use provably::prelude::*;

#[requires(amount <= balance)]
#[ensures(result + amount == balance)]
pub fn withdraw(balance: u64, amount: u64) -> u64 { balance - amount }

#[ensures(result == x)]
pub fn leaf(x: u8) -> u8 { x }

#[ensures(result == x)]
pub fn via(x: u8) -> u8 { leaf(x) }
"#;

struct Workspace {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
    cli_bin: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        // The cache intentionally keys on the verifier executable bytes.
        // Pin this executable inode across concurrent rebuilds. A copy opens
        // a writable descriptor which can race another test's fork and cause
        // ETXTBSY before it execs. Stage beside the binary so the hard link
        // also works when the system temp directory is on a different device.
        let built = Path::new(env!("CARGO_BIN_EXE_cargo-provably"));
        let cli_bin = tempfile::tempdir_in(built.parent().unwrap()).unwrap();
        fs::hard_link(built, cli_bin.path().join("cargo-provably")).unwrap();
        let root = tmp.path().join("sample workspace");
        let cache = tmp.path().join("user-cache");
        let write = |file: &str, source: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        };
        let lib = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        write(
            "Cargo.toml",
            r#"[workspace]
members = ["ledger", "client"]
default-members = ["ledger"]
resolver = "3"

[workspace.metadata.provably]
jobs = 2
max-steps = 256
timeout-ms = 120000
"#,
        );
        for pkg in ["ledger", "client"] {
            let extra = if pkg == "client" {
                r#"[[bin]]
name = "dormant"
path = "src/optional.rs"
required-features = ["strict"]
"#
            } else {
                ""
            };
            write(
                &format!("{pkg}/Cargo.toml"),
                &format!(
                    r#"[package]
name = "{pkg}"
version = "0.1.0"
edition = "2024"

[dependencies]
provably = {{ path = {lib:?} }}

[features]
strict = []
{extra}"#
                ),
            );
        }
        write(
            "ledger/src/lib.rs",
            r#"pub mod bank;
#[cfg(feature = "strict")]
#[provably::ensures(result == x)]
pub fn gated(x: u8) -> u8 { 0 }
"#,
        );
        write("ledger/src/bank.rs", BANK);
        write(
            "client/src/main.rs",
            r#"fn main() { assert_eq!(leaf(1), 1) }
#[provably::ensures(result == x)]
fn leaf(x: u8) -> u8 { x }
"#,
        );
        write(
            "client/src/optional.rs",
            r#"fn main() {}
#[provably::ensures(result == x)]
fn optional(x: u16) -> u16 { x }
"#,
        );
        Self {
            _tmp: tmp,
            cli_bin,
            root,
            cache,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(self.cli_bin.path().join("cargo-provably"));
        cmd.arg("provably")
            .current_dir(&self.root)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("XDG_CACHE_HOME", &self.cache);
        cmd
    }

    fn check(&self, args: &[&str], success: bool) -> Vec<Value> {
        Self::check_with(&mut self.command(), args, success)
    }

    fn check_with(cmd: &mut Command, args: &[&str], success: bool) -> Vec<Value> {
        let out = cmd
            .args(["check", "--format", "json", "--backend", "z3"])
            .args(args)
            .output()
            .unwrap();
        let log = output(&out);
        assert_eq!(out.status.success(), success, "{args:?} {log}");
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{log}"));
        assert_eq!(doc["schema_version"], 1);
        let rows = doc["results"].as_array().unwrap();
        assert!(!rows.is_empty(), "{log}");
        assert_eq!(
            rows.iter().all(|r| r["status"] == "Proven"),
            success,
            "{log}"
        );
        rows.clone()
    }
}

fn output(out: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn report<'a>(rows: &'a [Value], suffix: &str) -> &'a Value {
    rows.iter()
        .find(|r| r["function"].as_str().unwrap().ends_with(suffix))
        .unwrap_or_else(|| panic!("{suffix} not in {rows:?}"))
}

#[test]
#[ignore = "requires the pinned driver and Z3"]
fn cache_rechecks_dependencies_and_tracks_mutated_modules() {
    let mut ws = Workspace::new();
    let first = ws.check(&[], true);
    assert_eq!(first.len(), 3);
    assert!(first.iter().all(|r| r["cached"] == false));
    let warm = ws.check(&["--locked"], true);
    assert!(warm.iter().all(|r| r["cached"] == true), "{warm:?}");
    let fresh = ws.check(&["--no-cache", "--function", "bank::withdraw"], true);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0]["cached"], false);
    let bank = ws.root.join("ledger/src/bank.rs");
    fs::write(&bank, BANK.replace("balance - amount", "0")).unwrap();
    let changed = ws.check(&[], false);
    assert_eq!(report(&changed, "::withdraw")["cached"], false);
    assert_eq!(report(&changed, "::via")["cached"], true);
    fs::write(&bank, BANK.replace("{ x }", "{ 0 }")).unwrap();
    let failed = ws.check(&["--function", "via"], false);
    assert_eq!(report(&failed, "::via")["status"], "Blocked");
    assert_eq!(report(&failed, "::via")["cached"], false);
    assert_ne!(report(&failed, "::leaf")["status"], "Proven");
    fs::write(&bank, BANK).unwrap();
    let sentinel = ws.root.join("target/user-data");
    fs::write(&sentinel, "keep").unwrap();
    let cleaned = ws.command().arg("clean").output().unwrap();
    assert!(cleaned.status.success(), "{}", output(&cleaned));
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "keep");
    assert!(ws.check(&[], true).iter().all(|r| r["cached"] == false));
    ws.cache = ws.root.join("target/fake-home");
    assert!(ws.check(&[], true).iter().all(|r| r["cached"] == false));
    assert!(!ws.cache.join("provably-z3-v1").exists());
}

#[test]
#[ignore = "requires the pinned driver and Z3"]
fn non_incremental_binary_requires_its_checked_library() {
    let ws = Workspace::new();
    fs::write(
        ws.root.join("ledger/src/main.rs"),
        r#"fn main() { forward(0); }
#[provably::ensures(result == x)]
fn forward(x: u8) -> u8 { ledger::bank::leaf(x) }
"#,
    )
    .unwrap();
    // Exercise the CI compiler configuration even on incremental developer builds.
    let check = |args: &[&str], success| {
        Workspace::check_with(ws.command().env("CARGO_INCREMENTAL", "0"), args, success)
    };
    let select = ["--function", "forward"];
    let rows = check(&select, true);
    assert_eq!(rows.len(), 2, "{rows:?}");
    let caller = report(&rows, "ledger::bin::ledger::forward");
    assert_eq!(caller["status"], "Proven");
    assert_eq!(caller["dependencies"][0], "ledger::lib::ledger::bank::leaf");
    assert_eq!(report(&rows, "::leaf")["status"], "Proven");

    let missing = check(&["--bin", "ledger", "--function", "forward"], false);
    assert_eq!(report(&missing, "::forward")["status"], "Blocked");
    fs::write(
        ws.root.join("ledger/src/bank.rs"),
        BANK.replace("{ x }", "{ 0 }"),
    )
    .unwrap();
    let broken = check(&select, false);
    assert_ne!(report(&broken, "::leaf")["status"], "Proven");
    assert_eq!(report(&broken, "::forward")["status"], "Blocked");
}

#[test]
#[ignore = "requires the pinned driver and Z3"]
fn active_features_and_explicit_workspace_requests_match_the_compiled_crates() {
    let ws = Workspace::new();
    let rows = ws.check(&["--workspace"], true);
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .any(|r| r["function"] == "client::bin::client::leaf")
    );
    ws.check(&["--workspace", "--function", "leaf"], false);
    let explicit = ws.check(
        &[
            "--workspace",
            "--function",
            "ledger::lib::ledger::bank::leaf",
        ],
        true,
    );
    assert_eq!(explicit.len(), 1);
    ws.check(&["--package", "missing"], false);
    ws.check(&["--lib", "--function", "missing"], false);
    ws.check(&["--package", "client", "--bin", "dormant"], false);
    let active = ws.check(
        &[
            "--package",
            "client",
            "--bin",
            "dormant",
            "--features",
            "strict",
        ],
        true,
    );
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["function"], "client::bin::dormant::optional");
    let mutant = ws.check(
        &["--package", "ledger", "--lib", "--features", "strict"],
        false,
    );
    assert_ne!(report(&mutant, "::gated")["status"], "Proven");
    fs::write(ws.root.join("client/src/main.rs"), "fn main() {}").unwrap();
    ws.check(&["--workspace"], false);
}

#[test]
#[ignore = "requires the pinned driver, Z3, AnTT and antt-core"]
fn cargo_subcommand_defaults_to_antt_and_rechecks_the_selected_module() {
    let ws = Workspace::new();
    let inherited = std::env::var_os("PATH").unwrap();
    let path =
        std::iter::once(ws.cli_bin.path().to_owned()).chain(std::env::split_paths(&inherited));
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&ws.root)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", ws.root.join("target"))
        .env("XDG_CACHE_HOME", &ws.cache)
        .env("PATH", std::env::join_paths(path).unwrap())
        .args(["provably", "--function", "withdraw", "--format", "json"]);
    let proved = cmd.output().unwrap();
    assert!(proved.status.success(), "{}", output(&proved));
    let doc: Value = serde_json::from_slice(&proved.stdout).unwrap();
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["function"], "ledger::lib::ledger::bank::withdraw");
    assert_eq!(rows[0]["backend"], "antt");
    assert_eq!(rows[0]["status"], "Proven");
    assert_eq!(rows[0]["cached"], false);
    fs::write(
        ws.root.join("ledger/src/bank.rs"),
        BANK.replace("balance - amount", "0"),
    )
    .unwrap();
    let mutant = cmd.output().unwrap();
    assert!(!mutant.status.success(), "{}", output(&mutant));
    let doc: Value = serde_json::from_slice(&mutant.stdout).unwrap();
    assert_ne!(doc["results"][0]["status"], "Proven");
    assert!(doc["results"][0]["counterexample"].is_object());
}

#[test]
#[ignore = "requires i686 and x86_64 Linux rust-std, the pinned driver and Z3"]
fn pointer_width_controls_bounds_cfg_and_cache_validity() {
    let ws = Workspace::new();
    fs::write(
        ws.root.join("ledger/src/lib.rs"),
        r#"use provably::prelude::*;
#[ensures(result <= 4294967295)]
pub fn upper(x: usize) -> usize { x }
#[ensures(result >= -2147483648)]
pub fn lower(x: isize) -> isize { x }
#[cfg(target_pointer_width = "32")]
#[ensures(result == x)]
pub fn selected_32(x: usize) -> usize { x }
#[cfg(target_pointer_width = "64")]
#[ensures(result == x)]
pub fn selected_64(x: usize) -> usize { x }
"#,
    )
    .unwrap();
    let narrow = ["--target", "i686-unknown-linux-gnu"];
    let rows = ws.check(&narrow, true);
    assert_eq!(rows.len(), 3);
    assert_eq!(report(&rows, "::selected_32")["status"], "Proven");
    let wide = ws.check(&["--target", "x86_64-unknown-linux-gnu"], false);
    assert_eq!(wide.len(), 3);
    assert_eq!(report(&wide, "::selected_64")["status"], "Proven");
    let candidate = |name| {
        let row = report(&wide, name);
        assert_eq!(row["cached"], false);
        row["counterexample"]["x"]
            .as_str()
            .unwrap()
            .parse::<i128>()
            .unwrap()
    };
    assert!(candidate("::upper") > i128::from(u32::MAX));
    assert!(candidate("::lower") < i128::from(i32::MIN));
    assert!(ws.check(&narrow, true).iter().all(|r| r["cached"] == true));

    fs::write(
        ws.root.join("ledger/src/lib.rs"),
        "#[provably::ensures(result == x)] pub fn wrong(x: u8) -> u8 { 0 }",
    )
    .unwrap();
    let replay = ws.check(&["--target", "i686-unknown-linux-gnu", "--replay"], false);
    assert_eq!(replay[0]["status"], "Unknown", "{replay:?}");
    assert!(replay[0]["replay"].is_null());
    assert!(
        replay[0]["message"]
            .as_str()
            .unwrap()
            .contains("host target"),
        "{replay:?}"
    );
}

#[test]
#[ignore = "requires the pinned driver, Z3 and native Rust linking"]
fn replay_confirms_only_matching_public_host_libraries() {
    let ws = Workspace::new();
    let source = ws.root.join("ledger/src/bank.rs");
    let changed = BANK.replace("balance - amount", "0");
    fs::write(&source, &changed).unwrap();
    let candidate = ws.check(&["--function", "withdraw"], false);
    assert_eq!(candidate[0]["status"], "Unknown");
    assert!(candidate[0]["replay"].is_null());
    let actual = Workspace::check_with(
        ws.command()
            .env("CARGO_BUILD_BUILD_DIR", ws.root.join("intermediates")),
        &["--workspace", "--replay", "--function", "withdraw"],
        false,
    );
    assert_eq!(actual[0]["status"], "Disproven", "{actual:?}");
    assert_eq!(actual[0]["replay"]["outcome"], "value");
    assert_eq!(actual[0]["replay"]["value"], "0u64");
    assert_eq!(
        actual[0]["replay"]["arguments"].as_array().unwrap().len(),
        2
    );

    fs::write(
        &source,
        "#[provably::ensures(result > x)] pub fn increment(x:u8)->u8 { x + 1 }",
    )
    .unwrap();
    let overflow = ws.check(&["--function", "increment", "--replay"], false);
    assert_eq!(overflow[0]["status"], "Disproven", "{overflow:?}");
    assert_eq!(overflow[0]["replay"]["outcome"], "panic");
    assert_eq!(overflow[0]["replay"]["arguments"][0], "255u8");

    fs::write(&source, changed.replace("pub fn withdraw", "fn withdraw")).unwrap();
    let private = ws.check(&["--function", "withdraw", "--replay"], false);
    assert_eq!(private[0]["status"], "Unknown", "{private:?}");
    assert!(private[0]["replay"].is_null());

    // Neither a build script nor an alternate feature configuration should
    // be able to supply a different implementation as replay evidence.
    fs::write(
        ws.root.join("ledger/build.rs"),
        r#"fn main() {
        if std::env::var_os("PROVABLY_REPLAY_FUNCTION").is_some() {
            println!("cargo:rustc-cfg=changed");
        }
    }"#,
    )
    .unwrap();
    fs::write(
        &source,
        r#"#[provably::ensures(result == x)]
pub fn mismatch(x:u8) -> u8 {
    #[cfg(changed)] { 1 }
    #[cfg(not(changed))] { 0 }
}
"#,
    )
    .unwrap();
    let mismatch = ws.check(&["--function", "mismatch", "--replay"], false);
    assert_eq!(mismatch[0]["status"], "Unknown", "{mismatch:?}");
    assert!(
        mismatch[0]["message"]
            .as_str()
            .unwrap()
            .contains("differs from checked program"),
        "{mismatch:?}"
    );
    assert!(mismatch[0]["replay"].is_null());
}

const LINKED_LEAF: &str = r#"use provably::prelude::*;

#[requires(x > 0)]
#[ensures(result == x)]
pub fn leaf(x: u8) -> u8 { x }

#[ensures(result == *x)]
pub fn borrowed(x: &u8) -> u8 { *x }

#[requires(*x < 255)]
#[ensures(*x == old(*x) + 1)]
pub fn increment(x: &mut u8) { *x += 1; }

#[ensures(result.0 == a[1] && result.1 == pair.0)]
pub fn pick(a: &[u8; 2], pair: (u8, bool)) -> (u8, u8) { (a[1], pair.0) }

#[ensures(result[0] == x && result[1] == y)]
pub fn array(x: u8, y: u8) -> [u8; 2] { [x, y] }

#[ensures(*result == *x)]
pub fn escape(x: &u8) -> &u8 { x }

pub struct Token(pub u8);
#[ensures(result == token.0)]
pub fn unwrap_token(token: Token) -> u8 { token.0 }
"#;

/// Two dependencies intentionally share their library name, version,
/// exported symbol and signature. Only their compiler identities differ.
fn linked_workspace() -> Workspace {
    let ws = Workspace::new();
    let root = &ws.root;
    let alter = |file: &str, needle: &str, replacement: &str| {
        let path = root.join(file);
        let before = fs::read_to_string(&path).unwrap();
        assert!(before.contains(needle));
        fs::write(path, before.replace(needle, replacement)).unwrap();
    };
    alter(
        "Cargo.toml",
        r#"["ledger", "client"]"#,
        r#"["ledger", "client", "replica"]"#,
    );
    alter(
        "client/Cargo.toml",
        "[dependencies]",
        r#"[dependencies]
first = { package = "ledger", path = "../ledger" }
second = { package = "replica", path = "../replica" }"#,
    );
    fs::create_dir_all(root.join("replica/src")).unwrap();
    fs::copy(
        root.join("ledger/Cargo.toml"),
        root.join("replica/Cargo.toml"),
    )
    .unwrap();
    alter(
        "replica/Cargo.toml",
        r#"name = "ledger""#,
        r#"name = "replica""#,
    );
    alter(
        "replica/Cargo.toml",
        "[dependencies]",
        r#"[lib]
name = "ledger"

[dependencies]
original = { package = "ledger", path = "../ledger" }"#,
    );

    fs::write(root.join("ledger/src/lib.rs"), LINKED_LEAF).unwrap();
    fs::write(
        root.join("replica/src/lib.rs"),
        r#"use provably::prelude::*;

#[ensures(result == 0)]
pub fn leaf(x: u8) -> u8 { 0 }

#[requires(x > 0)]
#[ensures(result == x)]
pub fn bridge(x: u8) -> u8 { original::leaf(x) }

#[requires(x > 0)]
#[ensures(result == 0)]
pub fn wrong(x: u8) -> u8 { original::leaf(x) }
"#,
    )
    .unwrap();
    fs::write(
        root.join("client/src/main.rs"),
        r#"use provably::prelude::*;
use second::leaf as zero;
fn main() {}

#[requires(x > 0)]
#[ensures(result == x)]
pub fn compare(x: u8) -> u8 { first::leaf(x) - zero(x) }

#[requires(x > 0)]
#[ensures(result == x)]
pub fn transit(x: u8) -> u8 { second::bridge(x) }

#[ensures(result == x)]
pub fn unguarded(x: u8) -> u8 { first::leaf(x) }

#[ensures(result == x)]
pub fn borrowed_use(x: u8) -> u8 { first::borrowed(&x) }

#[requires(x < 255)]
#[ensures(result == x + 1)]
pub fn bump(x: u8) -> u8 {
    let mut pair = (x, 7u8);
    first::increment(&mut pair.0);
    assert!(pair.1 == 7);
    pair.0
}

#[ensures(result == x + 1)]
pub fn unchecked_bump(mut x: u8) -> u8 { first::increment(&mut x); x }

#[ensures(result == y)]
pub fn select(x: u8, y: u8) -> u8 {
    let a = first::array(x, y);
    let out = first::pick(&a, (x, false));
    assert!(out.1 == x);
    out.0
}

#[ensures(result == x)]
pub fn illegal_return(x: u8) -> u8 { *first::escape(&x) }

#[ensures(result == x)]
pub fn external_type(x: u8) -> u8 { first::unwrap_token(first::Token(x)) }
"#,
    )
    .unwrap();
    ws
}

#[test]
#[ignore = "requires the pinned compiler driver and Z3"]
fn workspace_calls_bind_exact_targets_and_revalidate_every_dependency() {
    let ws = linked_workspace();
    let select = ["--workspace", "--function", "compare"];
    let first = ws.check(&select, true);
    assert_eq!(first.len(), 3, "{first:?}");
    let caller = report(&first, "::compare");
    let ids = caller["dependencies"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    for package in ["ledger", "replica"] {
        let name = format!("{package}::lib::ledger::leaf");
        assert!(ids.iter().any(|id| id == &name), "{caller:?}");
    }
    let warm = ws.check(&select, true);
    assert!(warm.iter().all(|r| r["cached"] == true), "{warm:?}");
    let missing = ws.check(&["--package", "client", "--function", "compare"], false);
    assert_eq!(report(&missing, "::compare")["status"], "Blocked");
    let post = ws.check(&["--workspace", "--function", "wrong", "--replay"], false);
    let wrong = report(&post, "::wrong");
    assert_eq!(wrong["status"], "Unknown");
    assert!(
        wrong["message"].as_str().unwrap().contains("cross-crate"),
        "{wrong:?}"
    );
    assert!(wrong["replay"].is_null());
    let guard = ws.check(&["--workspace", "--function", "unguarded"], false);
    assert_eq!(
        report(&guard, "::unguarded")["counterexample"]["x"],
        "0",
        "{guard:?}"
    );
    let refs = ws.check(&["--workspace", "--function", "borrowed_use"], true);
    assert_eq!(report(&refs, "::borrowed_use")["status"], "Proven");
    for name in ["illegal_return", "external_type"] {
        let rejected = ws.check(&["--workspace", "--function", name], false);
        let status = report(&rejected, name)["status"].as_str().unwrap();
        assert!(matches!(status, "Blocked" | "Unsupported"), "{rejected:?}");
    }

    fs::write(
        ws.root.join("ledger/src/lib.rs"),
        LINKED_LEAF.replacen("{ x }", "{ 0 }", 1),
    )
    .unwrap();
    let failed = ws.check(&select, false);
    let call = report(&failed, "::compare");
    assert_eq!(call["status"], "Blocked", "{failed:?}");
    assert_eq!(call["cached"], false);
    assert_ne!(
        report(&failed, "ledger::lib::ledger::leaf")["status"],
        "Proven"
    );
    assert_eq!(
        report(&failed, "replica::lib::ledger::leaf")["status"],
        "Proven"
    );
    let chain = ws.check(&["--workspace", "--function", "transit"], false);
    for name in ["::bridge", "::transit"] {
        assert_eq!(report(&chain, name)["status"], "Blocked", "{chain:?}");
    }
}

#[test]
#[ignore = "requires the pinned compiler, Z3, AnTT and antt-core"]
fn nonincremental_binary_certificate_tracks_features_even_when_mir_is_identical() {
    let ws = Workspace::new();
    let bundle = ws.root.join("binary-proof");
    let run = |action: &str, extra: &[&str], code: i32| {
        let output = ws
            .command()
            .env("CARGO_INCREMENTAL", "0")
            .args([
                "check",
                "-p",
                "client",
                "--bin",
                "client",
                "--function",
                "leaf",
                "--format",
                "json",
                action,
            ])
            .arg(&bundle)
            .args(extra)
            .output()
            .unwrap();
        let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(code), "{doc}");
        doc
    };
    let plain = run("--export", &[], 0);
    let metadata: Value =
        serde_json::from_slice(&fs::read(bundle.join("binding.json")).unwrap()).unwrap();
    assert_eq!(metadata["version"], 2);
    assert_eq!(metadata["cargo_features"], serde_json::json!([]));
    assert_eq!(
        metadata["target_triple"],
        plain["coverage"][0]["target_triple"]
    );
    let changed = run(
        "--against",
        &["--features", "strict", "--mode", "hybrid"],
        2,
    );
    assert_eq!(
        changed["coverage"][0]["features"],
        serde_json::json!(["strict"])
    );
    assert_eq!(changed["results"][0]["status"], "Blocked");
    assert!(
        changed["results"][0]["message"]
            .as_str()
            .unwrap()
            .contains("binding")
    );
    let fresh = run("--against", &[], 0);
    assert_eq!(fresh["results"][0]["evidence_level"], "L5");
    assert_eq!(fresh["results"][0]["provenance"], "KernelChecked");
}

#[test]
#[ignore = "requires the pinned compiler, Z3, AnTT and antt-core"]
fn transitive_workspace_proof_is_bound_to_upstream_implementations() {
    let ws = linked_workspace();
    let bundle = ws.root.join("certificate");
    let run = |mode: &str| {
        ws.command()
            .args([
                "check",
                "--workspace",
                "--function",
                "transit",
                "--format",
                "json",
                mode,
            ])
            .arg(&bundle)
            .output()
            .unwrap()
    };
    let proof = run("--export");
    assert!(proof.status.success(), "{}", output(&proof));
    let doc: Value = serde_json::from_slice(&proof.stdout).unwrap();
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(report(rows, "::transit")["backend"], "antt");
    assert_eq!(
        report(rows, "::bridge")["dependencies"][0],
        "ledger::lib::ledger::leaf"
    );
    let fresh = run("--against");
    assert!(fresh.status.success(), "{}", output(&fresh));
    // A valid implementation with the same specification still changes the
    // compiler's upstream crate identity and invalidates the old certificate.
    fs::write(
        ws.root.join("ledger/src/lib.rs"),
        LINKED_LEAF.replacen("{ x }", "{ x + 0 }", 1),
    )
    .unwrap();
    let stale = run("--against");
    assert!(!stale.status.success(), "{}", output(&stale));
    let doc: Value = serde_json::from_slice(&stale.stdout).unwrap();
    let rows = doc["results"].as_array().unwrap();
    assert_eq!(report(rows, "::leaf")["status"], "Proven", "{rows:?}");
    assert_eq!(report(rows, "::transit")["status"], "Blocked", "{rows:?}");
}

#[test]
#[ignore = "requires the pinned driver, Z3, AnTT and antt-core"]
fn workspace_memory_calls_preserve_value_shape_and_reference_effects() {
    let ws = linked_workspace();
    let bump = ["--workspace", "--function", "bump"];
    let good = ws.check(&bump, true);
    assert_eq!(
        report(&good, "::bump")["dependencies"][0],
        "ledger::lib::ledger::increment"
    );
    let pick = ws.check(&["--workspace", "--function", "select"], true);
    assert_eq!(pick.len(), 3, "{pick:?}");
    let proved = ws.command().arg("check").args(bump).output().unwrap();
    assert!(proved.status.success(), "{}", output(&proved));

    let guard = ws.check(&["--workspace", "--function", "unchecked_bump"], false);
    assert_eq!(
        report(&guard, "::unchecked_bump")["counterexample"]["x"],
        "255",
        "{guard:?}"
    );

    fs::write(
        ws.root.join("ledger/src/lib.rs"),
        LINKED_LEAF.replace("*x += 1;", "*x += 0;"),
    )
    .unwrap();
    let failed = ws.check(&bump, false);
    assert_ne!(report(&failed, "::increment")["status"], "Proven");
    assert_eq!(report(&failed, "::bump")["status"], "Blocked");
    assert_eq!(report(&failed, "::bump")["cached"], false);
}

#[test]
#[ignore = "requires the pinned driver, Z3 and native Rust linking"]
fn replay_links_the_checked_library_for_shared_fixed_products() {
    let ws = Workspace::new();
    let bank = ws.root.join("ledger/src/bank.rs");
    let source = r#"
#[provably::requires(xs[0].0 == 255 && xs[1].1 && extra.0 == 0)]
#[provably::ensures(result == old(xs[0].0))]
pub fn peek(xs: &[(u8, bool); 2], extra: (u8,)) -> u8 { extra.0 }
"#;
    fs::write(&bank, source).unwrap();
    let candidate = ws.check(&["--function", "peek"], false);
    assert_eq!(candidate[0]["status"], "Unknown");
    assert!(candidate[0]["replay"].is_null());
    let confirmed = ws.check(&["--function", "peek", "--replay"], false);
    let row = &confirmed[0];
    assert_eq!(row["status"], "Disproven", "{row}");
    let replay = &row["replay"];
    let array = &replay["arguments"][0]["shared"]["array"];
    assert_eq!(array[0]["tuple"][0], "255u8");
    assert_eq!(array[1]["tuple"][1], "true");
    assert_eq!(replay["arguments"][1]["tuple"], serde_json::json!(["0u8"]));
    assert_eq!(replay["value"], "0u8");
    assert_eq!(replay["z3_unique_result"], "255u8");
    fs::write(&bank, source.replace("{ extra.0 }", "{ xs[0].0 }")).unwrap();
    let repaired = ws.check(&["--function", "peek", "--replay"], true);
    assert_eq!(repaired[0]["status"], "Proven");
    assert!(repaired[0]["replay"].is_null());
}
