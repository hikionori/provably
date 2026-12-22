//! Verification policy. The same mode applies to every reachable function.
use crate::smt::Answer;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Trust Z3 for feasible entry and validity. Allows the private Z3 cache.
    Fast,
    /// Require freshly rechecked AnTT proofs. Use Z3 for feasibility and replay.
    Strict,
    /// Screen with Z3, then require AnTT and core rechecking for any success.
    Hybrid,
}

impl Mode {
    pub fn kernel(self) -> bool {
        self != Self::Fast
    }

    pub fn backend(self) -> &'static str {
        if self.kernel() { "antt" } else { "z3" }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Strict => "strict",
            Self::Hybrid => "hybrid",
        }
    }

    /// SAT is a candidate failing obligation, never a proof of a Rust bug.
    /// UNKNOWN carries no information. A hybrid success, including for a
    /// solver-unknown goal, must go through the full kernel path.
    pub fn needs_proof(self, answers: &[Answer]) -> bool {
        match self {
            Self::Strict => true,
            Self::Hybrid => !answers.contains(&Answer::Sat),
            Self::Fast => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Provenance {
    SolverVerified,
    KernelChecked,
    ConcreteCounterexample,
    UnconfirmedCandidate,
    Unknown,
    Unsupported,
    Blocked,
    InternalError,
}

#[derive(Default, Debug, Serialize)]
pub struct Screening {
    pub sat: usize,
    pub unsat: usize,
    pub unknown: usize,
}

impl Screening {
    pub fn from_answers(answers: &[Answer]) -> Self {
        let mut summary = Self::default();
        for answer in answers {
            match answer {
                Answer::Sat => summary.sat += 1,
                Answer::Unsat => summary.unsat += 1,
                Answer::Unknown => summary.unknown += 1,
            }
        }
        summary
    }
}
