//! Checked AnTT proofs. A tactic refusal is never a counterexample. A result
//! is successful only after the second checker accepts every named declaration.
mod artifact;
mod batch;
mod encoding;
mod provenance;
#[cfg(test)]
mod tests;

use crate::{ir::Problem, process::run};
use anyhow::{Context, Result, bail, ensure};
pub use batch::batch;
use serde_json::{Value, json};
use std::{
    fs, iter,
    path::Path,
    process::{Command, Output},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reflection {
    Ring,
    Linarith,
    Nlinarith,
}

impl Reflection {
    fn name(self) -> &'static str {
        match self {
            Self::Ring => "ring",
            Self::Linarith => "linarith",
            Self::Nlinarith => "nlinarith",
        }
    }

    fn refused(self, message: &str) -> bool {
        // Failure to construct the final 'tt' is a normal refusal only for
        // the specific reflected decision procedure used in this goal.
        match self {
            Self::Ring => {
                // The pretty-printer may normalize the expected Alike
                // proposition before rendering it. It must still be the
                // explicit negative result of the polynomial comparison
                // against the final Unit witness.
                (message.starts_with("expected type `SidesDiffer {C = ℕ} ")
                    && message.contains("`, but this has type `Unit"))
                    || (message.starts_with(
                        "computed as far as they go, the two types are `SidesDiffer {C = ℕ} ",
                    ) && message.contains("` (expected) and `Unit {0}` (found)")
                        && message.contains("expected type `Alike ")
                        && message.contains("ℕ_setting"))
                    // Larger normal forms show only the head of the
                    // computed type, after explaining the implicit level.
                    || (message.starts_with("expected type `Alike ℕ_setting (norm ℕ_setting ")
                        && message.contains("`, but this has type `Unit {?ℓ0}` — here `?ℓ0` is the level argument {ℓ} of `tt` (introduced at ")
                        && message.contains(") — computed as far as it goes, the expected one begins `SidesDiffer {C = ℕ} "))
            }
            // On large examples the pretty-printer first shows 'Passes' and
            // then the normalized mismatch as a separate comparison.
            Self::Linarith | Self::Nlinarith => {
                message.contains("`NotByTheseFacts`") && message.contains("`Unit")
            }
        }
    }
}

#[derive(Default)]
struct Plan {
    tactic: Option<Reflection>,
    // Sorted original goal indices, populated only after a tactic refusal.
    goals: Vec<usize>,
}

impl Plan {
    fn retry(problem: &Problem, refused: &[usize]) -> Option<Reflection> {
        let mut choices = refused
            .iter()
            .map(|i| encoding::fallback(&problem.goals[*i]));
        let choice = choices.next()??;
        choices
            .all(|candidate| candidate == Some(choice))
            .then_some(choice)
    }

    fn for_goal(&self, i: usize) -> Option<Reflection> {
        self.goals.binary_search(&i).ok().and(self.tactic)
    }

    fn ordered(&self) -> bool {
        matches!(
            self.tactic,
            Some(Reflection::Linarith | Reflection::Nlinarith)
        )
    }
}

#[derive(Default)]
struct Script {
    source: String,
    plan: Plan,
}

impl Script {
    // Exact import closures of our generated preludes at the pinned
    // revision. Never take module names or paths from a stored certificate.
    fn modules(&self) -> impl Iterator<Item = &'static str> {
        let dependencies = if self.plan.tactic.is_none() {
            "std.Path"
        } else {
            include_str!("antt/ring-modules.txt")
        };
        let extra = if self.plan.ordered() {
            include_str!("antt/order-modules.txt")
        } else {
            ""
        };
        iter::once("provably")
            .chain(dependencies.lines())
            .chain(extra.lines())
    }
}

fn declarations(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("goal{i}")).collect()
}

/// first_of reports one representative failure, sometimes a simp miss
/// rather than a refusal from omega or grind. Other RewriteNoOccurrence
/// findings (e.g. trying to unfold an axiom) are not ordinary search misses.
fn simp_miss(error: &Value, script: &Script, index: usize) -> bool {
    let name = format!("goal{index} ");
    error["kind"] == "RewriteNoOccurrence"
        && error["matter"]["class"] == "nothing-found"
        && error["matter"]["code"] == "simp-no-instance"
        && error["matter"]["tactic"]["spelled"] == "simp"
        && script.plan.for_goal(index).is_none()
        && script
            .source
            .lines()
            .any(|line| line.starts_with(&name) && line.contains(" first_of (simp h"))
}

fn search_miss(error: &Value) -> bool {
    matches!(
        error["kind"].as_str(),
        Some("NoProofFound" | "TacticRefused")
    ) && matches!(
        error["matter"]["class"].as_str(),
        Some("nothing-found" | "bound-met" | "not-yet-supported")
    )
}

