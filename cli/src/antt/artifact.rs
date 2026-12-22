//! Export only whole checked modules. In particular, never feed an existing
//! cache or user-supplied proof script to the elaborator.
use super::{encoding, provenance};
use crate::ir::Problem;
use anyhow::{Result, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const MODULES: [&str; 2] = ["provably.oantt", "std.Path.oantt"];
const MAX_FILE: u64 = 64 * 1024 * 1024;

fn read(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_FILE,
        "invalid proof file {}",
        path.display()
    );
    Ok(fs::read(path)?)
}

fn manifest(dir: &Path, goals: usize) -> Result<Vec<u8>> {
    let proof = dir.join("core");
    ensure!(
        fs::symlink_metadata(&proof)?.is_dir() && fs::read_dir(&proof)?.count() == MODULES.len(),
        "unexpected proof directory contents"
    );
    let mut sums = serde_json::Map::new();
    for name in [
        "problem.json".into(),
        "Lib.antt".into(),
        "proof-dependencies.json".into(),
    ]
    .into_iter()
    .chain(MODULES.map(|name| format!("core/{name}")))
    {
        let hash = Sha256::digest(read(&dir.join(&name))?);
        sums.insert(name, format!("{hash:x}").into());
    }
    Ok(serde_json::to_vec_pretty(&json!({
        "format":"provably-antt-1",
        "compatible_rattle_revision":"3237c1496bb7566637d2bacf51c67d8c984d4e56",
        "native_extensions":["nat"], "axioms":[], "goals":goals, "sha256":sums,
    }))?)
}

pub(super) fn save(
    dir: &Path,
    problem: &Problem,
    source: &str,
    cache: &Path,
    listing: &str,
) -> Result<()> {
    if dir.try_exists()? {
        ensure!(
            fs::symlink_metadata(dir)?.is_dir() && fs::read_dir(dir)?.next().is_none(),
            "refusing to overwrite proof export {}",
            dir.display()
        );
    }
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let stage = temp.path();
    let data = serde_json::to_vec_pretty(problem)?;
    ensure!(
        serde_json::from_slice::<Problem>(&data)? == *problem,
        "proof problem cannot be serialized exactly"
    );
    fs::write(stage.join("problem.json"), data)?;
    fs::write(stage.join("Lib.antt"), source)?;
    fs::write(
        stage.join("proof-dependencies.json"),
        provenance::index(problem, listing)?,
    )?;
    fs::create_dir(stage.join("core"))?;
    for name in MODULES {
        fs::copy(cache.join(name), stage.join("core").join(name))?;
    }
    fs::write(
        stage.join("manifest.json"),
        manifest(stage, problem.goals.len())?,
    )?;
    fs::rename(stage, dir)?;
    Ok(())
}

pub(super) fn load(dir: &Path) -> Result<(Problem, String, Vec<u8>)> {
    let data = read(&dir.join("problem.json"))?;
    let problem: Problem = serde_json::from_slice(&data)?;
    ensure!(
        serde_json::to_vec_pretty(&problem)? == data,
        "stored verification problem does not match the expected format"
    );
    ensure!(
        read(&dir.join("manifest.json"))? == manifest(dir, problem.goals.len())?,
        "proof manifest or checksums do not match"
    );
    let source = encoding::module(&problem)?;
    ensure!(
        read(&dir.join("Lib.antt"))? == source.as_bytes(),
        "saved AnTT source does not match the verification conditions"
    );
    Ok((problem, source, read(&dir.join("proof-dependencies.json"))?))
}
