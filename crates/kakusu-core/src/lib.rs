//! Pure, offline, WASM-friendly core engine for **Kakusu** (隠す).
//!
//! This crate intentionally performs no filesystem, clipboard, UI, or network I/O
//! and forbids all `unsafe` code. Every pipeline stage is pure and deterministic:
//!
//! ```text
//! Image ──▶ OcrBackend ──▶ Detectors ──▶ Allowlist ──▶ Locator ──▶ Redactor ──▶ Clean PNG
//! ```

#![forbid(unsafe_code)]

pub mod detect;
mod font;
pub mod locate;
pub mod ocr;
pub mod pipeline;
pub mod redact;

pub use detect::{
    Allowlist, Confidence, CustomRule, CustomRuleError, CustomRulesDetector, Detection, Detector,
    Preset, Region, SecretKind, TextMatch, default_detectors, detect_barcodes, detect_qr_codes,
    detectors_with_custom,
};
pub use ocr::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};
pub use pipeline::{Pipeline, PipelineConfig, PipelineError, PipelineOutput, detect_from_ocr};
pub use redact::{RedactError, RedactionStyle, encode_clean_png, redact_in_place};
