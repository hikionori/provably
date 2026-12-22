//! Index of the mathematical assumptions and the definitions used in each
//! *statement*. The second kernel gives only a count for proof-body dependencies.
use super::{Plan, Reflection, encoding};
use crate::ir::{Expr, Problem};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Evidence {
    pub text: String,
    definitions: BTreeMap<String, Vec<String>>,
    statements: Vec<Statement>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Statement {
    name: String,
    statement_sha256: String,
    statement_dependencies: Vec<String>,
    dependencies_including_body: usize,
    items_using_native_code: usize,
}

#[derive(Serialize)]
struct ProofIndex<'a> {
    format: &'static str,
    listing_sha256: String,
    variables_sha256: String,
    entry_conditions: Vec<String>,
    definitions: &'a BTreeMap<String, Vec<String>>,
    goals: Vec<Theorem<'a>>,
}

#[derive(Serialize)]
struct Theorem<'a> {
    #[serde(flatten)]
    statement: &'a Statement,
    premises: Vec<String>,
    claim: String,
    strategy: Strategy,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Strategy {
    // The pinned report does not say which first_of alternative succeeded.
    FirstOf {
        #[serde(skip_serializing_if = "Option::is_none")]
        checked_lemmas: Option<String>,
        candidates: Vec<String>,
        winner: Option<&'static str>,
    },
    Reflection {
        function: &'static str,
    },
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn expression_id(expr: &Expr) -> Result<String> {
    Ok(hash(&serde_json::to_vec(expr)?))
}

fn is_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parse one paragraph per requested theorem, even without an export. An
/// independent hash count and summary count would miss a misplaced summary.
pub(super) fn parse(text: &str, count: usize) -> Result<Evidence> {
    ensure!(count > 0, "missing AnTT statements");
    let mut paragraphs = text
        .strip_suffix("\npassed\n")
        .context("truncated AnTT evidence")?
        .split("\n\n");
    const NATIVE: &str =
        " items\nnative extensions enabled: nat; items that took an answer from native code: ";
    let (items, native_items) = paragraphs
        .next()
        .and_then(|s| s.split_once(NATIVE))
        .context("invalid AnTT item counts or native extensions")?;
    ensure!(
        items.parse::<usize>()? >= count && native_items.parse::<usize>().is_ok(),
        "invalid AnTT dependency totals"
    );
    let mut definitions = BTreeMap::new();
    let mut statements = Vec::with_capacity(count);
    for i in 0..count {
        let name = format!("provably.goal{i}");
        let mut dependencies = Vec::new();
        let paragraph = paragraphs
            .next()
            .context("missing AnTT dependency paragraph")?;
        let mut lines = paragraph.lines();
        let statement = loop {
            let line = lines.next().context("incomplete AnTT definition list")?;
            if let Some(hash) =
                line.strip_prefix(&format!("-- content hash of the statement of \"{name}\": "))
            {
                break hash
                    .strip_suffix("; 0 level parameters")
                    .filter(|s| is_digest(s))
                    .context("invalid AnTT statement hash")?;
            }
            let line = if line == "-- built in" {
                lines.next().context("missing AnTT built-in definition")?
            } else {
                line
            };
            let (def, hashes) = line
                .strip_prefix("-- content hash of \"")
                .and_then(|l| l.split_once("\": "))
                .context("invalid AnTT dependency hash")?;
            let hashes: Vec<String> = hashes.split_whitespace().map(str::to_owned).collect();
            ensure!(
                !def.is_empty()
                    && (1..=2).contains(&hashes.len())
                    && hashes.iter().all(|s| is_digest(s)),
                "invalid AnTT definition digest"
            );
            if let Some(earlier) = definitions.get(def) {
                ensure!(*earlier == hashes, "conflicting AnTT definition digests")
            } else {
                definitions.insert(def.to_owned(), hashes);
            }
            dependencies.push(def.to_owned());
        };
        let (total, native) = lines
            .next()
            .and_then(|s| s.strip_prefix("-- it rests on "))
            .and_then(|s| s.strip_suffix("; axioms: none"))
            .and_then(|s| s.split_once("; items that took an answer from native code: "))
            .context("missing AnTT dependency summary or unexpected axioms")?;
        let total: usize = total
            .strip_suffix(" other items")
            .or_else(|| total.strip_suffix(" other item"))
            .context("missing AnTT dependency count")?
            .parse()?;
        let native: usize = native.parse()?;
        // The transitive closure includes built-ins outside the input
        // modules, so it may exceed the module-level checked item count.
        ensure!(
            lines.next().is_none()
                && !dependencies.is_empty()
                && dependencies.len() <= total
                && native <= total.saturating_add(1),
            "malformed AnTT dependency paragraph for {name}"
        );
        statements.push(Statement {
            name,
            statement_sha256: statement.to_owned(),
            statement_dependencies: dependencies,
            dependencies_including_body: total,
            items_using_native_code: native,
        });
    }
    ensure!(
        paragraphs.next().is_none(),
        "extra AnTT evidence paragraphs"
    );
    Ok(Evidence {
        text: text.to_owned(),
        definitions,
        statements,
    })
}

pub(super) fn index(problem: &Problem, evidence: &Evidence, plan: &Plan) -> Result<Vec<u8>> {
    ensure!(
        evidence.statements.len() == problem.goals.len(),
        "AnTT statement count differs"
    );
    let mut index = ProofIndex {
        format: "provably-proof-index-2",
        listing_sha256: hash(evidence.text.as_bytes()),
        variables_sha256: hash(&serde_json::to_vec(&problem.vars)?),
        entry_conditions: problem
            .preconditions
            .iter()
            .map(expression_id)
            .collect::<Result<_>>()?,
        definitions: &evidence.definitions,
        goals: Vec::new(),
    };
    for (i, goal) in problem.goals.iter().enumerate() {
        let strategy = match plan.for_goal(i) {
            None => Strategy::FirstOf {
                checked_lemmas: encoding::local_lemmas(&problem.vars, goal),
                candidates: encoding::candidates(goal),
                winner: None,
            },
            Some(tactic) => Strategy::Reflection {
                function: match tactic {
                    Reflection::Ring => "solver.Ring.ring",
                    Reflection::Linarith => "solver.Linarith.linarith",
                    Reflection::Nlinarith => "solver.Linarith.nlinarith",
                },
            },
        };
        index.goals.push(Theorem {
            statement: &evidence.statements[i],
            premises: goal
                .facts
                .iter()
                .map(expression_id)
                .collect::<Result<_>>()?,
            claim: expression_id(&goal.claim)?,
            strategy,
        });
    }
    Ok(serde_json::to_vec_pretty(&index)?)
}
