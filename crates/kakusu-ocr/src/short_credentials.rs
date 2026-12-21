//! Cross-check small credential panels where a clipped value may have been
//! dropped entirely. A text-only retry cannot recover a missing observation.

use image::RgbImage;
use kakusu_core::detect::KnownFormatDetector;
use kakusu_core::locate::DocumentIndex;
use kakusu_core::{BBox, Confidence, Detector, OcrError, OcrOutput, Preset, SecretKind};

use crate::{OcrsBackend, is_dark_mode_image};

pub(super) fn bounded_frame(image: RgbImage) -> Option<RgbImage> {
    (u64::from(image.width()) * u64::from(image.height()) <= 512_000).then_some(image)
}

fn overlaps(a: BBox, b: BBox) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

pub(super) fn supplement(image: &RgbImage, native: &mut OcrOutput) -> Result<(), OcrError> {
    // Bound the extra work to one native-resolution pass. No adaptive retries,
    // permanent second model cache or additional frame queued on the worker.
    let (width, height) = image.dimensions();
    if native.lines.is_empty() {
        return Ok(());
    }
    let index = DocumentIndex::from_ocr(native);
    let known = KnownFormatDetector.detect(&index.text, Preset::Minimal);
    // Short HTTP credentials and truncated key IDs are evidence of a panel
    // showing previews. Ordinary full-length keys don't warrant a second pass.
    if !known.iter().any(|m| {
        m.confidence == Confidence::Medium
            && matches!(m.kind, SecretKind::ApiKey | SecretKind::Token)
            && m.span.len() < 20
    }) {
        return Ok(());
    }
    let covered = index.locate(&known, 0, width, height);
    let retry = OcrsBackend::from_embedded()?.recognize_preprocessed(
        image,
        1,
        is_dark_mode_image(image),
    )?;
    for line in retry.lines {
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
    native.lines.sort_by_key(|l| (l.bbox.y, l.bbox.x));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kakusu_core::{PipelineConfig, TextLine, Word, default_detectors, detect_from_ocr};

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
}
