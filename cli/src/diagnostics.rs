mod human;

use crate::{
    execute::Flow,
    ir::Problem,
    mir_data::{Body, Span},
    mode::{Mode, Provenance, Screening},
    replay::Replay,
    spec::Specification,
};
use serde::Serialize;
use serde_json::json;
use std::{collections::BTreeMap, process::ExitCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Status {
    Proven,
    Disproven,
    Unknown,
    Unsupported,
    Blocked,
    InternalError,
}

pub const CODES: [(&str, &str); 7] = [
    (
        "PV0000",
        "All obligations passed for feasible entry conditions. Check the backend and assumptions.",
    ),
    (
        "PV0001",
        "A model reproduced a panic or postcondition violation in compiled Rust. Inspect the replay arguments.",
    ),
    (
        "PV0002",
        "Proof search was inconclusive. A candidate model can describe an abstract call result or a path that never executes.",
    ),
    (
        "PV0003",
        "The requested program or specification is outside the supported subset. Inspect the rejected construct.",
    ),
    (
        "PV0004",
        "A dependency, recursive cycle, selection or required tool prevented verification. Resolve it before relying on this function.",
    ),
    (
        "PV0005",
        "A tool failed or returned inconsistent data. Check the toolchain with cargo provably doctor.",
    ),
    (
        "PV0006",
        "No input satisfies the declared conditions and machine ranges. Check preconditions, assumptions and invariants.",
    ),
];

/// An undischarged obligation is not itself a confirmed Rust violation.
#[derive(Debug, Serialize)]
pub struct OpenGoal {
    pub index: usize,
    pub kind: String,
    pub span: Span,
}

/// Optional inspection data, never an input to a proof or replay.
#[derive(Debug, Serialize)]
pub struct Trace {
    pub version: u32,
    pub pointer_width: u8,
    pub body: Body,
    pub inputs: usize,
    pub problem: Problem,
    pub normalized: Problem,
    #[serde(flatten)]
    pub flow: Flow,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub function: String,
    pub status: Status,
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub backend: &'static str,
    pub mode: Mode,
    pub provenance: Provenance,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screening: Option<Screening>,
    pub assumptions: Vec<String>,
    pub specification: Specification,
    pub dependencies: Vec<String>,
    pub obligations: usize,
    pub exit_invariant_goals: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open_goals: Vec<OpenGoal>,
    pub counterexample: Option<BTreeMap<String, String>>,
    pub replay: Option<Replay>,
    pub cached: bool,
    pub level: Option<&'static str>,
    pub artifact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_level: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<Box<Trace>>,
}

impl Report {
    pub fn new(function: String, span: Span, mode: Mode) -> Self {
        Self {
            function,
            status: Status::InternalError,
            code: "PV0005",
            message: String::new(),
            span,
            backend: mode.backend(),
            mode,
            provenance: Provenance::InternalError,
            screening: None,
            assumptions: vec![],
            specification: Specification::default(),
            dependencies: vec![],
            obligations: 0,
            exit_invariant_goals: 0,
            open_goals: Vec::new(),
            counterexample: None,
            replay: None,
            cached: false,
            level: None,
            artifact: None,
            evidence_level: None,
            trace: None,
        }
    }
    pub fn set(&mut self, status: Status, message: impl Into<String>) {
        self.provenance = match status {
            Status::Proven if self.mode.kernel() => Provenance::KernelChecked,
            Status::Proven => Provenance::SolverVerified,
            Status::Disproven => Provenance::ConcreteCounterexample,
            Status::Unknown if self.counterexample.is_some() => Provenance::UnconfirmedCandidate,
            Status::Unknown => Provenance::Unknown,
            Status::Unsupported => Provenance::Unsupported,
            Status::Blocked => Provenance::Blocked,
            Status::InternalError => Provenance::InternalError,
        };
        self.level = (status == Status::Proven).then_some(
            if self.specification.ensures.is_empty()
                && self.specification.frames.is_empty()
                && self.exit_invariant_goals == 0
            {
                "L2"
            } else if !self.dependencies.is_empty()
                || self.exit_invariant_goals > 0
                || !self.specification.frames.is_empty()
            {
                "L4"
            } else {
                "L3"
            },
        );
        self.evidence_level =
            (status == Status::Proven && self.mode.kernel() && self.artifact.is_some())
                .then_some("L5");
        self.status = status;
        self.code = CODES[status as usize].0;
        self.message = message.into();
    }
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Format {
    Human,
    Json,
    Sarif,
}

#[derive(Debug, Serialize)]
pub struct Coverage {
    pub target: String,
    /// Compiler-reported target and features of this Cargo unit after resolution.
    pub target_triple: String,
    pub features: Vec<String>,
    pub pointer_width: u8,
    pub discovered: usize,
    pub annotated: usize,
    pub checked: usize,
    pub proven: usize,
    pub omitted: Vec<String>,
}

fn uri(file: &str) -> String {
    use std::fmt::Write;
    let mut result = if file.starts_with('/') {
        "file://".to_owned()
    } else {
        String::new()
    };
    for byte in file.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            result.push(byte as char);
        } else {
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    result
}

fn region(span: &Span) -> serde_json::Value {
    let start = (span.line.max(1), span.column.max(1));
    let end = (span.end_line, span.end_column);
    let mut region = json!({"startLine":start.0,"startColumn":start.1});
    if end > start && end.1 > 0 {
        region["endLine"] = json!(end.0);
        region["endColumn"] = json!(end.1);
    }
    region
}

fn sarif(reports: &[Report], coverage: &[Coverage]) -> serde_json::Value {
    let results=reports.iter().filter(|r|r.status!=Status::Proven).map(|r|json!({
        "ruleId":r.code,"level":"error",
        "message":{"text":format!("{}: {}",r.function,r.message)},
        "locations":[{"physicalLocation":{"artifactLocation":{"uri":uri(&r.span.file)},"region":region(&r.span)}}],
        "properties":r
    })).collect::<Vec<_>>();
    let rules = CODES
        .iter()
        .map(|(id, s)| json!({"id":id,"shortDescription":{"text":s}}))
        .collect::<Vec<_>>();
    json!({"version":"2.1.0","$schema":"https://json.schemastore.org/sarif-2.1.0.json","runs":[{
        "tool":{"driver":{"name":"Provably","version":env!("CARGO_PKG_VERSION"),"rules":rules}},
        "results":results,"columnKind":"unicodeCodePoints","properties":{
            "coverage":coverage,"checked":coverage.iter().map(|c|c.checked).sum::<usize>(),"proven":coverage.iter().map(|c|c.proven).sum::<usize>(),
            "verification":reports.iter().map(|r|json!({"function":r.function,"mode":r.mode,"backend":r.backend,"provenance":r.provenance})).collect::<Vec<_>>()
        }
    }]})
}

pub fn output(
    reports: &[Report],
    format: Format,
    timing: Option<(u128, u128)>,
    coverage: &[Coverage],
    show_coverage: bool,
) -> ExitCode {
    match format {
        Format::Json => {
            // Stream directly. An IR literal may need all of i128, which the
            // intermediate serde_json::Value number representation cannot hold.
            #[derive(Serialize)]
            struct Document<'a> {
                schema_version: u32,
                results: &'a [Report],
                coverage: &'a [Coverage],
                #[serde(skip_serializing_if = "Option::is_none")]
                timings: Option<serde_json::Value>,
                #[serde(skip_serializing_if = "Option::is_none")]
                timings_us: Option<crate::timing::Values>,
                #[serde(skip_serializing_if = "Option::is_none")]
                counts: Option<crate::timing::Values>,
            }
            let (timings_us, counts) = timing.map(|_| crate::timing::snapshot()).unzip();
            let doc = Document {
                schema_version: 1,
                results: reports,
                coverage,
                timings: timing.map(|(f, v)| json!({"frontend_us":f,"verification_us":v})),
                timings_us,
                counts,
            };
            if let Err(error) = serde_json::to_writer(std::io::stdout().lock(), &doc) {
                eprintln!("Failed to write verification report: {error}");
                return ExitCode::from(2);
            }
            println!();
        }
        Format::Sarif => println!("{}", sarif(reports, coverage)),
        Format::Human => {
            for r in reports {
                if r.status == Status::Proven {
                    println!(
                        "PROVED {} · {} obligations · {}{} · {} · {} · {:?}",
                        r.function,
                        r.obligations,
                        r.backend,
                        if r.cached { " (cached)" } else { "" },
                        r.level.unwrap_or("unchecked"),
                        r.mode.name(),
                        r.provenance
                    );
                } else {
                    eprintln!(
                        "UNPROVED {} · {} {:?} · {}:{}:{} · {} · {:?}\n  {}",
                        r.function,
                        r.code,
                        r.status,
                        r.span.file,
                        r.span.line,
                        r.span.column,
                        r.mode.name(),
                        r.provenance,
                        r.message
                    );
                    human::failure(r);
                }
                if let Some(dir) = &r.artifact {
                    println!("  L5 formula artifact {dir}");
                }
                if !r.specification.invariants.is_empty() {
                    eprintln!(
                        "  {} invariants: {}",
                        r.function,
                        r.specification.invariants.join(", ")
                    );
                }
                if !r.specification.requires.is_empty() {
                    eprintln!(
                        "  {} requires · {}",
                        r.function,
                        r.specification.requires.join(", ")
                    );
                }
                if !r.specification.assumes.is_empty() {
                    eprintln!(
                        "  {} trusted assumptions · {}",
                        r.function,
                        r.specification.assumes.join(", ")
                    );
                }
                if !r.dependencies.is_empty() {
                    eprintln!(
                        "  {} dependencies: {}",
                        r.function,
                        r.dependencies.join(", ")
                    );
                }
                if let Some(trace) = &r.trace {
                    human::obligations(r, trace);
                }
            }
            if reports
                .iter()
                .any(|r| r.provenance == Provenance::SolverVerified)
            {
                eprintln!(
                    "Fast mode trusts Z3 for these proofs. Use --mode strict for independently rechecked AnTT evidence."
                );
            }
            for c in coverage {
                if show_coverage || !c.omitted.is_empty() {
                    eprintln!(
                        "{} · {} proven of {} checked · {} annotated of {} functions",
                        c.target, c.proven, c.checked, c.annotated, c.discovered
                    );
                    if show_coverage && !c.omitted.is_empty() {
                        eprintln!("  outside selection: {}", c.omitted.join(", "));
                    } else if !c.omitted.is_empty() {
                        eprintln!(
                            "  {} outside selection · use --coverage to list them",
                            c.omitted.len()
                        );
                    }
                }
            }
            if let Some((f, v)) = timing {
                eprintln!("frontend {f} µs, verification {v} µs");
                let (totals, counts) = crate::timing::snapshot();
                for (key, count) in counts {
                    if count > 0 {
                        eprintln!("  {key} × {count} · {} µs inclusive", totals[key]);
                    }
                }
            }
        }
    }
    if reports.is_empty()
        || reports.iter().any(|r| {
            matches!(
                r.status,
                Status::InternalError | Status::Unsupported | Status::Blocked
            )
        })
    {
        ExitCode::from(2)
    } else if reports.iter().all(|r| r.status == Status::Proven) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
