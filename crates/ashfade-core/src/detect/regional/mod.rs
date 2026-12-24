//! Modular regional detection packs — adding a region is a single file.

mod eu;
mod india;
mod us;

use serde::{Deserialize, Serialize};

use crate::detect::{Detector, Preset, TextMatch};

/// Supported regional PII packs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    /// India (Aadhaar with Verhoeff checksum, PAN, `+91` phones).
    India,
    /// United States (SSN).
    Us,
    /// European Union (VAT numbers; IBANs are also validated globally in `PiiDetector`).
    Eu,
}

/// Detector enabling one or more [`Region`] packs.
#[derive(Debug, Clone, Default)]
pub struct RegionalDetector {
    regions: Vec<Region>,
}

impl RegionalDetector {
    /// Creates a regional detector for the specified regions.
    pub fn new(regions: impl IntoIterator<Item = Region>) -> Self {
        Self {
            regions: regions.into_iter().collect(),
        }
    }

    /// Creates a regional detector enabling all built-in regional packs.
    pub fn all() -> Self {
        Self::new([Region::India, Region::Us, Region::Eu])
    }
}

impl Detector for RegionalDetector {
    fn name(&self) -> &'static str {
        "regional"
    }

    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch> {
        if preset == Preset::Minimal || self.regions.is_empty() {
            return Vec::new();
        }

        let mut matches = Vec::new();
        for &region in &self.regions {
            match region {
                Region::India => matches.extend(india::detect(text)),
                Region::Us => matches.extend(us::detect(text)),
                Region::Eu => matches.extend(eu::detect(text)),
            }
        }
        matches
    }
}
