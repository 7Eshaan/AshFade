//! Pure-Rust QR code detector for 2FA TOTP secrets, Wi-Fi credentials, and auth tokens.
//!
//! Operates directly on pixels via [`rqrr`] (no OCR required, WASM-clean, `#![forbid(unsafe_code)]`).
//! Decoded payloads are used strictly to classify a safe, non-leaking explanation
//! (e.g., `"QR code (2FA / TOTP secret)"`) and are never logged or surfaced in output.

use image::RgbImage;

use crate::detect::{Confidence, Detection, SecretKind};
use crate::ocr::BBox;

/// Scans `image` for QR codes and returns padded, deduplicated [`Detection`]s.
///
/// Checks both standard dark-on-light QR codes and inverted light-on-dark QR codes
/// (common in dark-mode terminals and security dialogs).
pub fn detect_qr_codes(image: &RgbImage, padding_px: u32) -> Vec<Detection> {
    let (width, height) = image.dimensions();
    if width < 21 || height < 21 {
        return Vec::new();
    }

    let pad = padding_px.max(6);
    // Each pass writes directly into its own rqrr buffer. No shared mutable
    // pixels or third full-frame luminance buffer. Always merge normal first.
    let normal = || scan_polarity(image, pad, 0);
    let inverted = || scan_polarity(image, pad, 255);
    let found = if !cfg!(target_family = "wasm") && image.as_raw().len() >= 3 * 256 * 1024 {
        std::thread::scope(|scope| {
            let other = std::thread::Builder::new().spawn_scoped(scope, inverted);
            let mut found = normal();
            // Thread creation is optional. Never omit the second scan on failure.
            found.extend(match other {
                Ok(task) => task
                    .join()
                    .unwrap_or_else(|err| std::panic::resume_unwind(err)),
                Err(_) => inverted(),
            });
            found
        })
    } else {
        let mut found = normal();
        found.extend(inverted());
        found
    };
    deduplicate_qr_boxes(found)
}

const GENERIC_QR_REASON: &str = "QR code (potential auth token or secret)";

fn scan_polarity(image: &RgbImage, pad: u32, invert: u8) -> Vec<Detection> {
    let (width, height) = image.dimensions();
    let w = width as usize;
    let pixels = image.as_raw().as_chunks::<3>().0;
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, height as usize, |x, y| {
        let [r, g, b] = pixels[y * w + x];
        let luma = (u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8;
        (luma as u8) ^ invert
    });
    let mut out = Vec::new();
    for grid in prepared.detect_grids() {
        let Some(rect) = bounds_to_bbox(&grid.bounds, pad, width, height) else {
            continue;
        };

        let reason = match grid.decode() {
            Ok((_meta, content)) => classify_qr_payload(&content),
            Err(_) => GENERIC_QR_REASON,
        };

        out.push(Detection {
            kind: SecretKind::QrCode,
            confidence: Confidence::High,
            rect,
            reason: reason.into(),
            enabled: true,
        });
    }
    out
}

fn bounds_to_bbox(bounds: &[rqrr::Point; 4], pad: u32, img_w: u32, img_h: u32) -> Option<BBox> {
    let min_x = bounds.iter().map(|p| p.x).min()?.max(0) as u32;
    let min_y = bounds.iter().map(|p| p.y).min()?.max(0) as u32;
    let max_x = bounds.iter().map(|p| p.x).max()?.max(0) as u32;
    let max_y = bounds.iter().map(|p| p.y).max()?.max(0) as u32;

    if max_x <= min_x || max_y <= min_y {
        return None;
    }

    let raw = BBox::new(min_x, min_y, max_x - min_x, max_y - min_y);
    let padded = raw.padded(pad, img_w, img_h);
    (padded.width >= 16 && padded.height >= 16).then_some(padded)
}

/// Classifies a decoded QR payload into a safe explanation without ever exposing its contents.
fn classify_qr_payload(payload: &str) -> &'static str {
    let trimmed = payload.trim();
    let lower = trimmed.to_ascii_lowercase();

    if lower.starts_with("otpauth://") || lower.starts_with("otpauth-migration://") {
        "QR code (2FA / TOTP enrollment secret)"
    } else if lower.starts_with("wifi:") {
        "QR code (Wi-Fi network credentials)"
    } else if lower.starts_with("bitcoin:")
        || lower.starts_with("ethereum:")
        || lower.starts_with("upi://")
    {
        "QR code (payment / wallet URI)"
    } else if lower.starts_with("http://") || lower.starts_with("https://") {
        "QR code (embedded URL / auth link)"
    } else {
        "QR code (encoded payload)"
    }
}

