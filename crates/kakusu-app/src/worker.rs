//! Background OCR engine management, detection, redaction, and GPUI `RenderImage` conversion.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use anyhow::{Result, anyhow};
use gpui::RenderImage;
use image::{Frame, RgbImage, RgbaImage};
use kakusu_core::locate::DocumentIndex;
use kakusu_core::{
    Allowlist, CustomRule, CustomRulesDetector, Detection, OcrBackend, OcrOutput, Preset,
    RedactionStyle, Region, default_detectors, detect_qr_codes, encode_clean_png, redact_in_place,
};
use kakusu_ocr::OcrsBackend;

/// Shared, lazily initialized OCR engine warmed on a background thread at app launch.
#[derive(Clone, Default)]
pub(crate) struct OcrEngineHandle {
    inner: Arc<OnceLock<Result<OcrsBackend, String>>>,
}

impl OcrEngineHandle {
    /// Initializes the embedded `ocrs` engine if not already warmed. Safe to call from any thread.
    pub(crate) fn warm(&self) {
        let _ = self.get_or_init();
    }

    fn get_or_init(&self) -> Result<&OcrsBackend> {
        let res = self.inner.get_or_init(|| {
            let start = Instant::now();
            match OcrsBackend::from_embedded() {
                Ok(engine) => {
                    tracing::info!(
                        elapsed_ms = start.elapsed().as_millis(),
                        backend = engine.name(),
                        "warmed embedded OCR engine"
                    );
                    Ok(engine)
                }
                Err(err) => Err(err.to_string()),
            }
        });

        match res {
            Ok(engine) => Ok(engine),
            Err(msg) => Err(anyhow!("OCR initialization failed: {msg}")),
        }
    }

    /// Runs OCR and initial secret detection off the UI thread.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn scan(
        &self,
        image: &RgbImage,
        preset: Preset,
        regions: &[Region],
        custom_rules: &[CustomRule],
        allowlist: &Allowlist,
        padding_px: u32,
    ) -> Result<ScanResult> {
        let started = Instant::now();
        let engine = self.get_or_init()?;
        let ocr = engine
            .recognize(image)
            .map_err(|err| anyhow!("OCR failed: {err}"))?;
        let mut detections = run_detectors_on_ocr(
            &ocr,
            image.width(),
            image.height(),
            preset,
            regions,
            custom_rules,
            allowlist,
            padding_px,
        );
        detections.extend(detect_qr_codes(image, padding_px));
        detections.sort_by_key(|d| (d.rect.y, d.rect.x));
        Ok(ScanResult {
            ocr,
            detections,
            elapsed_ms: started.elapsed().as_millis(),
        })
    }
}

/// Output of a background scan.
pub(crate) struct ScanResult {
    pub(crate) ocr: OcrOutput,
    pub(crate) detections: Vec<Detection>,
    pub(crate) elapsed_ms: u128,
}

/// Re-runs all text detectors against cached [`OcrOutput`] in sub-millisecond time
/// (used when switching presets without re-running OCR).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_detectors_on_ocr(
    ocr: &OcrOutput,
    image_width: u32,
    image_height: u32,
    preset: Preset,
    regions: &[Region],
    custom_rules: &[CustomRule],
    allowlist: &Allowlist,
    padding_px: u32,
) -> Vec<Detection> {
    let index = DocumentIndex::from_ocr(ocr);
    let mut detectors = default_detectors(regions);
    if !custom_rules.is_empty() {
        detectors.push(Box::new(CustomRulesDetector::compile_lossy(custom_rules)));
    }
    let mut matches = Vec::new();

    for detector in &detectors {
        for m in detector.detect(&index.text, preset) {
            if m.span.end <= index.text.len() {
                let slice = &index.text[m.span.clone()];
                if !allowlist.is_allowed(slice) {
                    matches.push(m);
                }
            }
        }
    }

    index.locate(&matches, padding_px, image_width, image_height)
}

/// Produces an irreversibly redacted `RgbImage` and its metadata-free PNG bytes.
pub(crate) fn render_redacted_output(
    original: &RgbImage,
    detections: &[Detection],
    style: RedactionStyle,
) -> Result<(RgbImage, Vec<u8>)> {
    let mut redacted = original.clone();
    redact_in_place(&mut redacted, detections, style);
    let png_bytes = encode_clean_png(&redacted)?;
    Ok((redacted, png_bytes))
}

/// Converts an `image::RgbImage` into a GPUI [`RenderImage`] (BGRA pixel format).
pub(crate) fn rgb_to_render_image(rgb: &RgbImage) -> Arc<RenderImage> {
    let (width, height) = rgb.dimensions();
    let mut bgra = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for px in rgb.pixels() {
        // GPUI RenderImage expects premultiplied BGRA (opaque alpha = 255).
        bgra.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    let rgba_buf =
        RgbaImage::from_raw(width, height, bgra).expect("BGRA buffer matches image dimensions");
    Arc::new(RenderImage::new(vec![Frame::new(rgba_buf)]))
}
