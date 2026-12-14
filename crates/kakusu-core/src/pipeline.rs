//! End-to-end orchestration of `OcrBackend -> Detectors -> Locator -> Redactor`.

use image::RgbImage;
use thiserror::Error;

use crate::detect::{Detection, Detector, Preset};
use crate::locate::locate_line_matches;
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
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            preset: Preset::Balanced,
            style: RedactionStyle::Blur,
            padding_px: 4,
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
    /// Constructs a new pipeline from an OCR backend and ordered list of detectors.
    pub fn new(backend: B, detectors: Vec<Box<dyn Detector>>) -> Self {
        Self { backend, detectors }
    }

    /// Runs OCR and all configured detectors without modifying the image.
    pub fn detect(
        &self,
        image: &RgbImage,
        config: &PipelineConfig,
    ) -> Result<(OcrOutput, Vec<Detection>), PipelineError> {
        let ocr = self.backend.recognize(image)?;
        let (width, height) = image.dimensions();
        let mut detections = Vec::new();

        for line in &ocr.lines {
            let line_text: String = line
                .words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");

            let mut line_matches = Vec::new();
            for detector in &self.detectors {
                line_matches.extend(detector.detect(&line_text, config.preset));
            }

            detections.extend(locate_line_matches(
                line,
                &line_matches,
                config.padding_px,
                width,
                height,
            ));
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
