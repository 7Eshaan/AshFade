//! Pure, offline, WASM-friendly core engine for **Kakusu** (隠す).
//!
//! This crate intentionally performs no filesystem, clipboard, UI, or network I/O
//! and forbids all `unsafe` code. Every pipeline stage is pure and deterministic:
//!
//! ```text
//! Image ──▶ OcrBackend ──▶ Detectors ──▶ Locator ──▶ Redactor ──▶ Clean PNG
//! ```

#![forbid(unsafe_code)]

pub mod detect;
pub mod locate;
pub mod ocr;
pub mod pipeline;
pub mod redact;

pub use detect::{Confidence, Detection, Detector, Preset, SecretKind, TextMatch};
pub use ocr::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};
pub use pipeline::{Pipeline, PipelineConfig, PipelineError, PipelineOutput};
pub use redact::RedactionStyle;
