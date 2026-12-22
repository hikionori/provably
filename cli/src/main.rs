mod antt;
mod binding;
mod cache;
mod capture_timing;
mod cargo_replay;
mod check;
mod diagnostics;
mod driver;
mod execute;
mod ir;
mod memory;
mod mir_data;
mod mode;
mod normalize;
mod process;
mod project;
mod replay;
mod runtime;
mod smt;
mod source;
mod spec;
mod timing;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use diagnostics::{CODES, Format, Report, Status};
use mir_data::Span;
use mode::Mode;
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Instant,
};

#[derive(Parser)]
#[command(
    name = "cargo provably",
    version,
    about = "Check Rust contracts using checked MIR and explicit proof backends",
    after_help = "Commands: check [FILE.rs] (default), explain PV0001, doctor, clean, recheck DIR [--timeout-ms MS]\nWithout a file, check selected Cargo library and binary targets."
)]
struct Args {
    /// Rust source for standalone checking. Omit for Cargo discovery.
    file: Option<PathBuf>,
    /// Proof policy for the entire selection, including dependencies. Defaults to strict.
    #[arg(long, value_enum, conflicts_with = "backend")]
    mode: Option<Mode>,
    /// Compatibility option. antt selects strict, z3 selects fast.
    #[arg(long, value_parser = ["antt", "z3"])]
    backend: Option<String>,
    #[arg(long, value_enum, default_value = "human")]
    format: Format,
    #[arg(long)]
    manifest_path: Option<PathBuf>,
    #[arg(short = 'p', long)]
    package: Option<String>,
    #[arg(long)]
    workspace: bool,
    #[arg(long)]
    function: Option<String>,
    #[arg(long, value_delimiter = ',')]
    features: Vec<String>,
    #[arg(long)]
    all_features: bool,
    #[arg(long)]
    no_default_features: bool,
    #[arg(long)]
    lib: bool,
    #[arg(long)]
    bin: Option<String>,
    #[arg(long)]
    target: Option<String>,
    #[arg(long)]
    locked: bool,
    /// Execute candidates in a Cargo library or include standalone product inputs.
    #[arg(long, conflicts_with = "no_replay")]
    replay: bool,
    /// Disable execution of standalone counterexamples.
    #[arg(long)]
    no_replay: bool,
    #[arg(long)]
    no_cache: bool,
    /// Profile compiler, solver, replay and cache operations (human or JSON).
    #[arg(long)]
    timings: bool,
    /// Include captured MIR, return paths and verification conditions in JSON.
    #[arg(long)]
    trace: bool,
    /// Print the mathematical obligations, path conditions and variable names.
    #[arg(short, long)]
    verbose: bool,
    /// Show selected and omitted compiler bodies for each Cargo target.
    #[arg(long)]
    coverage: bool,
    #[arg(long)]
    timeout_ms: Option<u64>,
    #[arg(long)]
    max_steps: Option<usize>,
    #[arg(short = 'j', long)]
    jobs: Option<usize>,
    /// Save checked AnTT formulas and proof files for one selected function.
    #[arg(long)]
    export: Option<PathBuf>,
    /// Require an exported AnTT proof to match this fresh compiler capture.
    #[arg(long, conflicts_with = "export")]
    against: Option<PathBuf>,
}

impl Args {
    fn policy(&self) -> Mode {
        self.mode.unwrap_or(match self.backend.as_deref() {
            Some("z3") => Mode::Fast,
            _ => Mode::Strict,
        })
    }

    fn options(&self) -> project::Options {
        project::Options {
            manifest_path: self.manifest_path.clone(),
            package: self.package.clone(),
            workspace: self.workspace,
            features: self.features.clone(),
            all_features: self.all_features,
            no_default_features: self.no_default_features,
            lib: self.lib,
            bin: self.bin.clone(),
            target: self.target.clone(),
            locked: self.locked,
        }
    }
}

fn tool(var: &str, relative: &str) -> PathBuf {
    env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        if let Some(root) = driver::bundle() {
            return root.join("tools").join(relative);
        }
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/tools")
            .join(relative)
    })
}
fn z3() -> Result<PathBuf> {
    let mut path = tool("Z3", "z3/bin/z3");
    if !path.is_file() && env::var_os("Z3").is_none() && driver::bundle().is_none() {
        path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join("z3"))
            .find(|p| p.is_file())
            .context("cannot locate Z3. Run bash scripts/bootstrap.sh or set Z3")?;
    }
    path.canonicalize().with_context(|| {
        format!(
            "cannot locate Z3 binary at {}. Check Z3 or run bash scripts/bootstrap.sh",
            path.display()
        )
    })
}

