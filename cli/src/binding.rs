//! Bind an exported problem to the actual compiler capture. The binding is a
//! reproducibility check, not a signature. Only fresh translation and exact
//! problem comparison can justify reusing a certificate for this invocation.
use crate::{diagnostics::Report, driver, ir::Problem, mir_data::Crate};
use anyhow::{Result, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn metadata(c: &Crate, r: &Report, src: Option<&str>, features: &[String]) -> Result<Vec<u8>> {
    let _timer = crate::timing::start("artifact_serialization");
    let mut capture = Sha256::new();
    serde_json::to_writer(&mut capture, c)?;
    let mut data = json!({
        "version":1,
        "toolchain":driver::TOOLCHAIN,
        "adapter_version":c.version,
        "target_pointer_width":c.pointer_width,
        "capture_sha256":format!("{:x}",capture.finalize()),
        "prepared_source_sha256":src.map(|s|hash(s.as_bytes())),
        "function":r.function,
        "dependencies":r.dependencies,
        "specification":r.specification,
        "entry_feasibility":"sat (Z3)",
        "proof":"AnTT + antt-core with native naturals"
    });
    // A non-incremental binary does not necessarily have a crate hash.
    // Its captured body may be identical across two Cargo configurations.
    if src.is_none() {
        data["version"] = json!(2);
        data["cargo_features"] = json!(features);
        data["target_triple"] = json!(c.target);
    }
    Ok(serde_json::to_vec_pretty(&data)?)
}

pub fn write(dir: &Path, data: &[u8]) -> Result<()> {
    let _timer = crate::timing::start("artifact_serialization");
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(data)?;
    f.persist_noclobber(dir.join("binding.json"))?;
    Ok(())
}

pub fn check(dir: &Path, expected: &[u8], problem: &Problem) -> Result<()> {
    for (file, bytes) in [
        ("binding.json", expected),
        ("problem.json", &serde_json::to_vec_pretty(problem)?),
    ] {
        let path = dir.join(file);
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && meta.len() == bytes.len() as u64 && fs::read(&path)? == bytes,
            "proof no longer matches the selected program ({file})"
        );
    }
    Ok(())
}