/// Parse the pinned project's JSON response rather than trusting fragments of
/// human diagnostics. A change to this protocol should fail closed.
fn report(out: &Output, count: usize, script: &Script) -> Result<Vec<usize>> {
    let diagnostic = || {
        String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(2048)
            .collect::<String>()
    };
    let status = match out.status.code() {
        Some(3) if out.stdout.is_empty() => {
            // AnTT's emergency memory handlers cannot allocate a JSON report.
            let msg = diagnostic();
            if msg.contains("antt: out of room:") || msg.contains("antt: out of memory:") {
                bail!("AnTT resource limit exceeded: {msg}");
            }
            bail!("AnTT exited without a report: {msg}");
        }
        Some(code @ (0 | 1 | 3)) => code,
        _ => bail!("AnTT failed ({}): {}", out.status, diagnostic()),
    };
    let doc: Value = serde_json::from_slice(&out.stdout)
        .with_context(|| format!("invalid AnTT report: {}", diagnostic()))?;
    // The project report exposes total session seconds. Per-declaration
    // elaboration/admission clocks require a separate, single-file experiment.
    if let Some(seconds) = doc["seconds"].as_f64()
        && let Ok(elapsed) = std::time::Duration::try_from_secs_f64(seconds)
    {
        crate::timing::record("antt_report", elapsed);
    }
    ensure!(
        doc["exit_status"] == status
            && doc["caught"] == json!([])
            && doc["started_over"] == false
            && doc.get("cache_write_failure") == Some(&Value::Null),
        "AnTT reported a tool fault, restarted a check or could not write proof artifacts"
    );
    if status == 3 {
        // Exit three also covers elaborator errors and omitted bodies. Never
        // turn either into an ordinary timeout or a failed tactic.
        match doc["verdict"].as_str() {
            Some(kind @ ("step-limit" | "memory-limit" | "out-of-stack" | "out-of-memory")) => {
                bail!("AnTT resource limit exceeded ({kind})");
            }
            Some("rejected:elaborator-bug") => bail!("AnTT reported an internal elaborator bug"),
            Some("body-not-handed") => bail!("AnTT requested a missing proof body"),
            _ => bail!("invalid AnTT exit verdict: {}", doc["verdict"]),
        }
    }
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
            && doc.get("axioms").is_none()
            && doc.get("axioms_reached").is_none(),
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
        modules.len() == script.modules().count(),
        "unexpected AnTT module count"
    );
    for name in script.modules() {
        let m = modules
            .iter()
            .find(|m| m["name"] == name)
            .with_context(|| format!("missing AnTT module {name}"))?;
        ensure!(
            m["elaborated_this_run"] == true
                && m["reused_declarations"] == 0
                && m["checked_file"]["found"] == "not-found"
                && [
                    "admitted_by_signature",
                    "axioms",
                    "errors_outside",
                    "undetermined",
                    "with_holes"
                ]
                .iter()
                .all(|key| m["counts"][key] == 0),
            "incomplete or reused declarations in AnTT module {name}"
        );
        if name != "provably" || status == 0 {
            ensure!(
                m["verdict"] == "accepted"
                    && m["kernel_checked"] == true
                    && m["counts"]["rejected"] == 0
                    && m["checked_file"]["file_written"] == true
                    && m["checked_file"]["in_part"] == false
                    && m["checked_file"]["wrote"] == "a-checked-file",
                "unchecked or missing AnTT module {name}"
            );
        }
    }
    let module = modules
        .iter()
        .find(|m| m["name"] == "provably")
        .context("missing AnTT proof module")?;
    let counts = &module["counts"];
    if status == 0 {
        ensure!(
            doc["verdict"] == "accepted" && counts["admitted"] == count,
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
                && errors.iter().all(|e| {
                    search_miss(e)
                        || simp_miss(e, script, i)
                        || (e["kind"] == "TypeMismatch"
                            && e["matter"]["code"] == "type-of-a-term"
                            && script.plan.for_goal(i).is_some_and(|tactic| {
                                e["message"].as_str().is_some_and(|s| tactic.refused(s))
                            }))
                }),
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
    script: &Script,
    count: usize,
    timeout_ms: u64,
) -> Result<Vec<usize>> {
    let dir = dir.canonicalize()?;
    fs::create_dir(dir.join("src"))?;
    fs::create_dir(dir.join("core"))?;
    fs::write(dir.join("src/Lib.antt"), &script.source)?;
    let lib = antt.join("lib");
    let lib = lib
        .to_str()
        .context("unsupported non-UTF8 AnTT library path")?;
    let mut mounts = json!({"std":lib});
    if script.plan.tactic.is_some() {
        mounts["solver"] = json!(format!("{lib}/solver"));
        mounts["native"] = json!(format!("{lib}/native"));
    }
    if script.plan.ordered() {
        mounts["reals"] = json!(format!("{lib}/reals"));
        mounts["solver_examples"] = json!(format!("{lib}/solver/examples"));
    }
    fs::write(
        dir.join("antt-project.json"),
        serde_json::to_vec(&json!({
            "name":"provably","mounts":mounts,"native-extensions":["nat"]
        }))?,
    )?;
    let process_time = crate::timing::start("antt");
    let out = run(
        Command::new(antt.join("target/release/antt"))
            .current_dir(&dir)
            .env("ANTT_CACHE_DIR", dir.join("core"))
            .args(["report", "--declared", "-j", "1", "src"]),
        timeout_ms,
    )?;
    drop(process_time);
    report(&out, count, script)
}

fn core(
    antt: &Path,
    cache: &Path,
    script: &Script,
    count: usize,
    timeout_ms: u64,
) -> Result<provenance::Evidence> {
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
    let process_time = crate::timing::start("antt_core");
    let out = run(cmd.current_dir(cache.canonicalize()?).arg("."), timeout_ms)?;
    drop(process_time);
    checked_listing(&out, script, count)
}

fn checked_listing(out: &Output, script: &Script, count: usize) -> Result<provenance::Evidence> {
    if out.status.code() == Some(3) {
        bail!(
            "AnTT core resource limit exceeded: {}",
            String::from_utf8_lossy(&out.stderr)
                .chars()
                .take(500)
                .collect::<String>()
        );
    }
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
    let header = format!(
        "kernel: proved\n\".\": {} modules checked; not checked: 0 files with statements alone, \
         0 second files with the same items;",
        script.modules().count()
    );
    ensure!(
        text.starts_with(&header)
            && text
                .lines()
                .nth(3)
                .is_some_and(|s| s.starts_with("native extensions enabled: nat;")),
        "unexpected AnTT core checker or module set"
    );
    let (_, listing) = text
        .split_once("\nchecked: ")
        .context("missing AnTT listing")?;
    provenance::parse(listing, count)
}

struct Attempt {
    project: tempfile::TempDir,
    script: Script,
    refused: Vec<usize>,
}

fn solve(problem: &Problem, antt: &Path, timeout_ms: u64) -> Result<Attempt> {
    let mut plan = Plan::default();
    loop {
        let project = tempfile::tempdir()?;
        let script = Script {
            source: encoding::module(problem, &plan)?,
            plan,
        };
        let refused = check(
            antt,
            project.path(),
            &script,
            problem.goals.len(),
            timeout_ms,
        )?;
        // The imported solver has a much larger closure. Retry exactly once
        // when it could close the whole problem. No partially checked files
        // from the failed attempt enter the new project.
        if script.plan.tactic.is_none()
            && let Some(tactic) = Plan::retry(problem, &refused)
        {
            plan = Plan {
                tactic: Some(tactic),
                goals: refused,
            };
            continue;
        }
        return Ok(Attempt {
            project,
            script,
            refused,
        });
    }
}

/// A nonempty list identifies refused tactics only. No proof bundle is
/// certified in that case, even for declarations that elaborated successfully.
pub fn prove(
    problem: &Problem,
    antt: &Path,
    export: Option<&Path>,
    timeout_ms: u64,
) -> Result<Vec<usize>> {
    let count = problem.goals.len();
    let antt = antt
        .canonicalize()
        .context("cannot locate AnTT installation")?;
    let Attempt {
        project,
        script,
        refused,
    } = solve(problem, &antt, timeout_ms)?;
    if refused.is_empty() {
        let cache = project.path().join("core");
        let listing = core(&antt, &cache, &script, count, timeout_ms)?;
        if let Some(dir) = export {
            artifact::save(dir, problem, &script, &cache, &listing)?;
        }
    }
    Ok(refused)
}

/// Reprove the stored conditions, then compare the saved and freshly generated
/// statements and transitive listings. This says nothing about a new checkout.
pub fn recheck(antt: &Path, dir: &Path, timeout_ms: u64) -> Result<()> {
    recheck_problem(antt, dir, timeout_ms, &artifact::load(dir)?)
}

/// The source-bound path always reproves the compiler's own problem. A bundle
/// swapped after an earlier metadata comparison cannot change what we solve.
pub fn recheck_against(antt: &Path, dir: &Path, timeout_ms: u64, current: &Problem) -> Result<()> {
    ensure!(
        artifact::load(dir)? == *current,
        "proof problem differs from the current verification conditions"
    );
    recheck_problem(antt, dir, timeout_ms, current)
}

fn recheck_problem(antt: &Path, dir: &Path, timeout_ms: u64, problem: &Problem) -> Result<()> {
    let antt = antt
        .canonicalize()
        .context("cannot locate AnTT installation")?;
    let count = problem.goals.len();
    let Attempt {
        project,
        script,
        refused,
    } = solve(problem, &antt, timeout_ms)?;
    ensure!(
        refused.is_empty(),
        "saved verification conditions no longer prove: {refused:?}"
    );
    let index = artifact::verify(dir, problem, &script)?;
    let fresh = core(
        &antt,
        &project.path().join("core"),
        &script,
        count,
        timeout_ms,
    )?;
    let saved = core(&antt, &dir.join("core"), &script, count, timeout_ms)?;
    ensure!(
        saved == fresh,
        "saved AnTT statements or dependencies differ from the fresh check"
    );
    ensure!(
        index == provenance::index(problem, &saved, &script.plan)?,
        "saved proof dependency index differs from rechecked evidence"
    );
    Ok(())
}
