//! End-to-end orchestration of `OcrBackend -> Detectors -> Allowlist -> Locator -> Redactor`.

use image::RgbImage;
use thiserror::Error;

use crate::detect::{
    Allowlist, Detection, Detector, Preset, Region, default_detectors, detect_qr_codes,
};
use crate::locate::DocumentIndex;
use crate::ocr::{OcrBackend, OcrError, OcrOutput};
use crate::redact::{RedactionStyle, redact_in_place};

/// Configuration controlling a pipeline run.
#[derive(Debug, Clone)]
pub struct PipelineConfig {
    /// Detection sensitivity preset.
    pub preset: Preset,
    /// Visual style applied during redaction.
    pub style: RedactionStyle,
    /// Pixel padding added around every detected secret box.
    pub padding_px: u32,
    /// Regional PII packs to enable (e.g., India, US, EU).
    pub regions: Vec<Region>,
    /// Exact tokens and domain suffixes that should never be redacted.
    pub allowlist: Allowlist,
    /// Whether to scan image pixels for QR codes (2FA TOTP, Wi-Fi, auth links).
    pub detect_qr_codes: bool,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            preset: Preset::Balanced,
            style: RedactionStyle::Blur,
            padding_px: 4,
            regions: Vec::new(),
            allowlist: Allowlist::default(),
            detect_qr_codes: true,
        }
    }
}

/// Result of running the full detection and redaction pipeline.
#[derive(Debug, Clone)]
pub struct PipelineOutput {
    /// Raw OCR output produced by the backend.
    pub ocr: OcrOutput,
    /// All detections located in the image.
    pub detections: Vec<Detection>,
    /// Newly synthesized redacted image with original secret pixels destroyed.
    pub redacted: RgbImage,
}

/// Errors returned by [`Pipeline`].
#[derive(Debug, Error)]
pub enum PipelineError {
    /// The OCR backend failed.
    #[error(transparent)]
    Ocr(#[from] OcrError),
}

/// Composable, stateless redaction pipeline.
pub struct Pipeline<B: OcrBackend> {
    backend: B,
    detectors: Vec<Box<dyn Detector>>,
}

impl<B: OcrBackend> Pipeline<B> {
    /// Constructs a pipeline using the default layered detector stack for `regions`.
    pub fn with_defaults(backend: B, regions: &[Region]) -> Self {
        Self::new(backend, default_detectors(regions))
    }

    /// Constructs a new pipeline from an OCR backend and custom ordered list of detectors.
    pub fn new(backend: B, detectors: Vec<Box<dyn Detector>>) -> Self {
        Self { backend, detectors }
    }

    /// Runs OCR, all configured detectors, allowlist filtering, and pixel localization
    /// without modifying `image`.
    pub fn detect(
        &self,
        image: &RgbImage,
        config: &PipelineConfig,
    ) -> Result<(OcrOutput, Vec<Detection>), PipelineError> {
        let ocr = self.backend.recognize(image)?;
        let (width, height) = image.dimensions();
        let index = DocumentIndex::from_ocr(&ocr);

        let mut all_matches = Vec::new();
        for detector in &self.detectors {
            for m in detector.detect(&index.text, config.preset) {
                if m.span.end <= index.text.len() {
                    let matched_slice = &index.text[m.span.clone()];
                    if !config.allowlist.is_allowed(matched_slice) {
                        all_matches.push(m);
                    }
                }
            }
        }

        let mut detections = index.locate(&all_matches, config.padding_px, width, height);
        if config.detect_qr_codes {
            detections.extend(detect_qr_codes(image, config.padding_px));
            detections.sort_by_key(|d| (d.rect.y, d.rect.x));
        }
        Ok((ocr, detections))
    }

    /// Runs detection and produces a freshly redacted copy of `image`.
    pub fn run(
        &self,
        image: &RgbImage,
        config: &PipelineConfig,
    ) -> Result<PipelineOutput, PipelineError> {
        let (ocr, detections) = self.detect(image, config)?;
        let mut redacted = image.clone();
        redact_in_place(&mut redacted, &detections, config.style);
        Ok(PipelineOutput {
            ocr,
            detections,
            redacted,
        })
    }
}

#[cfg(test)]
mod tests {
    use image::RgbImage;

    use super::{Pipeline, PipelineConfig};
    use crate::detect::{Preset, Region};
    use crate::ocr::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};

    /// Deterministic mock OCR backend representing a leaked `.env` terminal screenshot.
    struct MockTerminalOcr;

    impl OcrBackend for MockTerminalOcr {
        fn name(&self) -> &'static str {
            "mock-terminal"
        }

        fn recognize(&self, _image: &RgbImage) -> Result<OcrOutput, OcrError> {
            Ok(OcrOutput {
                lines: vec![
                    TextLine {
                        words: vec![Word::new(
                            "AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE",
                            BBox::new(16, 16, 380, 16),
                        )],
                        bbox: BBox::new(16, 16, 380, 16),
                    },
                    TextLine {
                        words: vec![Word::new(
                            "DATABASE_URL=postgres://admin:fakePass99@db.prod.local:5432/app",
                            BBox::new(16, 40, 620, 16),
                        )],
                        bbox: BBox::new(16, 40, 620, 16),
                    },
                    TextLine {
                        words: vec![
                            Word::new("LOCAL_HOST=127.0.0.1", BBox::new(16, 64, 200, 16)),
                            Word::new("DEMO_EMAIL=dev@example.com", BBox::new(230, 64, 260, 16)),
                        ],
                        bbox: BBox::new(16, 64, 474, 16),
                    },
                    TextLine {
                        words: vec![
                            Word::new("OWNER=alice@real-startup.io", BBox::new(16, 88, 270, 16)),
                            Word::new("IP=203.0.113.42", BBox::new(300, 88, 150, 16)),
                        ],
                        bbox: BBox::new(16, 88, 434, 16),
                    },
                ],
            })
        }
    }

    #[test]
    fn pipeline_snapshot_on_synthetic_env_terminal() {
        let img = RgbImage::new(700, 140);
        let pipeline = Pipeline::with_defaults(MockTerminalOcr, &[Region::India, Region::Us]);
        let config = PipelineConfig {
            preset: Preset::Balanced,
            ..Default::default()
        };
        let out = pipeline.run(&img, &config).expect("pipeline succeeds");

        // `127.0.0.1` and `dev@example.com` are allowlisted; the 4 real secrets are detected.
        assert_eq!(out.detections.len(), 4);
        insta::assert_json_snapshot!("env_terminal_detections", out.detections);
    }
}
