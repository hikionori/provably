//! Optional compiler measurements. This file is shared with the pinned
//! wrapper. It is deliberately separate from the MIR exchange and its hash.
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub fn marker(output: &Path) -> PathBuf {
    if output.is_dir() {
        output.join(".provably-profile")
    } else {
        output.with_extension("profile")
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct CaptureTiming {
    pub startup: Duration,
    pub expansion: Duration,
    pub analysis: Duration,
    pub extraction: Duration,
    pub finish: Duration,
    pub serialization: Duration,
}
