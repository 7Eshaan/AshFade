//! WebAssembly bindings for the 100% client-side **Kakusu** browser demo.
//!
//! Runs the exact same pure-Rust `kakusu-core` detectors, `ocrs` + `rten` OCR engine,
//! `rqrr` QR code detector, and irreversible redaction engine directly inside a browser
//! Web Worker — zero uploads, zero telemetry, zero external API calls.

use image::RgbImage;
use kakusu_core::locate::DocumentIndex;
use kakusu_core::{
    Allowlist, Detection, OcrBackend, OcrOutput, Preset, RedactionStyle, Region, default_detectors,
    detect_qr_codes, encode_clean_png, redact_in_place,
};
use kakusu_ocr::OcrsBackend;
use serde::Serialize;
use wasm_bindgen::prelude::*;

const DEFAULT_PADDING_PX: u32 = 4;

/// JSON payload returned by [`KakusuWasmEngine::scan_rgba`] and [`KakusuWasmEngine::rescan_preset`].
#[derive(Debug, Serialize)]
struct ScanResponse {
    width: u32,
    height: u32,
    detections: Vec<Detection>,
}

struct CachedScan {
    width: u32,
    height: u32,
    ocr: OcrOutput,
    qr_detections: Vec<Detection>,
}

/// Stateful WebAssembly handle holding the loaded pure-Rust OCR engine and last OCR cache
/// (so switching presets in the web UI happens in sub-millisecond time without re-running OCR).
#[wasm_bindgen]
pub struct KakusuWasmEngine {
    backend: OcrsBackend,
    last_scan: Option<CachedScan>,
}

#[wasm_bindgen]
impl KakusuWasmEngine {
    /// Initializes the in-browser OCR engine from ONNX model byte slices fetched from same-origin
    /// static assets (and SHA-256 verified by the Web Worker before calling this constructor).
    #[wasm_bindgen(constructor)]
    pub fn new(
        detection_model: &[u8],
        recognition_model: &[u8],
    ) -> Result<KakusuWasmEngine, JsValue> {
        let backend = OcrsBackend::from_owned_model_bytes(
            detection_model.to_vec(),
            recognition_model.to_vec(),
        )
        .map_err(|err| JsValue::from_str(&err.to_string()))?;

        Ok(Self {
            backend,
            last_scan: None,
        })
    }

