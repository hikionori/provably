//! Checked AnTT proofs. A tactic refusal is never a counterexample. A result
//! is successful only after the second checker accepts every named declaration.
mod artifact;
mod encoding;
mod provenance;
#[cfg(test)]
mod tests;

use crate::{ir::Problem, process::run};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn declarations(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("goal{i}")).collect()
}

/// Parse the pinned project's JSON response rather than trusting fragments of
/// human diagnostics. A change to this protocol should fail closed.
fn report(out: &Output, count: usize) -> Result<Vec<usize>> {
    let diagnostic = || {
        String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(2048)
            .collect::<String>()
    };
    let status = match out.status.code() {
        Some(code @ (0 | 1)) => code,
        Some(3) => bail!("AnTT resource limit exceeded: {}", diagnostic()),
        _ => bail!("AnTT failed ({}): {}", out.status, diagnostic()),
    };
    let doc: Value = serde_json::from_slice(&out.stdout)
        .with_context(|| format!("invalid AnTT report: {}", diagnostic()))?;
    ensure!(
        doc["exit_status"] == status
            && doc["caught"] == json!([])
            && doc.get("cache_write_failure") == Some(&Value::Null),
        "AnTT reported a tool fault or could not write proof artifacts"
    );
    let trust = &doc["trust"];
    // 'clean' is false even in a fresh cache, since nat itself is trusted.
    ensure!(
        trust["native_extensions"] == json!(["nat"])
            && [
                "assumed",
                "native_warnings",
                "on_trust_by_module",
                "cached_with_natives"
            ]
            .iter()
            .all(|key| trust[key] == json!([]))
            && ["elaboration_from_cache", "plugins", "interfaces"]
                .iter()
                .all(|key| trust.get(key).is_none())
            && doc.get("axioms").is_none(),
        "unexpected AnTT assumptions, extensions, or cache use"
    );
    let expected = declarations(count);
    ensure!(
        doc["declared"] == json!({"provably":expected}),
        "AnTT declaration set does not match obligations"
    );
    let modules = doc["modules"]
        .as_array()
        .context("missing AnTT module list")?;
    ensure!(
        modules.len() == 2
            && modules
                .iter()
                .any(|m| m["name"] == "std.Path" && m["kernel_checked"] == true),
        "missing or unchecked AnTT library dependencies"
    );
    let module = modules
        .iter()
        .find(|m| m["name"] == "provably")
        .context("missing AnTT proof module")?;
    let counts = &module["counts"];
    ensure!(
        [
            "admitted_by_signature",
            "axioms",
            "errors_outside",
            "undetermined",
            "with_holes"
        ]
        .iter()
        .all(|key| counts[key] == 0),
        "incomplete AnTT declarations"
    );
    if status == 0 {
        ensure!(
            doc["verdict"] == "accepted"
                && module["kernel_checked"] == true
                && counts["admitted"] == count
                && counts["rejected"] == 0,
            "AnTT did not check all obligations"
        );
        return Ok(vec![]);
    }
    ensure!(
        doc["verdict"] == "rejected:user",
        "AnTT failed: {}",
        doc["verdict"]
    );
    let mut refused = Vec::new();
    for item in module["declaration_reports"]
        .as_array()
        .context("missing AnTT diagnostic list")?
    {
        if item["status"] == "admitted" {
            continue;
        }
        let i = expected
            .iter()
            .position(|s| item["name"] == *s)
            .context("unknown rejected AnTT goal")?;
        let errors = item["errors"].as_array().context("missing AnTT errors")?;
        ensure!(
            item["status"] == "rejected"
                && !errors.is_empty()
                && errors
                    .iter()
                    .all(|e| matches!(e["kind"].as_str(), Some("NoProofFound" | "TacticRefused"))),
            "AnTT failed at goal{i}: {}",
            item["errors"][0]["message"]
        );
        refused.push(i);
    }
    refused.sort_unstable();
    refused.dedup();
    ensure!(
        !refused.is_empty()
            && counts["rejected"] == refused.len()
            && counts["admitted"] == count - refused.len(),
        "unaccounted AnTT failures"
    );
    Ok(refused)
}

