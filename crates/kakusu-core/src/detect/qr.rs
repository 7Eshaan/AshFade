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
    let mut found = Vec::new();

    scan_luminance(image, false, pad, &mut found);
    scan_luminance(image, true, pad, &mut found);

    deduplicate_qr_boxes(found)
}

fn scan_luminance(image: &RgbImage, invert: bool, pad: u32, out: &mut Vec<Detection>) {
    let (width, height) = image.dimensions();
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| {
            let rgb = image.get_pixel(x as u32, y as u32).0;
            let luma =
                ((u32::from(rgb[0]) * 299 + u32::from(rgb[1]) * 587 + u32::from(rgb[2]) * 114)
                    / 1000) as u8;
            if invert { 255 - luma } else { luma }
        });

    for grid in prepared.detect_grids() {
        let Some(rect) = bounds_to_bbox(&grid.bounds, pad, width, height) else {
            continue;
        };

        let reason = match grid.decode() {
            Ok((_meta, content)) => classify_qr_payload(&content),
            Err(_) => "QR code (potential auth token or secret)",
        };

        out.push(Detection {
            kind: SecretKind::QrCode,
            confidence: Confidence::High,
            rect,
            reason: reason.into(),
            enabled: true,
        });
    }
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
    for det in detections.drain(..) {
        if let Some(existing) = merged
            .iter_mut()
            .find(|e| boxes_intersect(e.rect, det.rect))
        {
            existing.rect = existing.rect.union(det.rect);
        } else {
            merged.push(det);
        }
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
        let secret_payload = "otpauth://totp/Kakusu:alice@example.com?secret=JBSWY3DPEHPK3PXP";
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
        for style in [RedactionStyle::Blur, RedactionStyle::Label] {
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
    fn blank_image_has_no_qr_false_positives() {
        let img = RgbImage::from_pixel(320, 200, Rgb([20, 24, 32]));
        assert_eq!(detect_qr_codes(&img, 4), Vec::new());
    }
}