fn deduplicate_qr_boxes(mut detections: Vec<Detection>) -> Vec<Detection> {
    let mut merged: Vec<Detection> = Vec::with_capacity(detections.len());
    for mut det in detections.drain(..) {
        let mut idx = 0;
        while idx < merged.len() {
            if boxes_intersect(merged[idx].rect, det.rect) {
                let existing = merged.swap_remove(idx);
                det.rect = existing.rect.union(det.rect);
                // The enlarged rectangle can now reach an earlier box.
                idx = 0;
                if det.reason == GENERIC_QR_REASON && existing.reason != GENERIC_QR_REASON {
                    det.reason = existing.reason;
                }
            } else {
                idx += 1;
            }
        }
        merged.push(det);
    }
    merged.sort_by_key(|d| (d.rect.y, d.rect.x));
    merged
}

const fn boxes_intersect(a: BBox, b: BBox) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};
    use qrcode::{Color, QrCode};

    use super::detect_qr_codes;
    use crate::detect::SecretKind;
    use crate::redact::{RedactionStyle, redact_in_place};

    fn render_qr_screenshot(payload: &str, dark_on_light: bool) -> RgbImage {
        let code = QrCode::new(payload.as_bytes()).expect("valid QR payload");
        let modules = code.width();
        let scale = 6u32;
        let quiet = 24u32;
        let canvas_w = (modules as u32) * scale + quiet * 2 + 80;
        let canvas_h = (modules as u32) * scale + quiet * 2 + 40;

        let (bg, fg) = if dark_on_light {
            (Rgb([245, 247, 250]), Rgb([15, 23, 42]))
        } else {
            (Rgb([15, 23, 42]), Rgb([245, 247, 250]))
        };

        let mut img = RgbImage::from_pixel(canvas_w, canvas_h, bg);
        let ox = 40 + quiet;
        let oy = 20 + quiet;

        for my in 0..modules {
            for mx in 0..modules {
                if code[(mx, my)] == Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(
                                ox + (mx as u32) * scale + dx,
                                oy + (my as u32) * scale + dy,
                                fg,
                            );
                        }
                    }
                }
            }
        }
        img
    }

    #[test]
    fn detects_totp_qr_without_leaking_payload_and_redaction_destroys_it() {
        let secret_payload = "otpauth://totp/AshFade:alice@example.com?secret=JBSWY3DPEHPK3PXP";
        let img = render_qr_screenshot(secret_payload, true);

        let dets = detect_qr_codes(&img, 4);
        assert_eq!(dets.len(), 1, "expected exactly one QR code detection");
        assert_eq!(dets[0].kind, SecretKind::QrCode);
        assert!(
            dets[0].reason.contains("2FA / TOTP"),
            "unexpected reason: {}",
            dets[0].reason
        );
        assert!(
            !dets[0].reason.contains("JBSWY3DPEHPK3PXP"),
            "reason must never expose decoded secret payload"
        );

        // Verify irreversible redaction destroys the QR code completely across styles.
        for style in [
            RedactionStyle::Blur,
            RedactionStyle::Pixelate,
            RedactionStyle::Solid,
            RedactionStyle::Label,
        ] {
            let mut redacted = img.clone();
            redact_in_place(&mut redacted, &dets, style);
            let remaining = detect_qr_codes(&redacted, 4);
            assert!(
                remaining.is_empty(),
                "QR code survived {style:?} redaction!"
            );
        }
    }

    #[test]
    fn detects_inverted_dark_mode_wifi_qr() {
        let img = render_qr_screenshot("WIFI:T:WPA;S:CorpNet;P:SuperFakePass99;;", false);
        let dets = detect_qr_codes(&img, 4);
        assert_eq!(dets.len(), 1);
        assert_eq!(dets[0].kind, SecretKind::QrCode);
        assert!(dets[0].reason.contains("Wi-Fi"));
        assert!(!dets[0].reason.contains("SuperFakePass99"));
    }

    #[test]
    fn large_scan_keeps_both_polarities_in_reading_order() {
        let mut canvas = RgbImage::from_pixel(1100, 500, Rgb([145; 3]));
        for (x, dark) in [(0, true), (600, false)] {
            let qr = render_qr_screenshot("WIFI:T:WPA;S:Demo;P:Fake1234;;", dark);
            image::imageops::replace(&mut canvas, &qr, x, x / 6);
        }
        let found = detect_qr_codes(&canvas, 4);
        assert_eq!(found.len(), 2);
        assert!(found[0].rect.right() < 600 && found[1].rect.x > 600);
        assert!(found.iter().all(|d| d.reason.contains("Wi-Fi")));
    }

    #[test]
    fn blank_image_has_no_qr_false_positives() {
        let img = RgbImage::from_pixel(320, 200, Rgb([20, 24, 32]));
        assert_eq!(detect_qr_codes(&img, 4), Vec::new());
    }
}
