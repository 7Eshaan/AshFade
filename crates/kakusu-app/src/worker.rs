//! Background OCR engine management, detection, redaction, and GPUI `RenderImage` conversion.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use gpui::RenderImage;
use image::{Frame, RgbImage, RgbaImage};
use kakusu_core::locate::DocumentIndex;
use kakusu_core::{
    Allowlist, BBox, CustomRule, CustomRulesDetector, Detection, OcrBackend, OcrOutput, Preset,
    RedactionStyle, Region, default_detectors, detect_qr_codes, encode_clean_png, redact_in_place,
};
use kakusu_ocr::OcrsBackend;

use crate::config::OcrEngineKind;

struct EngineSlot {
    backend: Option<Arc<OcrsBackend>>,
    last_used: Instant,
}

impl Default for EngineSlot {
    fn default() -> Self {
        Self {
            backend: None,
            last_used: Instant::now(),
        }
    }
}

/// Shared, lazily initialized OCR engine warmed on a background thread at app launch,
/// with idle unloading to keep menu-bar tray RAM low when no window session is open.
#[derive(Clone, Default)]
pub(crate) struct OcrEngineHandle {
    inner: Arc<Mutex<EngineSlot>>,
}

impl OcrEngineHandle {
    /// Initializes the embedded `ocrs` engine if not already warmed. Safe to call from any thread.
    #[cfg(test)]
    pub(crate) fn warm(&self) {
        let _ = self.acquire();
    }

    /// Warms whichever offline OCR backend is currently preferred off the UI thread so the
    /// user's very first paste or region capture feels instant.
    pub(crate) fn warm_for(&self, engine_kind: OcrEngineKind) {
        #[cfg(target_os = "macos")]
        if engine_kind.prefers_apple_vision() {
            let start = Instant::now();
            let blank = RgbImage::new(64, 32);
            if let Ok(vision) = kakusu_ocr::AppleVisionBackend::new()
                && vision.recognize(&blank).is_ok()
            {
                tracing::info!(
                    elapsed_ms = start.elapsed().as_millis(),
                    backend = "apple-vision",
                    "warmed native Apple Vision OCR engine"
                );
            }
            return;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = engine_kind;
        let _ = self.acquire();
    }

    /// Drops the resident `rten` neural models if unused for at least `idle_after` and no scan
    /// is currently in flight. Reloading takes ~10 ms on the next paste, capture, or Auto-Watch hit.
    pub(crate) fn unload_if_idle(&self, idle_after: Duration) -> bool {
        let Ok(mut slot) = self.inner.lock() else {
            return false;
        };
        let should_unload = slot
            .backend
            .as_ref()
            .is_some_and(|b| Arc::strong_count(b) == 1 && slot.last_used.elapsed() >= idle_after);
        if should_unload {
            slot.backend = None;
            tracing::info!(
                idle_secs = idle_after.as_secs(),
                "unloaded idle OCR engine models to reclaim tray RAM"
            );
            true
        } else {
            false
        }
    }

    fn acquire(&self) -> Result<Arc<OcrsBackend>> {
        let mut slot = self
            .inner
            .lock()
            .map_err(|_| anyhow!("OCR engine lock poisoned"))?;
        if let Some(existing) = slot.backend.as_ref().map(Arc::clone) {
            slot.last_used = Instant::now();
            return Ok(existing);
        }

        let start = Instant::now();
        let engine = OcrsBackend::from_embedded()
            .map_err(|err| anyhow!("OCR initialization failed: {err}"))?;
        tracing::info!(
            elapsed_ms = start.elapsed().as_millis(),
            backend = engine.name(),
            "warmed embedded OCR engine"
        );
        let arc = Arc::new(engine);
        slot.backend = Some(Arc::clone(&arc));
        slot.last_used = Instant::now();
        Ok(arc)
    }

    /// Runs OCR and initial secret detection off the UI thread using the preferred offline engine.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn scan(
        &self,
        image: &RgbImage,
        engine_kind: OcrEngineKind,
        preset: Preset,
        regions: &[Region],
        custom_rules: &[CustomRule],
        allowlist: &Allowlist,
        padding_px: u32,
        detect_qr: bool,
    ) -> Result<ScanResult> {
        let started = Instant::now();
        let (ocr, backend_name) = self.recognize_with_preference(image, engine_kind)?;
        let (mut detections, matched_texts) = run_detectors_on_ocr(
            &ocr,
            image.width(),
            image.height(),
            preset,
            regions,
            custom_rules,
            allowlist,
            padding_px,
        );
        if detect_qr {
            detections.extend(detect_qr_codes(image, padding_px));
            detections.sort_by_key(|d| (d.rect.y, d.rect.x));
        }
        Ok(ScanResult {
            ocr,
            detections,
            matched_texts,
            backend_name,
            elapsed_ms: started.elapsed().as_millis(),
        })
    }

