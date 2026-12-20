//! Shared policy for the desktop and explicit agent integrations.
use kakusu_core::{
    Allowlist, BBox, CustomRule, Detector, OcrOutput, PipelineConfig, Preset, Region,
    detect_from_ocr, detectors_with_custom,
};
use serde::{Deserialize, Serialize};

/// A pin tied to a specific physical display ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayRegion {
    /// Nonzero Core Graphics identifier.
    pub display: u32,
    /// Output-relative rectangle in basis points.
    pub rect: BBox,
}

/// Source restrictions and fixed masks. Missing fields in an existing policy are errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Display identifier or zero for the main display.
    pub display: u32,
    /// Optional single application bundle identifier.
    pub only: String,
    /// Excluded bundle identifiers, also in single-app mode.
    pub blocked: Vec<String>,
    /// Global rectangles in output basis points.
    pub regions: Vec<BBox>,
    /// Named displays can have additional pins. Old global pins always apply.
    #[serde(default)]
    pub display_regions: Vec<DisplayRegion>,
    /// A changed source remains private until explicitly confirmed.
    #[serde(default)]
    pub review_required: bool,
    /// Optional application launch trigger.
    pub trigger: String,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            display: 0,
            only: String::new(),
            blocked: [
                "com.apple.Passwords",
                "com.agilebits.onepassword7",
                "com.1password.1password",
                "com.bitwarden.desktop",
                "com.apple.keychainaccess",
                "com.tinyspeck.slackmacgap",
                "com.apple.MobileSMS",
                "com.apple.mail",
                "com.obsproject.obs-studio",
                "com.streamlabs.slobs",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            regions: vec![],
            display_regions: vec![],
            trigger: String::new(),
            review_required: false,
        }
    }
}

impl Policy {
    /// Use global pins for automatic main-display selection and scoped pins for a named display.
    pub fn pin(&mut self, rect: BBox) {
        if self.display == 0 {
            self.regions.push(rect);
        } else {
            self.display_regions.push(DisplayRegion {
                display: self.display,
                rect,
            });
        }
    }
    /// All global and hardware-specific pins. Resolve the actual ID even in main-display mode.
    pub fn pins(&self, id: u32) -> Vec<BBox> {
        self.regions
            .iter()
            .copied()
            .chain(
                self.display_regions
                    .iter()
                    .filter(|p| p.display == id)
                    .map(|p| p.rect),
            )
            .collect()
    }

    /// Reject malformed identifiers and invalid pins before requesting access.
    pub fn valid(&self) -> bool {
        let id = |s: &str| !s.is_empty() && !s.chars().any(|c| c.is_control() || c.is_whitespace());
        (self.only.is_empty() || id(&self.only))
            && (self.trigger.is_empty() || id(&self.trigger))
            && self.blocked.iter().all(|s| id(s))
            && self.display_regions.iter().all(|p| p.display != 0)
            && self
                .regions
                .iter()
                .chain(self.display_regions.iter().map(|p| &p.rect))
                .all(|r| r.width > 0 && r.height > 0 && r.right() <= 10000 && r.bottom() <= 10000)
    }
}

/// Compile once per session. Neither desktop exceptions nor project-local
/// allowlists can weaken the protected stream.
pub struct Rules {
    detectors: Vec<Box<dyn Detector>>,
    config: PipelineConfig,
    #[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
    barcodes: bool,
}

impl Rules {
    /// Reject the entire setup if any custom rule fails compilation.
    pub fn new(
        regions: &[Region],
        custom: &[CustomRule],
        padding: u32,
        barcodes: bool,
    ) -> Option<Self> {
        Some(Self {
            detectors: detectors_with_custom(regions, custom).ok()?,
            barcodes,
            config: PipelineConfig {
                preset: Preset::Paranoid,
                padding_px: padding.max(8),
                allowlist: Allowlist::empty(),
                detect_qr_codes: false,
                detect_barcodes: false,
                ..PipelineConfig::default()
            },
        })
    }
    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn visual(&self, image: &image::RgbImage) -> Vec<BBox> {
        let padding = self.config.padding_px;
        let mut codes = kakusu_core::detect_qr_codes(image, padding);
        if self.barcodes {
            codes.extend(kakusu_core::detect_barcodes(image, padding));
        }
        codes.into_iter().map(|d| d.rect).collect()
    }
    /// Run the text detectors on the reconstructed full-frame document.
    pub fn detect(&self, doc: &OcrOutput, image: &image::RgbImage) -> Vec<BBox> {
        detect_from_ocr(doc, image, &self.detectors, &self.config, None)
            .into_iter()
            .map(|d| d.rect)
            .collect()
    }
}

/// Check the completion marker on new preferences, while accepting older files.
pub fn complete(raw: &str) -> bool {
    let raw = raw.trim_start_matches('\u{feff}').trim();
    !raw.is_empty()
        && (!raw.starts_with("# Kakusu preferences")
            || raw
                .lines()
                .next_back()
                .is_some_and(|line| line.trim() == "# End Kakusu preferences"))
}