    /// Scans an `RGBA8` pixel buffer (directly from `<canvas>` / `ImageData`), running OCR,
    /// all layered text detectors, identity consistency, and QR code detection.
    ///
    /// Returns a JSON string with `{ width, height, detections }`.
    #[wasm_bindgen]
    pub fn scan_rgba(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        preset: &str,
    ) -> Result<String, JsValue> {
        let rgb = rgba_to_rgb(rgba, width, height).map_err(|e| JsValue::from_str(&e))?;
        let preset_val = parse_preset(preset);

        let ocr = self
            .backend
            .recognize(&rgb)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let qr_detections = detect_qr_codes(&rgb, DEFAULT_PADDING_PX);

        let mut detections = run_text_detectors(&ocr, width, height, preset_val);
        detections.extend(qr_detections.iter().cloned());
        detections.sort_by_key(|d| (d.rect.y, d.rect.x));

        self.last_scan = Some(CachedScan {
            width,
            height,
            ocr,
            qr_detections,
        });

        let response = ScanResponse {
            width,
            height,
            detections,
        };
        serde_json::to_string(&response).map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Re-runs text detectors on the most recent cached OCR output for instant preset switching.
    #[wasm_bindgen]
    pub fn rescan_preset(&self, preset: &str) -> Result<String, JsValue> {
        let Some(cached) = self.last_scan.as_ref() else {
            return Err(JsValue::from_str("no image has been scanned yet"));
        };
        let preset_val = parse_preset(preset);
        let mut detections =
            run_text_detectors(&cached.ocr, cached.width, cached.height, preset_val);
        detections.extend(cached.qr_detections.iter().cloned());
        detections.sort_by_key(|d| (d.rect.y, d.rect.x));

        let response = ScanResponse {
            width: cached.width,
            height: cached.height,
            detections,
        };
        serde_json::to_string(&response).map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Applies irreversible redaction to `rgba` using the provided JSON array of [`Detection`]s
    /// and returns a raw `RGBA8` pixel buffer for instant `<canvas>` rendering.
    #[wasm_bindgen]
    pub fn redact_to_rgba(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        detections_json: &str,
        style: &str,
    ) -> Result<Vec<u8>, JsValue> {
        let mut rgb = rgba_to_rgb(rgba, width, height).map_err(|e| JsValue::from_str(&e))?;
        let detections: Vec<Detection> = serde_json::from_str(detections_json)
            .map_err(|err| JsValue::from_str(&format!("invalid detections JSON: {err}")))?;
        let style_val = parse_style(style);

        redact_in_place(&mut rgb, &detections, style_val);
        Ok(rgb_to_rgba(&rgb))
    }

    /// Applies irreversible redaction to `rgba` and encodes a fresh, metadata-free PNG byte buffer
    /// ready for clipboard copy or file download.
    #[wasm_bindgen]
    pub fn redact_to_png(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        detections_json: &str,
        style: &str,
    ) -> Result<Vec<u8>, JsValue> {
        let mut rgb = rgba_to_rgb(rgba, width, height).map_err(|e| JsValue::from_str(&e))?;
        let detections: Vec<Detection> = serde_json::from_str(detections_json)
            .map_err(|err| JsValue::from_str(&format!("invalid detections JSON: {err}")))?;
        let style_val = parse_style(style);

        redact_in_place(&mut rgb, &detections, style_val);
        encode_clean_png(&rgb).map_err(|err| JsValue::from_str(&err.to_string()))
    }
}

fn run_text_detectors(ocr: &OcrOutput, width: u32, height: u32, preset: Preset) -> Vec<Detection> {
    let index = DocumentIndex::from_ocr(ocr);
    let detectors = default_detectors(&[Region::India, Region::Us, Region::Eu]);
    let allowlist = Allowlist::default();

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

    index.locate(&matches, DEFAULT_PADDING_PX, width, height)
}

fn rgba_to_rgb(rgba: &[u8], width: u32, height: u32) -> Result<RgbImage, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow".to_owned())?;
    if rgba.len() != expected {
        return Err(format!(
            "RGBA buffer length mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }

    let mut raw = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba.as_chunks::<4>().0 {
        raw.extend_from_slice(&px[..3]);
    }

    RgbImage::from_raw(width, height, raw)
        .ok_or_else(|| "failed to construct RGB image buffer".to_owned())
}

fn rgb_to_rgba(rgb: &RgbImage) -> Vec<u8> {
    let (w, h) = rgb.dimensions();
    let mut out = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in rgb.pixels() {
        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    out
}

fn parse_preset(s: &str) -> Preset {
    match s.to_ascii_lowercase().as_str() {
        "minimal" => Preset::Minimal,
        "paranoid" => Preset::Paranoid,
        _ => Preset::Balanced,
    }
}

fn parse_style(s: &str) -> RedactionStyle {
    match s.to_ascii_lowercase().as_str() {
        "pixelate" => RedactionStyle::Pixelate,
        "solid" => RedactionStyle::Solid,
        "label" => RedactionStyle::Label,
        _ => RedactionStyle::Blur,
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_preset, parse_style, rgb_to_rgba, rgba_to_rgb};
    use kakusu_core::{Preset, RedactionStyle};

    #[test]
    fn rgba_rgb_round_trip_preserves_channels() {
        let rgba = vec![10, 20, 30, 255, 40, 50, 60, 128];
        let rgb = rgba_to_rgb(&rgba, 2, 1).expect("valid RGBA");
        let back = rgb_to_rgba(&rgb);
        assert_eq!(back, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn parses_presets_and_styles() {
        assert_eq!(parse_preset("minimal"), Preset::Minimal);
        assert_eq!(parse_preset("paranoid"), Preset::Paranoid);
        assert_eq!(parse_preset("balanced"), Preset::Balanced);
        assert_eq!(parse_style("pixelate"), RedactionStyle::Pixelate);
        assert_eq!(parse_style("solid"), RedactionStyle::Solid);
        assert_eq!(parse_style("label"), RedactionStyle::Label);
        assert_eq!(parse_style("blur"), RedactionStyle::Blur);
    }
}
