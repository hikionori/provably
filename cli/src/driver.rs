//! Locate the pinned compiler adapter, run it and validate its exchange format.
//! All compiler-private code lives in driver/, outside the application build.
use crate::{
    mir_data::{Crate, VERSION},
    process::run,
};
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const TOOLCHAIN: &str = "nightly-2026-08-15";
const INSTALL: &str =
    "run bash scripts/bootstrap-driver.sh and set PROVABLY_DRIVER to the resulting executable";
const MAX_INPUT: u64 = 64 * 1024 * 1024;

/// A portable install has its own tool manifest. A broken bundle must not
/// pick up tools from the developer checkout used to build it.
pub fn bundle() -> Option<PathBuf> {
    let root = env::current_exe().ok()?.parent()?.parent()?.to_path_buf();
    root.join("INSTALL.sha256").is_file().then_some(root)
}

/// Prefer explicit configuration. Never execute a tool discovered relative to
/// the directory of a project being verified.
pub fn locate() -> Result<PathBuf> {
    let path = if let Some(explicit) = env::var_os("PROVABLY_DRIVER") {
        PathBuf::from(explicit)
    } else {
        let sibling = env::current_exe()?.with_file_name("provably-driver");
        if sibling.is_file() || bundle().is_some() {
            sibling
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../driver/target/release/provably-driver")
        }
    };
    ensure!(
        path.is_file(),
        "missing compiler adapter {}. {INSTALL}",
        path.display()
    );
    Ok(path.canonicalize()?)
}

fn rustc() -> Result<PathBuf> {
    let _timer = crate::timing::start("toolchain_discovery");
    let output = run(
        Command::new("rustup").args(["which", "--toolchain", TOOLCHAIN, "rustc"]),
        15_000,
    )?;
    ensure!(
        output.status.success(),
        "cannot locate {TOOLCHAIN}. {INSTALL}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = PathBuf::from(std::str::from_utf8(&output.stdout)?.trim_end());
    ensure!(
        path.is_absolute() && path.is_file(),
        "invalid rustup compiler path"
    );
    Ok(path)
}

/// Configure both Cargo and direct invocations. The adapter records the fresh
/// destination in Cargo dependency information for each selected check unit.
pub fn configure(cmd: &mut Command, output: &Path) -> Result<()> {
    ensure!(
        output.is_absolute(),
        "expected absolute compiler output path"
    );
    let rustc = rustc()?;
    if crate::timing::enabled() {
        let _ = fs::File::create_new(crate::capture_timing::marker(output));
    }
    let sysroot = rustc
        .parent()
        .and_then(Path::parent)
        .context("invalid rustc path")?;
    let mut search = vec![sysroot.join("lib")];
    if let Some(paths) = env::var_os("LD_LIBRARY_PATH") {
        search.extend(env::split_paths(&paths));
    }
    cmd.env("RUSTUP_TOOLCHAIN", TOOLCHAIN)
        .env("RUSTC", &rustc)
        .env("RUSTC_WRAPPER", "")
        .env("RUSTC_WORKSPACE_WRAPPER", locate()?)
        .env("LD_LIBRARY_PATH", env::join_paths(search)?)
        .env_remove("PROVABLY_REPLAY_FUNCTION")
        .env("PROVABLY_OUTPUT", output);
    Ok(())
}

pub fn read(path: &Path) -> Result<Crate> {
    crate::timing::capture(path);
    let _timer = crate::timing::start("mir_decode");
    let metadata = fs::metadata(path)
        .with_context(|| format!("compiler did not capture {}", path.display()))?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_INPUT,
        "invalid or oversized compiler output"
    );
    let krate: Crate = serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("invalid compiler output. {INSTALL}"))?;
    ensure!(
        krate.version == VERSION,
        "compiler exchange format mismatch. {INSTALL}"
    );
    ensure!(
        matches!(krate.pointer_width, 16 | 32 | 64),
        "unsupported pointer width {}",
        krate.pointer_width
    );
    Ok(krate)
}

/// Compile one standalone source with already prepared contract markers.
/// No target paths are reused across invocations.
pub fn file(path: &Path) -> Result<Crate> {
    let dir = tempfile::tempdir()?;
    let capture = dir.path().join("crate.json");
    let source = path.canonicalize()?;
    let mut cmd = Command::new(locate()?);
    configure(&mut cmd, &capture)?;
    let compiler = crate::timing::start("driver");
    let output = run(
        cmd.args([
            "rustc",
            "--crate-type=lib",
            "--crate-name=subject",
            "--edition=2024",
            "--emit=metadata",
            "-Coverflow-checks=yes",
            "-Zmir-opt-level=0",
        ])
        .arg(format!("-Zdump-mir-dir={}.mir", capture.display()))
        .arg(&source)
        .current_dir(dir.path()),
        60_000,
    )?;
    drop(compiler);
    ensure!(
        output.status.success(),
        "rustc failed ({})\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let krate = read(&capture)?;
    ensure!(
        Path::new(&krate.source) == source && krate.name == "subject",
        "compiler captured the wrong standalone target"
    );
    Ok(krate)
}