fn executable(path: &Path, label: &str) -> Result<()> {
    let hint = || {
        format!(
            "missing or non-executable {label} at {}. Check the override or reinstall from a trusted checkout",
            path.display()
        )
    };
    let meta = path.metadata().with_context(hint)?;
    ensure!(meta.is_file(), "{}", hint());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(meta.permissions().mode() & 0o111 != 0, "{}", hint());
    }
    Ok(())
}

fn doctor() -> Result<()> {
    let verified = runtime::doctor()?;
    let adapter = driver::locate()?;
    executable(&adapter, "PROVABLY_DRIVER")?;
    println!(
        "compiler {}\nadapter {}",
        driver::TOOLCHAIN,
        adapter.display()
    );
    let solver = z3()?;
    executable(&solver, "Z3")?;
    let out = process::run(Command::new(&solver).arg("--version"), 5000)?;
    const EXPECTED: &str = "Z3 version 4.15.4 - 64 bit";
    let reported = String::from_utf8_lossy(&out.stdout);
    ensure!(
        out.status.success() && out.stderr.is_empty() && reported.trim() == EXPECTED,
        "expected {EXPECTED} at {}, got {:?}. Check Z3 or run bash scripts/bootstrap.sh",
        solver.display(),
        reported.trim()
    );
    println!("{EXPECTED} ({})", solver.display());
    let configured = tool("ANTT", "antt");
    let root = configured.canonicalize().with_context(|| {
        format!(
            "missing AnTT at {}. Check ANTT or run bash scripts/bootstrap.sh",
            configured.display()
        )
    })?;
    for f in ["target/release/antt", "target/release/antt-core"] {
        executable(&root.join(f), "AnTT component")?;
    }
    ensure!(
        root.join("lib").is_dir(),
        "missing AnTT library under {}. Run bash scripts/bootstrap.sh",
        root.display()
    );
    println!("AnTT {}", root.display());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("doctor.rs");
    std::fs::write(
        &file,
        "#[ensures(result==x)] fn identity(x:u8)->u8{x}\n\
        #[ensures(result==x)] fn boundary(x:u8)->u8{if x==255 {0} else {x}}",
    )?;
    use std::ffi::OsStr;
    let args = Args::try_parse_from([
        OsStr::new("provably"),
        file.as_os_str(),
        OsStr::new("--mode"),
        OsStr::new("hybrid"),
    ])?;
    let rows = check_verified(&args, &verified, Instant::now())
        .context("compiler or proof smoke test failed. Check PROVABLY_DRIVER and run bash scripts/bootstrap.sh")?.reports;
    ensure!(
        rows.len() == 2
            && rows.iter().any(|r| r.function == "identity"
                && r.provenance == mode::Provenance::KernelChecked
                && r.screening
                    .as_ref()
                    .is_some_and(|s| s.unsat == r.obligations && s.unsat > 0))
            && rows.iter().any(|r| r.function == "boundary"
                && r.provenance == mode::Provenance::ConcreteCounterexample
                && r.replay
                    .as_ref()
                    .is_some_and(|w| w.value.as_deref() == Some("0u8")
                        && w.z3_unique_result.as_deref() == Some("255u8"))),
        "proof or replay smoke test failed. Check the pinned tools and overrides. {}",
        rows.iter()
            .map(|r| format!("{} · {} · {}", r.function, r.code, r.message))
            .collect::<Vec<_>>()
            .join("\n")
    );
    println!("Compiler, feasibility check, AnTT and core recheck passed");
    println!("Z3 screening and compiled replay passed. The default mode is strict.");
    Ok(())
}

struct Run {
    reports: Vec<Report>,
    timings: (u128, u128),
    coverage: Vec<diagnostics::Coverage>,
}

/// Match a concrete instance or a generic stem, but never a trailing type
/// argument by itself. Ambiguity is resolved only by an explicit selector.
fn matches_function(filter: &str, prefix: &str, name: &str) -> bool {
    let stem = name
        .strip_suffix('>')
        .and_then(|_| name.rsplit_once("::<"))
        .map_or(name, |(f, _)| f);
    let leaf = stem.rsplit("::").next().unwrap_or(stem);
    let suffix = &name[stem.len()..];
    filter == name
        || filter == stem
        || filter == leaf
        || filter == format!("{prefix}{name}")
        || filter == format!("{prefix}{stem}")
        || filter == format!("{leaf}{suffix}")
}

fn check(args: &Args) -> Result<Run> {
    ensure!(
        !args.trace || matches!(args.format, Format::Json),
        "--trace requires --format json"
    );
    ensure!(
        !args.verbose || matches!(args.format, Format::Human),
        "--verbose requires human output. Use --trace --format json for machine-readable obligations"
    );
    let started = Instant::now();
    let runtime = timing::start("runtime_check");
    let verified = runtime::check(runtime::Components::Verify {
        antt: args.policy().kernel(),
    })?;
    drop(runtime);
    check_verified(args, &verified, started)
}

