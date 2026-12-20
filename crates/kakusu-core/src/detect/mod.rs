//! Pluggable secret and PII detectors operating on OCR-recovered text.

pub mod allowlist;
pub mod barcode;
pub mod checksum;
pub mod context;
pub mod custom;
pub mod entropy;
pub mod identity;
pub mod known;
pub mod pii;
pub mod qr;
pub mod regional;
mod session;

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::ocr::BBox;

pub use allowlist::Allowlist;
pub use barcode::detect_barcodes;
pub use context::ContextDetector;
pub use custom::{CustomRule, CustomRuleError, CustomRulesDetector};
pub use entropy::EntropyDetector;
pub use identity::IdentityConsistencyDetector;
pub use known::KnownFormatDetector;
pub use pii::PiiDetector;
pub use qr::detect_qr_codes;
pub use regional::{Region, RegionalDetector};

/// Category of sensitive information detected in a screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// Cloud or `SaaS` API key (AWS, `OpenAI`, Anthropic, Stripe, Google, etc.).
    ApiKey,
    /// Auth token or credential (GitHub, GitLab, Slack, Discord, Bearer, JWT).
    Token,
    /// Private cryptographic key block (PEM / SSH).
    PrivateKey,
    /// Key-value secret from `.env`, YAML, JSON, or connection string.
    EnvSecret,
    /// Email address.
    Email,
    /// IPv4, IPv6, or MAC address.
    NetworkAddress,
    /// Phone number.
    Phone,
    /// Payment card number (Luhn-validated) or IBAN.
    Financial,
    /// Government / regional identifier (Aadhaar, PAN, SSN, VAT).
    GovernmentId,
    /// Terminal username, hostname, or home directory path.
    HostPath,
    /// High-entropy suspicious string caught by entropy fallback.
    HighEntropy,
    /// QR code containing potential 2FA secrets, Wi-Fi credentials, or auth tokens.
    QrCode,
    /// An opt-in 1D barcode candidate found directly in the image.
    Barcode,
    /// Region manually drawn by the user.
    Manual,
}

impl SecretKind {
    /// Whether this category is located from pixels without an OCR text value.
    pub const fn is_visual_code(self) -> bool {
        matches!(self, Self::QrCode | Self::Barcode)
    }

    /// Short uppercase label suitable for UI chips and `Label` redaction style.
    pub const fn chip_label(self) -> &'static str {
        match self {
            Self::ApiKey => "API KEY",
            Self::Token => "TOKEN",
            Self::PrivateKey => "PRIVATE KEY",
            Self::EnvSecret => "SECRET",
            Self::Email => "EMAIL",
            Self::NetworkAddress => "IP / NET",
            Self::Phone => "PHONE",
            Self::Financial => "CARD / IBAN",
            Self::GovernmentId => "ID",
            Self::HostPath => "PATH",
            Self::HighEntropy => "ENTROPY",
            Self::QrCode => "QR CODE",
            Self::Barcode => "BARCODE",
            Self::Manual => "REDACTED",
        }
    }
}

/// Confidence tier of a detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Heuristic signal (e.g., entropy fallback).
    Low,
    /// Contextual rule or general PII pattern.
    Medium,
    /// Exact known-format prefix + shape or validated checksum.
    High,
}

/// Detection aggressiveness preset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Known-format secrets only.
    Minimal,
    /// Known formats, context rules, and PII (default).
    #[default]
    Balanced,
    /// Everything in `Balanced`, plus high-entropy fallback.
    Paranoid,
}

/// Byte span match produced by a [`Detector`] on a text buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMatch {
    /// UTF-8 byte range within the scanned text that should be redacted.
    pub span: Range<usize>,
    /// Classification of the detected secret.
    pub kind: SecretKind,
    /// Confidence level of the match.
    pub confidence: Confidence,
    /// Human-readable explanation shown in UI tooltips and JSON reports.
    pub reason: String,
}

/// A located detection ready to render in the UI or apply during redaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    /// Classification of the detected secret.
    pub kind: SecretKind,
    /// Confidence level of the match.
    pub confidence: Confidence,
    /// Pixel rectangle to redact.
    pub rect: BBox,
    /// Human-readable explanation of why this region was flagged.
    pub reason: String,
    /// Whether this detection is currently active (user can toggle off).
    pub enabled: bool,
}

/// Pluggable text-level detector stage.
pub trait Detector: Send + Sync {
    /// Stable identifier for this detector.
    fn name(&self) -> &'static str;

    /// Scans `text` and returns all sensitive byte spans found.
    fn detect(&self, text: &str, preset: Preset) -> Vec<TextMatch>;
}

/// Builds the default layered detector stack (known formats, context, PII, regional, entropy).
pub fn default_detectors(regions: &[Region]) -> Vec<Box<dyn Detector>> {
    vec![
        Box::new(KnownFormatDetector),
        Box::new(ContextDetector),
        Box::new(PiiDetector),
        Box::new(IdentityConsistencyDetector),
        Box::new(RegionalDetector::new(regions.iter().copied())),
        Box::new(EntropyDetector::default()),
    ]
}

/// Builds the default detector stack plus compiled user-defined [`CustomRule`] patterns.
pub fn detectors_with_custom(
    regions: &[Region],
    custom_rules: &[CustomRule],
) -> Result<Vec<Box<dyn Detector>>, CustomRuleError> {
    let mut detectors = default_detectors(regions);
    if !custom_rules.is_empty() {
        detectors.push(Box::new(CustomRulesDetector::compile(custom_rules)?));
    }
    Ok(detectors)
}
