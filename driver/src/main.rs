//! Pinned rustc workspace wrapper. Pass non-primary compiler invocations through.
#![feature(rustc_private)]
extern crate rustc_ast_pretty;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;

mod extract;
#[path = "../../cli/src/mir_data.rs"]
mod mir_data;
mod range;

use rustc_driver::{Callbacks, Compilation};
use rustc_interface::interface::Compiler;
use rustc_middle::ty::TyCtxt;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

#[derive(Default)]
struct Capture(Option<Result<mir_data::Crate, String>>);

impl Callbacks for Capture {
    fn after_analysis<'tcx>(&mut self, _: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        self.0 = Some(extract::krate(tcx));
        Compilation::Continue
    }
}

fn target_output(output: &Path, args: &[String]) -> Result<Option<PathBuf>, String> {
    // This argument affects no program semantics. Cargo uses it to force
    // a fresh compilation of precisely the selected workspace targets.
    let nonce = format!("-Zdump-mir-dir={}.mir", output.display());
    if !args.contains(&nonce) {
        return Ok(None);
    }
    if !output.is_dir() {
        return Ok(Some(output.to_owned()));
    }
    if env::var("CARGO_PRIMARY_PACKAGE").as_deref() != Ok("1") {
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
    // A workspace member can also be built for the host as a proc macro
    // or dependency of a build script. Only capture the check unit.
    if linking {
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
    let mut capture = Capture::default();
    rustc_driver::run_compiler(&args, &mut capture);
    let krate = capture.0.ok_or("compiler did not produce MIR")??;
    let json = serde_json::to_vec(&krate).map_err(|e| e.to_string())?;
    fs::File::create_new(&path)
        .and_then(|mut f| f.write_all(&json))
        .map_err(|e| format!("could not create fresh MIR output {}: {e}", path.display()))?;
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