fn check_verified(args: &Args, verified: &runtime::Verified, started: Instant) -> Result<Run> {
    let mut root = None;
    let mut source = None;
    let mut targets = vec![];
    let mut features = Vec::new();
    let opts = args.options();
    let cfg = if let Some(path) = &args.file {
        ensure!(
            !args.workspace
                && args.package.is_none()
                && args.manifest_path.is_none()
                && args.features.is_empty()
                && !args.all_features
                && !args.no_default_features
                && !args.lib
                && args.bin.is_none()
                && args.target.is_none()
                && !args.locked,
            "Cargo selection flags cannot be used with a standalone file"
        );
        let (krate, src) = source::load(path)?;
        source = Some(src);
        targets.push((String::new(), krate));
        features.push(Vec::new());
        project::Config::default()
    } else {
        let project = project::discover(&opts)?;
        let crates = project::compile(&opts, &project)?;
        ensure!(
            crates.len() == project.targets.len(),
            "missing Cargo target capture"
        );
        for (t, c) in project.targets.into_iter().zip(crates) {
            targets.push((format!("{}::{}::{}::", t.package, t.kind, t.name), c));
            features.push(t.features);
        }
        root = Some(project.root);
        project.config
    };
    let frontend = started.elapsed().as_micros();
    let start = Instant::now();
    let timeout = args.timeout_ms.or(cfg.timeout_ms).unwrap_or(30_000);
    let jobs = args
        .jobs
        .or(cfg.jobs)
        .unwrap_or(if args.policy().kernel() { 1 } else { 2 });
    let steps = args.max_steps.or(cfg.max_steps).unwrap_or(1024);
    ensure!(
        timeout > 0 && steps > 0 && (1..=64).contains(&jobs),
        "require positive limits and 1..=64 jobs"
    );
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(jobs)
        .stack_size(16 * 1024 * 1024)
        .build()?;
    let solver = z3()?;
    let antt = tool("ANTT", "antt");
    let cache = if let Some(root) = root
        && args.policy() == Mode::Fast
        && !args.no_cache
    {
        cache::Cache::new(&root, &solver, verified)
            .map_err(|e| eprintln!("cache disabled: {e:#}"))
            .ok()
    } else {
        None
    };
    let settings = check::Settings {
        trace: args.trace || args.verbose,
        mode: args.policy(),
        solver: smt::Solver {
            executable: &solver,
            timeout_ms: timeout,
        },
        antt: &antt,
        max_steps: steps,
        source: source.as_deref(),
        replay: if args.no_replay {
            None
        } else if let Some(src) = source.as_deref() {
            Some(replay::Subject::Standalone {
                source: src,
                products: args.replay,
            })
        } else {
            args.replay.then_some(replay::Subject::Cargo(&opts))
        },
        cache,
        export: args.export.as_deref(),
        against: args.against.as_deref(),
    };
    let mut selected = vec![];
    if let Some(filter) = &args.function {
        for (i, (prefix, c)) in targets.iter().enumerate() {
            for b in &c.bodies {
                if matches_function(filter, prefix, &b.name) {
                    selected.push((i, Some(b.name.as_str())));
                }
            }
        }
        ensure!(
            selected.len() == 1,
            "expected one function named {filter}, found {}",
            selected.len()
        );
    } else {
        selected.extend((0..targets.len()).map(|i| (i, None)));
    }
    if args.export.is_some() || args.against.is_some() {
        ensure!(
            args.policy().kernel()
                && selected.len() == 1
                && (args.function.is_some()
                    || targets[0]
                        .1
                        .bodies
                        .iter()
                        .filter(|b| b.docs.iter().any(|s| s.starts_with("provably:")))
                        .count()
                        == 1),
            "proof export and comparison require a single AnTT function, use --function NAME"
        );
    }
    let mut rows = vec![];
    let mut coverage = vec![];
    let results = pool.install(|| settings.verify(&targets, &features, &selected))?;
    for (i, mut reports) in results.into_iter().enumerate() {
        if reports.is_empty() && !selected.iter().any(|(index, _)| *index == i) {
            continue;
        }
        let (prefix, c) = &targets[i];
        let target = if prefix.is_empty() {
            c.source.clone()
        } else {
            prefix.trim_end_matches("::").to_string()
        };
        let annotated = c
            .bodies
            .iter()
            .filter(|b| b.docs.iter().any(|d| d.starts_with("provably:")))
            .count();
        if reports.is_empty() {
            let span = Span {
                file: c.source.clone(),
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
            };
            let mut r = Report::new(target.clone(), span, args.policy());
            r.set(
                Status::Unsupported,
                format!("no annotated functions in selected target {target}"),
            );
            reports.push(r);
        }
        let checked = reports
            .iter()
            .map(|r| r.function.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        let omitted = c
            .bodies
            .iter()
            .map(|b| format!("{prefix}{}", b.name))
            .filter(|n| !checked.contains(n.as_str()))
            .collect::<Vec<_>>();
        coverage.push(diagnostics::Coverage {
            target,
            target_triple: c.target.clone(),
            features: features[i].clone(),
            pointer_width: c.pointer_width,
            discovered: c.bodies.len(),
            annotated,
            checked: c.bodies.len() - omitted.len(),
            proven: reports
                .iter()
                .filter(|r| r.status == Status::Proven)
                .count(),
            omitted,
        });
        rows.append(&mut reports);
    }
    ensure!(!rows.is_empty(), "no verification results");
    Ok(Run {
        reports: rows,
        timings: (frontend, start.elapsed().as_micros()),
        coverage,
    })
}

fn run() -> Result<ExitCode> {
    let mut argv = env::args_os().skip(1).collect::<Vec<_>>();
    if argv.first().is_some_and(|a| a == "provably") {
        argv.remove(0);
    }
    let first = argv.first().and_then(|s| s.to_str()).unwrap_or("");
    match first {
        "check" => {
            argv.remove(0);
        }
        "doctor" => {
            ensure!(argv.len() == 1, "usage: cargo provably doctor");
            doctor()?;
            return Ok(ExitCode::SUCCESS);
        }
        "explain" => {
            ensure!(argv.len() == 2, "usage: cargo provably explain PV0001");
            let (id, msg) = CODES
                .iter()
                .find(|(code, _)| argv[1] == *code)
                .context("unknown diagnostic code")?;
            println!("{id} {msg}");
            return Ok(ExitCode::SUCCESS);
        }
        "recheck" => {
            #[derive(Parser)]
            struct Recheck {
                directory: PathBuf,
                #[arg(long, default_value_t = 30_000)]
                timeout_ms: u64,
            }
            let args = Recheck::parse_from(argv);
            ensure!(args.timeout_ms > 0, "require a positive timeout");
            runtime::check(runtime::Components::Recheck)?;
            antt::recheck(&tool("ANTT", "antt"), &args.directory, args.timeout_ms)?;
            println!(
                "Rechecked saved formulas and proof artifacts. Source freshness was not checked."
            );
            return Ok(ExitCode::SUCCESS);
        }
        "clean" => {
            #[derive(Parser)]
            struct Clean {
                #[arg(long)]
                manifest_path: Option<PathBuf>,
            }
            let clean = Clean::parse_from(argv);
            let root = project::workspace_root(&project::Options {
                manifest_path: clean.manifest_path,
                ..Default::default()
            })?;
            cache::clean(&root)?;
            println!("Cleared Provably Z3 cache for {}", root.display());
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    argv.insert(0, "cargo provably".into());
    let args = Args::parse_from(argv);
    if args.timings {
        timing::enable();
    }
    Ok(match check(&args) {
        Ok(run) => diagnostics::output(
            &run.reports,
            args.format,
            args.timings.then_some(run.timings),
            &run.coverage,
            args.coverage,
        ),
        Err(e) => {
            let path = args
                .file
                .as_ref()
                .or(args.manifest_path.as_ref())
                .cloned()
                .unwrap_or_else(|| "Cargo.toml".into());
            let span = Span {
                file: path.display().to_string(),
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
            };
            let mode = args.policy();
            let mut r = Report::new(
                args.function.unwrap_or_else(|| "<selection>".into()),
                span,
                mode,
            );
            let msg = format!("{e:#}");
            r.set(
                if msg.contains("cannot locate")
                    || msg.contains("missing compiler")
                    || msg.contains("invalid Provably installation")
                {
                    Status::Blocked
                } else {
                    Status::Unsupported
                },
                msg,
            );
            diagnostics::output(&[r], args.format, None, &[], false)
        }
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

#[cfg(test)]
mod tests {
    use super::matches_function;

    #[test]
    fn match_concrete_and_generic_paths_without_matching_type_arguments() {
        let check = |s| matches_function(s, "p::lib::p::", "math::min::<u8>");
        for input in [
            "min",
            "min::<u8>",
            "math::min",
            "math::min::<u8>",
            "p::lib::p::math::min::<u8>",
        ] {
            assert!(check(input), "{input}");
        }
        for input in ["<u8>", "min::<u16>", "math", "min::", "p::lib::p::min"] {
            assert!(!check(input), "{input}");
        }
        assert!(matches_function("len", "", "<Buffer as Read>::len"));
    }
}
