//! Background OCR engine management, detection, redaction, and GPUI `RenderImage` conversion.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use gpui::RenderImage;
use image::{Frame, RgbImage, RgbaImage};
use kakusu_core::{
    BBox, CustomRulesDetector, Detection, OcrBackend, OcrOutput, PipelineConfig, RedactionStyle,
    default_detectors, detect_from_ocr, encode_clean_png, redact_in_place,
};
use kakusu_ocr::OcrsBackend;

use crate::config::{AppConfig, OcrEngineKind};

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
            if kakusu_ocr::AppleVisionBackend::new()
                .and_then(|v| v.warm_up())
                .is_err()
            {
                tracing::warn!("Apple Vision initialization failed");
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
    pub(crate) fn scan(&self, image: &RgbImage, config: &AppConfig) -> Result<ScanResult> {
        let started = Instant::now();
        let (ocr, backend_name) = self.recognize_with_preference(image, config.ocr_engine)?;
        let (detections, matched_texts) = run_detectors_on_ocr(&ocr, image, config, true);
        Ok(ScanResult {
            ocr,
            detections,
            matched_texts,
            backend_name,
            elapsed_ms: started.elapsed().as_millis(),
        })
    }

    pub(crate) fn recognize_with_preference(
        &self,
        image: &RgbImage,
        engine_kind: OcrEngineKind,
    ) -> Result<(OcrOutput, &'static str)> {
        #[cfg(target_os = "macos")]
        if engine_kind != OcrEngineKind::Ocrs {
            let result = kakusu_ocr::AppleVisionBackend::new().and_then(|v| {
                if engine_kind == OcrEngineKind::Auto {
                    v.recognize_with_timeout(image, Duration::from_millis(800))
                } else {
                    v.recognize(image)
                }
            });
            return self.resolve_vision(image, engine_kind, result);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = engine_kind;
        self.recognize_ocrs(image)
    }

    #[cfg(target_os = "macos")]
    fn resolve_vision(
        &self,
        image: &RgbImage,
        kind: OcrEngineKind,
        result: Result<OcrOutput, kakusu_core::OcrError>,
    ) -> Result<(OcrOutput, &'static str)> {
        match result {
            Ok(ocr) => Ok((ocr, "Apple Vision")),
            Err(_) if kind == OcrEngineKind::Auto => {
                tracing::warn!(
                    "Apple Vision unavailable or timed out, falling back to offline ocrs"
                );
                self.recognize_ocrs(image)
            }
            Err(err) => Err(anyhow!("Apple Vision OCR failed: {err}")),
        }
    }

    fn recognize_ocrs(&self, image: &RgbImage) -> Result<(OcrOutput, &'static str)> {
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

/// Run the same core path as the CLI. The app skips malformed custom rules so
/// a bad preference cannot prevent scanning with the remaining detectors.
pub(crate) fn run_detectors_on_ocr(
    ocr: &OcrOutput,
    image: &RgbImage,
    config: &AppConfig,
    refresh_codes: bool,
) -> (Vec<Detection>, HashMap<BBox, String>) {
    let mut detectors = default_detectors(&config.regions);
    if !config.custom_rules.is_empty() {
        detectors.push(Box::new(CustomRulesDetector::compile_lossy(
            &config.custom_rules,
        )));
    }
    let settings = PipelineConfig {
        preset: config.preset,
        style: config.style,
        padding_px: config.padding_px,
        regions: config.regions.clone(),
        allowlist: config.allowlist.clone(),
        detect_barcodes: refresh_codes && config.detect_barcodes,
        detect_qr_codes: refresh_codes && config.detect_qr_codes,
    };
    let mut values = HashMap::new();
    let detections = detect_from_ocr(
        ocr,
        image,
        &detectors,
        &settings,
        Some(&mut |rect, value| {
            values.insert(rect, value.to_owned());
        }),
    );
    (detections, values)
}

/// Reset from the original for every edit, including undo and disabling a box.
/// Reuse the session's RGB capacity. Exports always render independently.
pub(crate) fn render_preview(
    original: &RgbImage,
    detections: &[Detection],
    style: RedactionStyle,
    scratch: &mut RgbImage,
) -> Arc<RenderImage> {
    scratch.clone_from(original);
    redact_in_place(scratch, detections, style);
    rgb_to_render_image(scratch)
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
    // Fixed-size chunks let the compiler vectorize conversion. GPUI expects
    // premultiplied BGRA (opaque alpha = 255).
    let mut bgra = vec![0; width as usize * height as usize * 4];
    for (src, dst) in rgb
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .zip(bgra.as_mut_slice().as_chunks_mut::<4>().0)
    {
        *dst = [src[2], src[1], src[0], 255];
    }
    let rgba_buf =
        RgbaImage::from_raw(width, height, bgra).expect("BGRA buffer matches image dimensions");
    Arc::new(RenderImage::new(vec![Frame::new(rgba_buf)]))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{OcrEngineHandle, run_detectors_on_ocr};
    use crate::config::{AppConfig, OcrEngineKind};
    use image::RgbImage;
    use kakusu_core::{
        BBox, CustomRule, OcrBackend, OcrError, OcrOutput, Pipeline, PipelineConfig, Preset,
        Region, SecretKind, TextLine, Word, detectors_with_custom,
    };

    #[cfg(target_os = "macos")]
    #[test]
    fn vision_timeouts_fall_back_only_in_auto_mode() {
        let handle = OcrEngineHandle::default();
        let image = image::load_from_memory(include_bytes!("../../../assets/demo/before.png"))
            .unwrap()
            .into_rgb8();
        let timeout = || Err(OcrError::Backend("timed out".into()));
        assert!(
            handle
                .resolve_vision(&image, OcrEngineKind::AppleVision, timeout())
                .is_err()
        );
        assert!(!handle.unload_if_idle(Duration::ZERO));
        let (ocr, name) = handle
            .resolve_vision(&image, OcrEngineKind::Auto, timeout())
            .unwrap();
        assert_eq!(name, "ocrs");
        let (found, _) = run_detectors_on_ocr(&ocr, &image, &AppConfig::default(), true);
        assert_eq!(found.len(), 5);
        let (_, recovered) = handle
            .resolve_vision(&image, OcrEngineKind::Auto, Ok(document()))
            .unwrap();
        assert_eq!(recovered, "Apple Vision");
    }

    #[test]
    fn preview_conversion_keeps_every_pixel_in_bgra_order() {
        let image = RgbImage::from_fn(17, 3, |x, y| image::Rgb([x as u8, 123, y as u8]));
        let frame = super::rgb_to_render_image(&image);
        let bytes = frame.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 17 * 3 * 4);
        for (i, px) in bytes.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(*px, [(i / 17) as u8, 123, (i % 17) as u8, 255]);
        }
    }

    #[test]
    fn reused_preview_matches_fresh_export_when_toggling_boxes() {
        use kakusu_core::RedactionStyle::{Blur, Label, Pixelate, Solid};

        let original = RgbImage::from_fn(400, 320, |x, y| image::Rgb([x as u8, 42, y as u8]));
        let (mut boxes, _) =
            run_detectors_on_ocr(&document(), &original, &AppConfig::default(), false);
        let mut scratch = RgbImage::default();
        for style in [Blur, Label, Pixelate, Solid] {
            for enabled in [true, false] {
                boxes[0].enabled = enabled;
                let preview = super::render_preview(&original, &boxes, style, &mut scratch);
                let (export, _) = super::render_redacted_output(&original, &boxes, style).unwrap();
                let expected = super::rgb_to_render_image(&export);
                assert!(
                    preview
                        .as_bytes(0)
                        .unwrap()
                        .iter()
                        .eq(expected.as_bytes(0).unwrap())
                );
            }
        }
    }

    struct Replay(OcrOutput);

    impl OcrBackend for Replay {
        fn name(&self) -> &'static str {
            "synthetic"
        }
        fn recognize(&self, _: &RgbImage) -> Result<OcrOutput, OcrError> {
            Ok(self.0.clone())
        }
    }

    fn document() -> OcrOutput {
        let lines = [
            "AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE",
            "ID: 123-45-6789",
            "OWNER=dev@widget.test",
            "alias@safe.test",
            "Ref: XYZ-112233",
            "9xK4mP2qR7vL0wN8bT5cY1zH3jF6",
            "Authorization: Bearer fakeHeaderPart1234",
            "fakeContinuation5678",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let bbox = BBox::new(6, 8 + i as u32 * 40, text.len() as u32 * 8, 16);
            TextLine {
                words: vec![Word::new(text, bbox)],
                bbox,
            }
        })
        .collect();
        OcrOutput { lines }
    }

    fn custom() -> CustomRule {
        toml::from_str("name='reference'\npattern='Ref: (XYZ-[0-9]+)'\ncapture_group=1").unwrap()
    }

    #[test]
    fn cached_app_matches_strict_cli_pipeline_across_presets_and_padding() {
        let ocr = document();
        let image = RgbImage::new(400, 320);
        for preset in [Preset::Minimal, Preset::Balanced, Preset::Paranoid] {
            for padding_px in [0, 4, 16] {
                let mut app = AppConfig {
                    preset,
                    padding_px,
                    regions: vec![Region::Us],
                    custom_rules: vec![custom()],
                    detect_qr_codes: false,
                    ..Default::default()
                };
                app.allowlist.allow_exact("dev@widget.test");
                app.allowlist.allow_domain("safe.test");
                let cli = PipelineConfig {
                    preset,
                    padding_px,
                    regions: vec![Region::Us],
                    allowlist: app.allowlist.clone(),
                    detect_qr_codes: false,
                    ..Default::default()
                };
                let stack = detectors_with_custom(&cli.regions, &app.custom_rules).unwrap();
                let pipeline = Pipeline::new(Replay(ocr.clone()), stack);
                let expected = pipeline.run(&image, &cli).unwrap();
                let (found, values) = run_detectors_on_ocr(&ocr, &image, &app, true);
                assert_eq!(found, expected.detections);
                let (rgb, _) = super::render_redacted_output(&image, &found, app.style).unwrap();
                assert_eq!(rgb, expected.redacted);
                // At maximum padding the Paranoid entropy box intersects the custom value.
                // Both must still be redacted, but neither is safe to persist as an exception.
                assert!(found.iter().any(|d| d.reason.contains("reference")));
                assert_eq!(
                    values.values().any(|v| v == "XYZ-112233"),
                    !(preset == Preset::Paranoid && padding_px == 16),
                    "{preset:?} padding {padding_px}"
                );
                assert!(!values.values().any(|v| v.contains('@')
                    || v.contains("fakeHeader")
                    || v.contains("Continuation")));
                assert!(!found.iter().any(|d| d.kind == SecretKind::Email));
                assert_eq!(
                    found.iter().any(|d| d.kind == SecretKind::GovernmentId),
                    preset != Preset::Minimal
                );
                assert_eq!(
                    found.iter().any(|d| d.kind == SecretKind::HighEntropy),
                    preset == Preset::Paranoid
                );
            }
        }
    }

    #[test]
    fn invalid_custom_rules_fail_cli_but_leave_valid_app_rules_active() {
        for broken in [
            CustomRule {
                pattern: "[".into(),
                ..custom()
            },
            CustomRule {
                capture_group: 2,
                ..custom()
            },
        ] {
            let app = AppConfig {
                custom_rules: vec![broken, custom()],
                ..Default::default()
            };
            assert!(detectors_with_custom(&[], &app.custom_rules).is_err());
            let (found, values) =
                run_detectors_on_ocr(&document(), &RgbImage::new(400, 320), &app, false);
            assert!(found.iter().any(|d| d.kind == SecretKind::ApiKey));
            assert!(values.values().any(|v| v == "XYZ-112233"));
        }
    }

    #[test]
    fn barcodes_are_opt_in_and_never_become_text_exceptions() {
        let image = image::load_from_memory(include_bytes!(
            "../../kakusu-ocr/tests/fixtures/barcode_fake.png"
        ))
        .unwrap()
        .into_rgb8();
        let mut app = AppConfig {
            ocr_engine: OcrEngineKind::Ocrs,
            detect_qr_codes: false,
            ..AppConfig::default()
        };
        let engine = OcrEngineHandle::default();
        assert_eq!(engine.scan(&image, &app).unwrap().detections, Vec::new());
        app.detect_barcodes = true;
        let scan = engine.scan(&image, &app).unwrap();
        assert_eq!(scan.detections.len(), 1);
        assert_eq!(scan.detections[0].kind, SecretKind::Barcode);
        assert!(scan.matched_texts.is_empty());
        let pipeline = Pipeline::with_defaults(Replay(scan.ocr.clone()), &[]);
        let config = PipelineConfig {
            detect_qr_codes: false,
            detect_barcodes: true,
            ..PipelineConfig::default()
        };
        assert_eq!(pipeline.detect(&image, &config).unwrap().1, scan.detections);
        assert_eq!(
            run_detectors_on_ocr(&scan.ocr, &image, &app, true).0,
            scan.detections
        );
        assert_eq!(
            run_detectors_on_ocr(&scan.ocr, &image, &app, false).0,
            Vec::new()
        );
    }

    #[test]
    fn initial_app_scan_and_cached_qr_refresh_match_cli_pipeline() {
        let image = image::load_from_memory(include_bytes!(
            "../../kakusu-ocr/tests/fixtures/twofa_qr_modal_fake.png"
        ))
        .unwrap()
        .into_rgb8();
        let mut app = AppConfig {
            ocr_engine: OcrEngineKind::Ocrs,
            ..Default::default()
        };
        let scan = OcrEngineHandle::default().scan(&image, &app).unwrap();
        let cli = Pipeline::with_defaults(Replay(scan.ocr.clone()), &[]);
        let (_, expected) = cli.detect(&image, &PipelineConfig::default()).unwrap();
        assert_eq!(scan.detections, expected);
        assert_eq!(scan.matched_texts.len(), 1);
        for (enabled, padding_px) in [(false, 4), (true, 12)] {
            app.detect_qr_codes = enabled;
            app.padding_px = padding_px;
            let (found, _) = run_detectors_on_ocr(&scan.ocr, &image, &app, true);
            let (_, expected) = cli
                .detect(
                    &image,
                    &PipelineConfig {
                        detect_qr_codes: enabled,
                        padding_px,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(found, expected);
            assert_eq!(found.iter().any(|d| d.kind == SecretKind::QrCode), enabled);
        }
        let (cached, _) = run_detectors_on_ocr(&scan.ocr, &image, &app, false);
        assert!(!cached.iter().any(|d| d.kind == SecretKind::QrCode));
    }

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
        let image = image::RgbImage::new(240, 40);
        let detect = |padding_px| {
            run_detectors_on_ocr(
                &ocr,
                &image,
                &AppConfig {
                    padding_px,
                    ..Default::default()
                },
                false,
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
