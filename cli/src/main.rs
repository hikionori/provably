mod contract;
mod mir;

use anyhow::{Context, Result, bail, ensure};
use contract::Contract;
use mir::Goal;
use quote::ToTokens;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output},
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

fn run() -> Result<ExitCode> {
    let mut args = env::args().skip(1).peekable();
    if args.peek().is_some_and(|s| s == "provably") {
        args.next();
    }
    let path = args.next().context("usage: cargo provably FILE.rs")?;
    if path == "--help" || path == "-h" {
        println!(
            "cargo provably FILE.rs\nCheck standalone unsigned functions using ANTT=/path/to/rattle/antt."
        );
        return Ok(ExitCode::SUCCESS);
    }
    ensure!(args.next().is_none(), "expected one source file");
    let mut file = syn::parse_file(&fs::read_to_string(&path)?)?;
    ensure!(
        file.attrs.is_empty() && !file.items.is_empty(),
        "expected a nonempty file without crate attributes"
    );
    let antt = PathBuf::from(env::var_os("ANTT").context("set ANTT to the built AnTT directory")?)
        .canonicalize()?;
    let mut success = true;
    for item in &mut file.items {
        let syn::Item::Fn(f) = item else {
            bail!("only standalone functions are supported")
        };
        let name = f.sig.ident.to_string();
        success &= verify(f, &antt).with_context(|| format!("{path} · {name}"))?;
    }
    Ok(if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("ERROR {e:#}");
            ExitCode::from(2)
        }
    }
}