    fn recognize_with_preference(
        &self,
        image: &RgbImage,
        engine_kind: OcrEngineKind,
    ) -> Result<(OcrOutput, &'static str)> {
        #[cfg(target_os = "macos")]
        if engine_kind.prefers_apple_vision() {
            match kakusu_ocr::AppleVisionBackend::new().and_then(|v| v.recognize(image)) {
                Ok(ocr) => return Ok((ocr, "Apple Vision")),
                Err(err) => {
                    if engine_kind == OcrEngineKind::AppleVision {
                        return Err(anyhow!("Apple Vision OCR failed: {err}"));
                    }
                    tracing::warn!("Apple Vision OCR failed, falling back to pure-Rust ocrs");
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = engine_kind;

        let engine = self.acquire()?;
        let ocr = engine
            .recognize(image)
            .map_err(|err| anyhow!("OCR failed: {err}"))?;
        if let Ok(mut slot) = self.inner.lock() {
            slot.last_used = Instant::now();
        }
        Ok((ocr, "ocrs"))
    }
}

/// Output of a background scan.
pub(crate) struct ScanResult {
    pub(crate) ocr: OcrOutput,
    pub(crate) detections: Vec<Detection>,
    /// Only unambiguous matches may be saved after explicit user confirmation.
    pub(crate) matched_texts: HashMap<BBox, String>,
    /// Human-readable label of the offline OCR backend that produced this scan.
    pub(crate) backend_name: &'static str,
    pub(crate) elapsed_ms: u128,
}

/// Re-runs all text detectors against cached [`OcrOutput`] in sub-millisecond time
/// (used when switching presets, regions, padding, or allowlist without re-running OCR).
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
) -> (Vec<Detection>, HashMap<BBox, String>) {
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

    let detections = index.locate(&matches, padding_px, image_width, image_height);

    // Merged boxes can cover several values. Never pick one by detector order.
    let mut candidates: HashMap<BBox, Option<&str>> = HashMap::new();
    for m in &matches {
        let Some(slice) = index.text.get(m.span.clone()) else {
            continue;
        };
        let trimmed = slice.trim();
        if trimmed.is_empty() {
            continue;
        }
        let located = index.locate(
            std::slice::from_ref(m),
            padding_px,
            image_width,
            image_height,
        );
        for single in located {
            for target in detections
                .iter()
                .filter(|d| boxes_intersect(d.rect, single.rect))
            {
                candidates
                    .entry(target.rect)
                    .and_modify(|value| {
                        if *value != Some(trimmed) {
                            *value = None;
                        }
                    })
                    .or_insert(Some(trimmed));
            }
        }
    }

    let matched_texts = candidates
        .into_iter()
        .filter_map(|(rect, value)| Some((rect, value?.to_owned())))
        .collect();
    (detections, matched_texts)
}

const fn boxes_intersect(a: BBox, b: BBox) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{OcrEngineHandle, run_detectors_on_ocr};
    use kakusu_core::{Allowlist, BBox, OcrOutput, Preset, TextLine, Word};

    #[test]
    fn ocr_engine_handle_warms_unloads_when_idle_and_reloads() {
        let handle = OcrEngineHandle::default();
        assert!(!handle.unload_if_idle(Duration::ZERO));

        handle.warm();
        assert!(!handle.unload_if_idle(Duration::from_secs(3600)));
        assert!(handle.unload_if_idle(Duration::ZERO));
        assert!(!handle.unload_if_idle(Duration::ZERO));

        // Re-acquiring reloads cleanly in ~10 ms.
        handle.warm();
        assert!(handle.unload_if_idle(Duration::ZERO));
    }

    #[test]
    fn merged_findings_cannot_allowlist_an_arbitrary_token() {
        let bbox = BBox::new(10, 10, 210, 15);
        let ocr = OcrOutput {
            lines: vec![TextLine {
                bbox,
                words: vec![
                    Word::new("203.0.113.42", BBox::new(10, 10, 100, 15)),
                    Word::new("198.51.100.77", BBox::new(120, 10, 100, 15)),
                ],
            }],
        };
        let detect = |padding| {
            run_detectors_on_ocr(
                &ocr,
                240,
                40,
                Preset::Balanced,
                &[],
                &[],
                &Allowlist::default(),
                padding,
            )
        };
        let (separate, values) = detect(0);
        assert_eq!(separate.len(), 2);
        assert_eq!(values[&separate[0].rect], "203.0.113.42");
        assert_eq!(values[&separate[1].rect], "198.51.100.77");
        let (merged, values) = detect(8);
        assert_eq!(merged.len(), 1);
        assert_eq!(values.len(), 0);
    }
}
