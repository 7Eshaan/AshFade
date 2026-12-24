//! Cross-check small credential panels where a clipped or middle row may have
//! been dropped entirely by Apple Vision. A text-only retry cannot recover a
//! missing observation.

use ashfade_core::detect::KnownFormatDetector;
use ashfade_core::locate::DocumentIndex;
use ashfade_core::{
    BBox, Confidence, Detector, OcrBackend, OcrError, OcrOutput, Preset, SecretKind, TextLine,
};
use image::RgbImage;

use crate::{OcrsBackend, is_dark_mode_image};

pub(super) fn bounded_frame(image: RgbImage) -> Option<RgbImage> {
    (u64::from(image.width()) * u64::from(image.height()) <= 512_000).then_some(image)
}

fn overlaps(a: BBox, b: BBox) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn pixel_luma(image: &RgbImage, x: u32, y: u32) -> i32 {
    let [red, green, blue] = image.get_pixel(x, y).0;
    (i32::from(red) * 299 + i32::from(green) * 587 + i32::from(blue) * 114) / 1000
}

/// Returns bounding boxes of unrecognized text bands hiding in unusually tall
/// vertical gaps between consecutive Vision lines (e.g., macOS Vision dropping
/// one row in a dark-mode JSON key list). Ignores thin horizontal divider rules
/// and flat fills, and caps the result at 2 gaps to keep retry cost bounded.
fn unrecognized_text_gaps(image: &RgbImage, lines: &[TextLine]) -> Vec<BBox> {
    if lines.len() < 2 {
        return Vec::new();
    }
    let (img_w, img_h) = image.dimensions();
    if img_w < 64 || img_h < 32 {
        return Vec::new();
    }

    let mut heights: Vec<u32> = lines
        .iter()
        .map(|l| l.bbox.height)
        .filter(|&h| h >= 8)
        .collect();
    if heights.is_empty() {
        return Vec::new();
    }
    heights.sort_unstable();
    let median_h = heights[heights.len() / 2];

    let mut corners = [
        pixel_luma(image, 0, 0),
        pixel_luma(image, img_w - 1, 0),
        pixel_luma(image, 0, img_h - 1),
        pixel_luma(image, img_w - 1, img_h - 1),
    ];
    corners.sort_unstable();
    let bg_luma = i32::midpoint(corners[1], corners[2]);

    let min_x = lines.iter().map(|l| l.bbox.x).min().unwrap_or(0);
    let max_x = lines
        .iter()
        .map(|l| l.bbox.right())
        .max()
        .unwrap_or(img_w)
        .min(img_w);
    if max_x <= min_x.saturating_add(40) {
        return Vec::new();
    }

    let mut ordered: Vec<BBox> = lines.iter().map(|l| l.bbox).collect();
    ordered.sort_by_key(|b| b.y);

    let mut gaps = Vec::new();
    for pair in ordered.windows(2) {
        let band_top = pair[0].bottom();
        let band_bot = pair[1].y.min(img_h);
        let gap_top = band_top.saturating_add(4);
        let gap_bot = band_bot.saturating_sub(4);
        if gap_bot < gap_top.saturating_add(median_h.max(12)) {
            continue;
        }
        // Count rows containing high-contrast glyph strokes (multiple ink/bg transitions,
        // which excludes flat backgrounds and solid UI divider rules).
        let mut stroke_rows = 0u32;
        for y in gap_top..gap_bot {
            let mut prev_ink = false;
            let mut transitions = 0u32;
            let mut x = min_x;
            while x < max_x {
                let ink = (pixel_luma(image, x, y) - bg_luma).abs() >= 48;
                if ink != prev_ink {
                    transitions += 1;
                    prev_ink = ink;
                }
                x += 2;
            }
            if transitions >= 12 {
                stroke_rows += 1;
                if stroke_rows >= 6 {
                    gaps.push(BBox::new(0, band_top, img_w, band_bot - band_top));
                    break;
                }
            }
        }
        if gaps.len() >= 2 {
            break;
        }
    }
    gaps
}

fn accept_missing_credentials(
    lines: Vec<TextLine>,
    covered: &[ashfade_core::Detection],
    width: u32,
    height: u32,
    native: &mut OcrOutput,
) {
    for line in lines {
        // Accept only independently recognizable credentials. Keep the native
        // text, geometry and line context for everything else. The normal
        // detector stack applies user allowlists and padding after recovery.
        let candidate = OcrOutput { lines: vec![line] };
        let row = DocumentIndex::from_ocr(&candidate);
        let hits = KnownFormatDetector.detect(&row.text, Preset::Minimal);
        if row.locate(&hits, 0, width, height).iter().any(|d| {
            matches!(d.kind, SecretKind::ApiKey | SecretKind::Token)
                && !covered.iter().any(|b| overlaps(b.rect, d.rect))
        }) {
            native.lines.extend(candidate.lines);
        }
    }
}

