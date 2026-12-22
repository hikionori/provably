#[path = "legacy/contract.rs"]
mod contract;
#[path = "legacy/mir.rs"]
mod mir;

use anyhow::{Context, Result, bail, ensure};
use contract::Contract;
use mir::Goal;
use quote::ToTokens;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn output(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn compile(f: &syn::ItemFn, dir: &Path) -> Result<String> {
    fs::write(dir.join("subject.rs"), f.to_token_stream().to_string())?;
    let out = Command::new("rustup")
        .args(["run", "nightly-2026-08-15", "rustc"])
        .current_dir(dir)
        .args([
            "--edition=2024",
            "--crate-type=lib",
            "-C",
            "overflow-checks=yes",
            "--emit=mir=subject.mir",
            "subject.rs",
        ])
        .output()?;
    ensure!(out.status.success(), "rustc failed\n{}", output(&out));
    Ok(fs::read_to_string(dir.join("subject.mir"))?)
}

fn module(c: &Contract, goals: &[Goal]) -> String {
    let args = (0..c.args.len())
        .map(|i| format!("x{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut s =
        "from Prim.Native.Nat use ℕ, ◌+◌, ◌-◌, ◌<◌, ◌≤◌\nfrom std.Path use ◌≡◌\n".to_string();
    for (i, g) in goals.iter().enumerate() {
        let params = (0..g.facts.len())
            .map(|j| format!("h{j}"))
            .collect::<Vec<_>>()
            .join(" ");
        s += &format!(
            "\ngoal{i} : ({args} : ℕ) → {} → {}\ngoal{i} {args} {params} = omega\n",
            g.facts.join(" → "),
            g.claim
        );
    }
    s
}

fn verify(f: &mut syn::ItemFn, antt: &Path) -> Result<bool> {
    let c = Contract::extract(f)?;
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let mir = compile(f, dir)?;
    let goals = mir::execute(&c, &mir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(dir.join("src/Lib.antt"), module(&c, &goals))?;
    fs::write(
        dir.join("antt-project.json"),
        serde_json::json!({
            "name":"provably","mounts":{"std":antt.join("lib")},"native-extensions":["nat"]
        })
        .to_string(),
    )?;
    let bin = antt.join("target/release");
    let cache = dir.join("cache");
    let out = Command::new(bin.join("antt"))
        .current_dir(dir)
        .env("ANTT_CACHE_DIR", &cache)
        .args(["check", "src"])
        .output()
        .context("cannot run antt, see README")?;
    if !out.status.success() {
        let log = output(&out);
        let mut failures = 0;
        for line in log.lines().filter(|l| l.contains("TacticRefused:")) {
            let Some((_, rest)) = line.split_once("in `goal") else {
                continue;
            };
            let Some((index, msg)) = rest.split_once("`: ") else {
                continue;
            };
            let g = goals.get(index.parse::<usize>()?).context("bad goal id")?;
            eprintln!("UNPROVED {} · {} · {}\n  {msg}", c.name, g.kind, g.claim);
            failures += 1;
        }
        if out.status.code() != Some(1)
            || failures == 0
            || log.lines().any(|l| {
                l.starts_with("src/Lib.antt:")
                    && !l.contains("TacticRefused:")
                    && !l.contains("warning:")
                    && !l.contains("declaration(s) admitted")
            })
        {
            bail!("AnTT failed\n{log}")
        }
        for (i, arg) in c.args.iter().enumerate() {
            eprintln!("  x{i} = {arg}")
        }
        return Ok(false);
    }
    let core = Command::new(bin.join("antt-core"))
        .current_dir(dir)
        .args([
            "--allow-native-ext",
            "nat",
            "--show",
            &format!("provably.goal{}", goals.len() - 1),
        ])
        .arg(cache)
        .output()
        .context("cannot run antt-core")?;
    ensure!(
        core.status.success(),
        "core recheck failed\n{}",
        output(&core)
    );
    println!("PROVED {} · {} obligations", c.name, goals.len());
    Ok(true)
}

#[test]
#[ignore = "textual MIR baseline requires AnTT"]
fn legacy_textual_mir() -> Result<()> {
    let antt = std::env::var_os("ANTT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/tools/antt"))
        .canonicalize()?;
    for (src, expected) in [
        (include_str!("../../samples/valid.rs"), true),
        (include_str!("../../samples/invalid.rs"), false),
    ] {
        for item in syn::parse_file(src)?.items {
            let syn::Item::Fn(mut f) = item else {
                bail!("unexpected fixture")
            };
            assert_eq!(verify(&mut f, &antt)?, expected);
        }
    }
    Ok(())
}
