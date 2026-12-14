//! Offline OCR backends implementing [`kakusu_core::OcrBackend`].
//!
//! In M1 this crate wires the pure-Rust `ocrs` + `rten` engine with SHA-256-pinned
//! models embedded via `include_bytes!`.

use image::RgbImage;
use kakusu_core::{OcrBackend, OcrError, OcrOutput};

/// Placeholder OCR backend used during M0 scaffolding before embedded `ocrs` models land in M1.
#[derive(Debug, Default, Clone, Copy)]
pub struct StubOcrBackend;

impl OcrBackend for StubOcrBackend {
    fn name(&self) -> &'static str {
        "stub"
    }

    fn recognize(&self, _image: &RgbImage) -> Result<OcrOutput, OcrError> {
        Ok(OcrOutput::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_backend_returns_empty_output() {
        let img = RgbImage::new(16, 16);
        let out = StubOcrBackend.recognize(&img).expect("stub OCR succeeds");
        assert_eq!(out.lines, Vec::new());
    }
}
