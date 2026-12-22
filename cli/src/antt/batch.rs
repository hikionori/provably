//! Submit independent, dependency-ready functions in one fresh AnTT project.
//! No statement takes a premise or binder from its neighbours. The original
//! problem for each function remains intact for diagnostics and retries.
use super::{Plan, Script, check, core, encoding, prove};
use crate::ir::Problem;
use anyhow::{Context, Result, ensure};
use std::path::Path;

/// A native attempt with *any* refusal provides diagnostics alone. The whole
/// project and cache go away before a successful subset can be checked.
fn native(problems: &[&Problem], antt: &Path, timeout_ms: u64) -> Result<Vec<(usize, usize)>> {
    let _timer = crate::timing::start("batches");
    let plan = Plan::default();
    let encoding::Encoded { source, owners } = encoding::encode(problems, &plan)?;
    let script = Script { source, plan };
    let dir = tempfile::tempdir()?;
    let refused = check(antt, dir.path(), &script, owners.len(), timeout_ms)?;
    if refused.is_empty() {
        core(
            antt,
            &dir.path().join("core"),
            &script,
            owners.len(),
            timeout_ms,
        )?;
    }
    refused
        .into_iter()
        .map(|i| owners.get(i).copied().context("unbound batch goal"))
        .collect()
}

/// Each output position corresponds to the input at that position. Only an
/// empty failure list backed by a complete kernel recheck can mean success.
/// A tool fault aborts the batch so callers can run isolated checks instead.
pub fn batch(problems: &[&Problem], root: &Path, timeout_ms: u64) -> Result<Vec<Vec<usize>>> {
    let antt = root
        .canonicalize()
        .context("cannot locate AnTT installation")?;
    let failed = native(problems, &antt, timeout_ms)?;
    let mut results = vec![vec![]; problems.len()];
    if failed.is_empty() {
        return Ok(results);
    }
    for (id, local) in failed {
        results[id].push(local);
    }
    // Even an admitted goal in a partially rejected module is unverified.
    // Rebuild only complete candidate functions in a new private project.
    let remaining: Vec<_> = problems
        .iter()
        .zip(&results)
        .filter_map(|(&p, failures)| failures.is_empty().then_some(p))
        .collect();
    if !remaining.is_empty() {
        ensure!(
            native(&remaining, &antt, timeout_ms)?.is_empty(),
            "inconsistent AnTT results after isolating rejected functions"
        );
    }
    for (&problem, failures) in problems.iter().zip(&mut results) {
        if Plan::retry(problem, failures).is_some() {
            *failures = prove(problem, &antt, None, timeout_ms)?;
        }
    }
    Ok(results)
}
