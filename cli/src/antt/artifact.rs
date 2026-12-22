//! Export only whole checked modules. In particular, never feed an existing
//! cache or user-supplied proof script to the elaborator.
use super::{Script, provenance};
use crate::ir::Problem;
use anyhow::{Result, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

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

fn manifest(dir: &Path, goals: usize, script: &Script) -> Result<Vec<u8>> {
    let proof = dir.join("core");
    ensure!(
        fs::symlink_metadata(&proof)?.is_dir()
            && fs::read_dir(&proof)?.count() == script.modules().count(),
        "unexpected proof directory contents"
    );
    let mut sums = serde_json::Map::new();
    for name in [
        "problem.json".into(),
        "Lib.antt".into(),
        "proof-dependencies.json".into(),
    ]
    .into_iter()
    .chain(script.modules().map(|name| format!("core/{name}.oantt")))
    {
        let hash = Sha256::digest(read(&dir.join(&name))?);
        sums.insert(name, format!("{hash:x}").into());
    }
    let mut manifest = json!({
        "format":"provably-antt-1",
        "compatible_rattle_revision":"3237c1496bb7566637d2bacf51c67d8c984d4e56",
        "native_extensions":["nat"], "axioms":[], "goals":goals, "sha256":sums,
    });
    if let Some(tactic) = script.plan.tactic {
        manifest[format!("{}_goals", tactic.name())] = json!(script.plan.goals);
    }
    Ok(serde_json::to_vec_pretty(&manifest)?)
}

pub(super) fn save(
    dir: &Path,
    problem: &Problem,
    script: &Script,
    cache: &Path,
    listing: &provenance::Evidence,
) -> Result<()> {
    let _timer = crate::timing::start("artifact_serialization");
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
    fs::write(stage.join("Lib.antt"), &script.source)?;
    fs::write(
        stage.join("proof-dependencies.json"),
        provenance::index(problem, listing, &script.plan)?,
    )?;
    fs::create_dir(stage.join("core"))?;
    for module in script.modules() {
        let name = format!("{module}.oantt");
        fs::copy(cache.join(&name), stage.join("core").join(name))?;
    }
    fs::write(
        stage.join("manifest.json"),
        manifest(stage, problem.goals.len(), script)?,
    )?;
    fs::rename(stage, dir)?;
    Ok(())
}

pub(super) fn load(dir: &Path) -> Result<Problem> {
    let data = read(&dir.join("problem.json"))?;
    let problem: Problem = serde_json::from_slice(&data)?;
    ensure!(
        serde_json::to_vec_pretty(&problem)? == data,
        "stored verification problem does not match the expected format"
    );
    Ok(problem)
}

pub(super) fn verify(dir: &Path, problem: &Problem, script: &Script) -> Result<Vec<u8>> {
    ensure!(
        read(&dir.join("manifest.json"))? == manifest(dir, problem.goals.len(), script)?,
        "proof manifest or checksums do not match"
    );
    ensure!(
        read(&dir.join("Lib.antt"))? == script.source.as_bytes(),
        "saved AnTT source does not match the verification conditions"
    );
    read(&dir.join("proof-dependencies.json"))
}
