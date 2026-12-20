//! End-to-end orchestration of `OcrBackend -> Detectors -> Allowlist -> Locator -> Redactor`.

use image::RgbImage;
use thiserror::Error;

use crate::detect::{
    Allowlist, Detection, Detector, Preset, Region, default_detectors, detect_barcodes,
    detect_qr_codes,
};
use crate::locate::{DocumentIndex, MatchVisitor};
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
    /// Opt into axis-aligned 1D barcode detection.
    pub detect_barcodes: bool,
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
            detect_barcodes: false,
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

/// Runs the configured detector stack on an existing OCR result, in image coordinates.
/// The caller compiles regional and custom rules. Disable both visual-code detectors when
/// reusing cached QR results. The optional visitor receives unambiguous single-line
/// text values for interactive exceptions. Keep them in memory and out of reports/logs.
pub fn detect_from_ocr(
    ocr: &OcrOutput,
    image: &RgbImage,
    detectors: &[Box<dyn Detector>],
    config: &PipelineConfig,
    matched_texts: Option<&mut MatchVisitor<'_>>,
) -> Vec<Detection> {
    let index = DocumentIndex::from_ocr(ocr);
    let mut matches = Vec::new();
    for detector in detectors {
        matches.extend(
            detector
                .detect(&index.text, config.preset)
                .into_iter()
                .filter(|m| {
                    index.text.get(m.span.clone()).is_some_and(|value| {
                        !value.trim().is_empty() && !config.allowlist.allows_match(value, m.kind)
                    })
                }),
        );
    }
    let (width, height) = image.dimensions();
    let mut detections =
        index.locate_with_values(&matches, config.padding_px, width, height, matched_texts);
    if config.detect_qr_codes {
        detections.extend(detect_qr_codes(image, config.padding_px));
    }
    if config.detect_barcodes {
        detections.extend(detect_barcodes(image, config.padding_px));
    }
    if config.detect_qr_codes || config.detect_barcodes {
        detections.sort_by_key(|d| (d.rect.y, d.rect.x));
    }
    detections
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
        let detections = detect_from_ocr(&ocr, image, &self.detectors, config, None);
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
    fn malformed_detector_spans_cannot_panic_or_reach_match_visitor() {
        use crate::{Confidence, Detector, SecretKind, TextMatch};
        struct BadSpans;
        impl Detector for BadSpans {
            fn name(&self) -> &'static str {
                "bad-spans"
            }
            fn detect(&self, _: &str, _: Preset) -> Vec<TextMatch> {
                [0..1, 1..2, 0..usize::MAX, 2..2]
                    .into_iter()
                    .map(|span| TextMatch {
                        span,
                        kind: SecretKind::Token,
                        confidence: Confidence::Low,
                        reason: String::new(),
                    })
                    .collect()
            }
        }
        let bbox = BBox::new(3, 3, 20, 10);
        let ocr = OcrOutput {
            lines: vec![TextLine {
                bbox,
                words: vec![Word::new("é", bbox)],
            }],
        };
        let detections = super::detect_from_ocr(
            &ocr,
            &RgbImage::new(40, 20),
            &[Box::new(BadSpans)],
            &PipelineConfig::default(),
            Some(&mut |_, _| panic!("invalid value reached visitor")),
        );
        assert_eq!(detections, Vec::new());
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
