//! Pinned rustc workspace wrapper. Pass non-primary compiler invocations through.
#![feature(rustc_private)]
extern crate rustc_ast_pretty;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;

#[path = "../../cli/src/capture_timing.rs"]
mod capture_timing;
mod extract;
mod linkage;
#[path = "../../cli/src/mir_data.rs"]
mod mir_data;
mod model;
mod range;

use rustc_driver::{Callbacks, Compilation};
use rustc_interface::interface::Compiler;
use rustc_middle::ty::TyCtxt;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Instant,
};

struct Capture {
    cargo: bool,
    replay: Option<String>,
    result: Option<Result<mir_data::Crate, String>>,
    stage: Instant,
    timing: capture_timing::CaptureTiming,
}

impl Callbacks for Capture {
    fn config(&mut self, _: &mut rustc_interface::interface::Config) {
        self.timing.startup = std::mem::replace(&mut self.stage, Instant::now()).elapsed();
    }

    fn after_expansion<'tcx>(&mut self, _: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        use rustc_span::Symbol;
        self.timing.expansion = std::mem::replace(&mut self.stage, Instant::now()).elapsed();
        // Keep the unit's artifact name stable, while forcing the next
        // verification run (with a fresh output directory) through rustc.
        if let Ok(path) = env::var("PROVABLY_OUTPUT") {
            let key = Symbol::intern("PROVABLY_OUTPUT");
            let mut deps = tcx.sess.env_depinfo.borrow_mut();
            if deps
                .iter()
                .any(|(name, _)| *name == key || name.as_str() == "PROVABLY_REPLAY_FUNCTION")
            {
                self.result = Some(Err(
                    "PROVABLY_OUTPUT and PROVABLY_REPLAY_FUNCTION are reserved for verifier captures".into()
                ));
            }
            deps.insert((key, Some(Symbol::intern(&path))));
        }
        Compilation::Continue
    }

    fn after_analysis<'tcx>(&mut self, _: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        self.timing.analysis = std::mem::replace(&mut self.stage, Instant::now()).elapsed();
        self.result.get_or_insert_with(|| {
            if let Some(requested) = &self.replay
                && !public_host_function(tcx, requested)
            {
                return Err("Cargo replay requires a public, host-target free function".into());
            }
            extract::krate(tcx, self.cargo)
        });
        self.timing.extraction = std::mem::replace(&mut self.stage, Instant::now()).elapsed();
        Compilation::Continue
    }
}

// Replay only names a public function through its real module path. In
// particular, reject associated items, private modules and reexport aliases.
fn public_host_function(tcx: TyCtxt<'_>, requested: &str) -> bool {
    use rustc_hir::def::DefKind;
    use rustc_middle::ty::print::{with_no_trimmed_paths, with_no_visible_paths};
    if tcx.sess.target != tcx.sess.host {
        return false;
    }
    tcx.hir_crate_items(()).definitions().any(|local| {
        let id = local.to_def_id();
        if tcx.def_kind(id) != DefKind::Fn
            || !tcx.visibility(id).is_public()
            || with_no_trimmed_paths!(with_no_visible_paths!(tcx.def_path_str(id))) != requested
        {
            return false;
        }
        let mut parent = tcx.parent(id);
        while !parent.is_crate_root() {
            if tcx.def_kind(parent) != DefKind::Mod || !tcx.visibility(parent).is_public() {
                return false;
            }
            parent = tcx.parent(parent);
        }
        true
    })
}

fn target_output(output: &Path, args: &[String]) -> Result<Option<PathBuf>, String> {
    if !output.is_dir() {
        let nonce = format!("-Zdump-mir-dir={}.mir", output.display());
        return Ok(args.contains(&nonce).then(|| output.to_owned()));
    }
    if env::var("CARGO_PRIMARY_PACKAGE").as_deref() != Ok("1")
        || !args.iter().any(|a| a == "-Zmir-opt-level=0")
        || !args.iter().any(|a| a == "-Coverflow-checks=yes")
    {
        return Ok(None);
    }
    let mut is_bin = false;
    let mut is_lib = false;
    let mut linking = false;
    for (idx, arg) in args.iter().enumerate() {
        let emit = if arg == "--emit" {
            args.get(idx + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--emit=")
        };
        linking |= emit.is_some_and(|e| e.split(',').any(|out| out == "link"));
        let kind = if arg == "--crate-type" {
            args.get(idx + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--crate-type=")
        };
        for t in kind.into_iter().flat_map(|s| s.split(',')) {
            match t {
                "bin" => is_bin = true,
                "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro" => is_lib = true,
                _ => return Err(format!("unsupported crate type {t}")),
            }
        }
    }
    // Normal verification only captures check units. A separate opt-in
    // replay build captures a library being linked into its own rlib.
    let replay = env::var_os("PROVABLY_REPLAY_FUNCTION").is_some();
    if linking != replay || (replay && (!is_lib || is_bin)) {
        return Ok(None);
    }
    let name = if is_bin {
        // Build scripts are compiled as bin, without CARGO_BIN_NAME.
        let Ok(name) = env::var("CARGO_BIN_NAME") else {
            return Ok(None);
        };
        format!("bin-{name}.json")
    } else if is_lib {
        "lib.json".to_owned()
    } else {
        return Ok(None);
    };
    let package = env::var("CARGO_PKG_NAME").map_err(|e| e.to_string())?;
    if ![&name, &package]
        .iter()
        .all(|s| Path::new(s).file_name().is_some_and(|f| f == s.as_str()))
    {
        return Err("invalid target or package name".into());
    }
    Ok(Some(output.join(package).join(name)))
}

fn run() -> Result<ExitCode, String> {
    let start = Instant::now();
    let args: Vec<_> = env::args().skip(1).collect();
    let rustc = args
        .first()
        .ok_or("expected rustc path as first argument")?;
    let output = env::var_os("PROVABLY_OUTPUT").ok_or("missing PROVABLY_OUTPUT")?;
    let Some(path) = target_output(Path::new(&output), &args)? else {
        let status = Command::new(rustc)
            .args(&args[1..])
            .status()
            .map_err(|e| e.to_string())?;
        return Ok(ExitCode::from(status.code().unwrap_or(1) as u8));
    };
    let mut capture = Capture {
        cargo: Path::new(&output).is_dir(),
        replay: env::var("PROVABLY_REPLAY_FUNCTION").ok(),
        result: None,
        stage: start,
        timing: Default::default(),
    };
    rustc_driver::run_compiler(&args, &mut capture);
    capture.timing.finish = capture.stage.elapsed();
    let krate = capture.result.ok_or("compiler did not produce MIR")??;
    let serialization = Instant::now();
    let json = serde_json::to_vec(&krate).map_err(|e| e.to_string())?;
    fs::File::create_new(&path)
        .and_then(|mut f| f.write_all(&json))
        .map_err(|e| format!("could not create fresh MIR output {}: {e}", path.display()))?;
    capture.timing.serialization = serialization.elapsed();
    // Never use an environment variable or compiler flag to enable profiling.
    // The Rust program must see the same cfg and env! inputs in both runs.
    if capture_timing::marker(Path::new(&output)).is_file()
        && let Ok(file) = fs::File::create_new(path.with_extension("timing"))
    {
        let _ = serde_json::to_writer(file, &capture.timing);
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    rustc_driver::catch_with_exit_code(|| match run() {
        Ok(status) => status,
        Err(e) => {
            eprintln!("provably-driver: {e}");
            ExitCode::FAILURE
        }
    })
}
