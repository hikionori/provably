//! Opt-in telemetry for one CLI invocation, including its verification workers.
//! All measurements are inclusive. They never feed the proof or cache key.
use crate::capture_timing::CaptureTiming;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

type Samples = BTreeMap<&'static str, (Duration, u64)>;
pub type Values = BTreeMap<&'static str, u64>;
static MEASUREMENTS: OnceLock<Mutex<Samples>> = OnceLock::new();

pub fn enable() {
    MEASUREMENTS.get_or_init(|| Mutex::new(Samples::new()));
}

pub fn enabled() -> bool {
    MEASUREMENTS.get().is_some()
}

pub fn record(name: &'static str, elapsed: Duration) {
    if let Some(data) = MEASUREMENTS.get() {
        let mut locked = data.lock().unwrap_or_else(|e| e.into_inner());
        let (total, count) = locked.entry(name).or_default();
        *total = total.saturating_add(elapsed);
        *count = count.saturating_add(1);
    }
}

#[must_use]
pub struct Timer(&'static str, Option<Instant>);

pub fn start(name: &'static str) -> Timer {
    Timer(name, enabled().then(Instant::now))
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(start) = self.1 {
            record(self.0, start.elapsed());
        }
    }
}

pub fn capture(path: &Path) {
    if !enabled() {
        return;
    }
    // Best effort only. A previous driver revision may omit the side file.
    let read = || {
        let file = path.with_extension("timing");
        if !fs::symlink_metadata(&file).ok()?.is_file() {
            return None;
        }
        serde_json::from_reader::<_, CaptureTiming>(fs::File::open(file).ok()?.take(4096)).ok()
    };
    if let Some(t) = read() {
        record("rustc_startup", t.startup);
        record("expansion", t.expansion);
        record("analysis", t.analysis);
        record("mir_extraction", t.extraction);
        record("rustc_finish", t.finish);
        record("mir_serialization", t.serialization);
    } else {
        record("missing_driver_timing", Duration::ZERO);
    }
}

pub fn snapshot() -> (Values, Values) {
    // Stable columns also for phases skipped on a cache hit, an unsupported
    // input, or by the selected proof policy.
    let mut us = Values::new();
    for stage in [
        "runtime_check",
        "toolchain_discovery",
        "cargo",
        "driver",
        "rustc",
        "rustc_startup",
        "expansion",
        "analysis",
        "mir_extraction",
        "rustc_finish",
        "mir_serialization",
        "missing_driver_timing",
        "mir_decode",
        "source_preparation",
        "contract_extraction",
        "ir_construction",
        "symbolic_execution",
        "vc_generation",
        "validation",
        "normalization",
        "z3",
        "antt_encoding",
        "batches",
        "antt",
        "antt_report",
        "antt_core",
        "replay",
        "replay_execution",
        "cache_open",
        "cache_lookup",
        "cache_write",
        "artifact_serialization",
    ] {
        us.insert(stage, 0);
    }
    let mut counts = us.clone();
    if let Some(data) = MEASUREMENTS.get() {
        for (&name, &(duration, count)) in data.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            us.insert(name, duration.as_micros().try_into().unwrap_or(u64::MAX));
            counts.insert(name, count);
        }
    }
    (us, counts)
}