fn check(
    antt: &Path,
    dir: &Path,
    source: &str,
    count: usize,
    timeout_ms: u64,
) -> Result<Vec<usize>> {
    let dir = dir.canonicalize()?;
    fs::create_dir(dir.join("src"))?;
    fs::create_dir(dir.join("core"))?;
    fs::write(dir.join("src/Lib.antt"), source)?;
    let lib = antt.join("lib");
    let lib = lib
        .to_str()
        .context("unsupported non-UTF8 AnTT library path")?;
    fs::write(
        dir.join("antt-project.json"),
        serde_json::to_vec(&json!({
            "name":"provably","mounts":{"std":lib},"native-extensions":["nat"]
        }))?,
    )?;
    let out = run(
        Command::new(antt.join("target/release/antt"))
            .current_dir(&dir)
            .env("ANTT_CACHE_DIR", dir.join("core"))
            .args(["report", "--declared", "-j", "1", "src"]),
        timeout_ms,
    )?;
    report(&out, count)
}

fn core(antt: &Path, cache: &Path, count: usize, timeout_ms: u64) -> Result<String> {
    let mut cmd = Command::new(antt.join("target/release/antt-core"));
    cmd.args([
        "--allow-native-ext",
        "nat",
        "--hashes",
        "--kernel",
        "proved",
    ]);
    for i in 0..count {
        cmd.args(["--show", &format!("provably.goal{i}")]);
    }
    let out = run(cmd.current_dir(cache.canonicalize()?).arg("."), timeout_ms)?;
    let text = std::str::from_utf8(&out.stdout)?;
    ensure!(
        out.status.success() && text.lines().last() == Some("passed"),
        "AnTT core recheck failed ({}): {} {}",
        out.status,
        text.chars()
            .rev()
            .take(500)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>(),
        String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(500)
            .collect::<String>()
    );
    // The second line lists directory contents, including unrelated cache
    // records. Compare all subsequent lines: item counts, statement hashes,
    // every transitively referenced definition and the assumptions reports.
    ensure!(
        text.starts_with("kernel: proved\n\".\": 2 modules checked;")
            && text
                .lines()
                .nth(3)
                .is_some_and(|s| s.starts_with("native extensions enabled: nat;")),
        "unexpected AnTT core checker or module set"
    );
    let mut statements = text
        .lines()
        .filter_map(|l| l.strip_prefix("-- content hash of the statement of "));
    for i in 0..count {
        let hash = statements
            .next()
            .and_then(|s| s.strip_prefix(&format!("\"provably.goal{i}\": ")))
            .and_then(|s| s.strip_suffix("; 0 level parameters"))
            .context("missing AnTT statement hash")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "malformed AnTT statement hash"
        );
    }
    ensure!(
        statements.next().is_none()
            && text
                .lines()
                .filter(|s| s.starts_with("-- it rests on ") && s.ends_with("axioms: none"))
                .count()
                == count,
        "AnTT core response missing requested statements or using axioms"
    );
    let (_, listing) = text
        .split_once("\nchecked: ")
        .context("missing AnTT listing")?;
    Ok(listing.to_owned())
}

/// A nonempty list identifies refused tactics only. No proof bundle is
/// certified in that case, even for declarations that elaborated successfully.
pub fn prove(
    problem: &Problem,
    antt: &Path,
    export: Option<&Path>,
    timeout_ms: u64,
) -> Result<Vec<usize>> {
    let source = encoding::module(problem)?;
    let count = problem.goals.len();
    let antt = antt
        .canonicalize()
        .context("cannot locate AnTT installation")?;
    let project = tempfile::tempdir()?;
    let refused = check(&antt, project.path(), &source, count, timeout_ms)?;
    if refused.is_empty() {
        let cache = project.path().join("core");
        let listing = core(&antt, &cache, count, timeout_ms)?;
        if let Some(dir) = export {
            artifact::save(dir, problem, &source, &cache, &listing)?;
        }
    }
    Ok(refused)
}

/// Reprove the stored conditions, then compare the saved and freshly generated
/// statements and transitive listings. This says nothing about a new checkout.
pub fn recheck(antt: &Path, dir: &Path, timeout_ms: u64) -> Result<()> {
    let antt = antt
        .canonicalize()
        .context("cannot locate AnTT installation")?;
    let (problem, source, index) = artifact::load(dir)?;
    let count = problem.goals.len();
    let project = tempfile::tempdir()?;
    let refused = check(&antt, project.path(), &source, count, timeout_ms)?;
    ensure!(
        refused.is_empty(),
        "saved verification conditions no longer prove: {refused:?}"
    );
    let fresh = core(&antt, &project.path().join("core"), count, timeout_ms)?;
    let saved = core(&antt, &dir.join("core"), count, timeout_ms)?;
    ensure!(
        saved == fresh,
        "saved AnTT statements or dependencies differ from the fresh check"
    );
    ensure!(
        index == provenance::index(&problem, &saved)?,
        "saved proof dependency index differs from rechecked evidence"
    );
    Ok(())
}