pub(super) fn supplement(image: &RgbImage, native: &mut OcrOutput) -> Result<(), OcrError> {
    // Bound extra work to small frames. No permanent second model cache or
    // additional frame queued on the worker.
    let (width, height) = image.dimensions();
    if native.lines.is_empty() {
        return Ok(());
    }
    let index = DocumentIndex::from_ocr(native);
    let known = KnownFormatDetector.detect(&index.text, Preset::Minimal);
    // Short HTTP credentials / truncated key IDs signal a clipped preview panel;
    // a stroked text gap inside a known-key list signals a row dropped by Vision.
    let has_short_preview = known.iter().any(|m| {
        m.confidence == Confidence::Medium
            && matches!(m.kind, SecretKind::ApiKey | SecretKind::Token)
            && m.span.len() < 20
    });
    let gaps = if known.is_empty() {
        Vec::new()
    } else {
        unrecognized_text_gaps(image, &native.lines)
    };
    if !has_short_preview && gaps.is_empty() {
        return Ok(());
    }
    let covered = index.locate(&known, 0, width, height);
    let backend = OcrsBackend::from_embedded()?;
    let retry = if gaps.is_empty() {
        backend.recognize_preprocessed(image, 1, is_dark_mode_image(image))?
    } else {
        backend.recognize(image)?
    };
    accept_missing_credentials(retry.lines, &covered, width, height, native);
    native.lines.sort_by_key(|l| (l.bbox.y, l.bbox.x));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashfade_core::{PipelineConfig, TextLine, Word, default_detectors, detect_from_ocr};

    fn observation(text: &str, bbox: BBox) -> TextLine {
        TextLine {
            words: vec![Word::new(text, bbox)],
            bbox,
        }
    }

    #[test]
    fn retry_retains_only_small_frames() {
        assert!(bounded_frame(RgbImage::new(800, 640)).is_some());
        assert!(bounded_frame(RgbImage::new(801, 640)).is_none());
    }

    #[test]
    fn recovers_missing_and_damaged_rows_without_duplicating_native_findings() {
        let image =
            image::load_from_memory(include_bytes!("../tests/fixtures/cropped_keys_fake.png"))
                .unwrap()
                .into_rgb8();
        for damaged in [false, true] {
            let mut native = OcrOutput {
                lines: vec![
                    observation("X-API-Key: fake975", BBox::new(22, 106, 216, 24)),
                    observation("Authorization: Bearer fake864", BBox::new(22, 146, 348, 20)),
                ],
            };
            if damaged {
                native
                    .lines
                    .insert(0, observation("Key: ???", BBox::new(22, 66, 236, 20)));
            }
            let original = native.clone();
            let scan = |ocr: &OcrOutput| {
                detect_from_ocr(
                    ocr,
                    &image,
                    &default_detectors(&[]),
                    &PipelineConfig {
                        detect_qr_codes: false,
                        ..Default::default()
                    },
                    None,
                )
            };
            assert_eq!(scan(&native).len(), 2);
            supplement(&image, &mut native).unwrap();
            assert_eq!(native.lines.len(), original.lines.len() + 1);
            assert!(
                original
                    .lines
                    .iter()
                    .all(|line| native.lines.contains(line))
            );
            let detections = scan(&native);
            assert_eq!(detections.len(), 3);
            let key = detections[0].rect;
            assert!(key.x <= 82 && key.y <= 67 && key.right() >= 225 && key.bottom() >= 84);
            assert!(key.x > 65 && key.bottom() < 106);

            // The same document with all findings already present stays intact.
            let complete = native.clone();
            supplement(&image, &mut native).unwrap();
            assert!(native.eq(&complete), "retry changed complete OCR output");
        }
    }

    #[test]
    fn recovers_dropped_middle_row_in_json_key_list() {
        let image = image::load_from_memory(include_bytes!(
            "../tests/fixtures/modern_keys_json_fake.png"
        ))
        .unwrap()
        .into_rgb8();
        let mut native = OcrOutput {
            lines: vec![
                observation(
                    "\"anthropic\": \"sk-ant-api03-FakeAnthropicKey0123456789abcdef\",",
                    BBox::new(50, 100, 702, 26),
                ),
                observation(
                    "\"webhook\": \"whsec_0123456789abcdefFakeWebhookSecret\",",
                    BBox::new(50, 154, 610, 28),
                ),
                observation(
                    "\"groq\": \"gsk_FakeGroqApiKey0123456789abcdefghijklmnop\",",
                    BBox::new(50, 266, 634, 30),
                ),
            ],
        };
        assert_eq!(unrecognized_text_gaps(&image, &native.lines).len(), 1);
        supplement(&image, &mut native).unwrap();
        assert_eq!(native.lines.len(), 4);
        assert!(
            native
                .lines
                .iter()
                .any(|l| l.bbox.y >= 200 && l.bbox.y <= 220)
        );
        // Once the middle row is present, no unrecognized text gap remains.
        assert_eq!(unrecognized_text_gaps(&image, &native.lines), Vec::new());
    }
}
