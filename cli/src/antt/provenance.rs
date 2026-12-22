//! Index of the mathematical assumptions and the definitions used in each
//! *statement*. The second kernel gives only a count for proof-body dependencies.
use crate::ir::{Expr, Problem};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Serialize)]
struct ProofIndex {
    format: &'static str,
    listing_sha256: String,
    variables_sha256: String,
    entry_conditions: Vec<String>,
    definitions: BTreeMap<String, Vec<String>>,
    goals: Vec<Theorem>,
}

#[derive(Serialize)]
struct Theorem {
    name: String,
    premises: Vec<String>,
    claim: String,
    statement_sha256: String,
    statement_dependencies: Vec<String>,
    dependencies_including_body: usize,
    items_using_native_code: usize,
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn expression_id(expr: &Expr) -> Result<String> {
    Ok(hash(&serde_json::to_vec(expr)?))
}

/// The pinned `--show --hashes` protocol emits a paragraph per goal. Each lists
/// its statement's transitive definitions followed by the statement itself
/// and a dependency summary. Fail closed on a missing paragraph or field.
pub(super) fn index(problem: &Problem, listing: &str) -> Result<Vec<u8>> {
    let mut index = ProofIndex {
        format: "provably-proof-index-1",
        listing_sha256: hash(listing.as_bytes()),
        variables_sha256: hash(&serde_json::to_vec(&problem.vars)?),
        entry_conditions: problem
            .preconditions
            .iter()
            .map(expression_id)
            .collect::<Result<_>>()?,
        definitions: BTreeMap::new(),
        goals: Vec::new(),
    };
    let mut paragraphs = listing.split("\n\n").skip(1);
    for (i, goal) in problem.goals.iter().enumerate() {
        let name = format!("provably.goal{i}");
        let mut dependencies = Vec::new();
        let paragraph = paragraphs
            .next()
            .context("missing AnTT dependency paragraph")?;
        let mut lines = paragraph.lines();
        let statement = loop {
            let line = lines.next().context("incomplete AnTT definition list")?;
            if line == "-- built in" {
                continue;
            }
            if let Some(hash) =
                line.strip_prefix(&format!("-- content hash of the statement of \"{name}\": "))
            {
                break hash
                    .split_once(';')
                    .context("invalid AnTT statement hash")?
                    .0;
            }
            let (def, hashes) = line
                .strip_prefix("-- content hash of \"")
                .and_then(|l| l.split_once("\": "))
                .context("invalid AnTT dependency hash")?;
            let hashes: Vec<String> = hashes.split_whitespace().map(str::to_owned).collect();
            ensure!(
                !hashes.is_empty()
                    && hashes
                        .iter()
                        .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
                "invalid AnTT definition digest"
            );
            if let Some(earlier) = index.definitions.get(def) {
                ensure!(*earlier == hashes, "conflicting AnTT definition digests")
            } else {
                index.definitions.insert(def.to_owned(), hashes);
            }
            dependencies.push(def.to_owned());
        };
        let (total, native) = lines
            .next()
            .and_then(|s| s.strip_prefix("-- it rests on "))
            .and_then(|s| s.strip_suffix("; axioms: none"))
            .and_then(|s| s.split_once("; items that took an answer from native code: "))
            .context("missing AnTT dependency summary")?;
        index.goals.push(Theorem {
            name,
            premises: goal
                .facts
                .iter()
                .map(expression_id)
                .collect::<Result<_>>()?,
            claim: expression_id(&goal.claim)?,
            statement_sha256: statement.to_owned(),
            statement_dependencies: dependencies,
            dependencies_including_body: total
                .split_whitespace()
                .next()
                .context("missing AnTT dependency count")?
                .parse()?,
            items_using_native_code: native.parse()?,
        });
    }
    Ok(serde_json::to_vec_pretty(&index)?)
}
