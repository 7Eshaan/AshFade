//! Bounded token retries. Preserve the original geometry and all certain glyphs.
use super::{OcrsBackend, is_dark_mode_image};
use ashfade_core::{BBox, OcrOutput, Word};
use image::RgbImage;

/// Stretch a genuinely narrow contrast range using a single-pass 256-byte LUT, avoiding
/// amplification of blank-frame noise. Exits early as soon as normal contrast is observed.
pub(super) fn stretch(image: &RgbImage) -> Option<RgbImage> {
    let (mut lo, mut hi) = (255u8, 0u8);
    for &v in image.as_raw() {
        lo = lo.min(v);
        hi = hi.max(v);
        if hi - lo > 64 {
            return None;
        }
    }
    let range = hi.saturating_sub(lo);
    if range < 8 {
        return None;
    }
    let mut lut = [0u8; 256];
    for (idx, entry) in lut.iter_mut().enumerate() {
        let v = (idx as u8).saturating_sub(lo);
        *entry = (u16::from(v) * 255 / u16::from(range)).min(255) as u8;
    }
    let stretched: Vec<u8> = image
        .as_raw()
        .iter()
        .map(|&v| lut[usize::from(v)])
        .collect();
    RgbImage::from_raw(image.width(), image.height(), stretched)
}

pub(super) fn uncertain(text: &str) -> bool {
    text.is_ascii()
        && text.len() >= 6
        && !text.contains("://")
        && text
            .as_bytes()
            .windows(3)
            .any(|s| s[1] == b'?' && s[0].is_ascii_alphanumeric() && s[2].is_ascii_alphanumeric())
}

fn repair(word: &mut Word, other: &Word, area: BBox) -> bool {
    let bbox = other.bbox;
    let tolerance = word.bbox.height / 2 + 1;
    if bbox.x.abs_diff(word.bbox.x - area.x) > tolerance
        || bbox.right().abs_diff(word.bbox.right() - area.x) > tolerance
        || bbox.y.abs_diff(word.bbox.y - area.y) > tolerance
        || bbox.bottom().abs_diff(word.bbox.bottom() - area.y) > tolerance
        || word.text.len() != other.text.len()
        || !other.text.is_ascii()
        || other.text.contains('?')
        || !word.text.bytes().zip(other.text.bytes()).all(|(a, b)| {
            a == b || (a == b'?' && (b.is_ascii_alphanumeric() || b"_-@./:+=".contains(&b)))
        })
    {
        return false;
    }
    word.text.clone_from(&other.text);
    true
}

impl OcrsBackend {
    pub(super) fn retry_uncertain(&self, image: &RgbImage, output: &mut OcrOutput) {
        for word in output
            .lines
            .iter_mut()
            .flat_map(|l| &mut l.words)
            .filter(|word| uncertain(&word.text))
            .take(3)
        {
            let area = word
                .bbox
                .padded(word.bbox.height / 2, image.width(), image.height());
            if u64::from(area.width) * u64::from(area.height) > 100_000 {
                continue;
            }
            let crop = image::imageops::crop_imm(image, area.x, area.y, area.width, area.height)
                .to_image();
            let enhanced = stretch(&crop);
            let input = enhanced.as_ref().unwrap_or(&crop);
            if let Ok(retry) = self.recognize_preprocessed(input, 2, is_dark_mode_image(input)) {
                for other in retry.lines.iter().flat_map(|l| &l.words) {
                    if repair(word, other, area) {
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    #[test]
    fn contrast_stretch_preserves_original_and_rejects_noise() {
        let mut frame = RgbImage::from_pixel(2, 1, Rgb([150; 3]));
        assert!(stretch(&frame).is_none());
        for (shade, expected) in [(148, false), (139, true), (250, false)] {
            frame.put_pixel(0, 0, Rgb([shade; 3]));
            let stretched = stretch(&frame);
            assert_eq!(stretched.is_some(), expected);
            if let Some(img) = stretched {
                assert_eq!(img.as_raw(), &[0, 0, 0, 255, 255, 255]);
                assert_eq!(frame.get_pixel(0, 0).0, [139; 3]);
            }
        }
    }
    #[cfg(feature = "embedded-models")]
    #[test]
    fn real_crop_recovers_uncertain_separator_without_moving_boxes() {
        let frame = image::load_from_memory(include_bytes!("../tests/fixtures/recovery_fake.png"))
            .unwrap()
            .into_rgb8();
        let bbox = BBox::new(25, 80, 120, 18);
        let word = Word::new("1234?5678", bbox);
        let mut doc = OcrOutput {
            lines: vec![ashfade_core::TextLine {
                words: vec![word],
                bbox,
            }],
        };
        OcrsBackend::from_embedded()
            .unwrap()
            .retry_uncertain(&frame, &mut doc);
        let result = &doc.lines[0].words[0];
        assert_eq!(result.text, "1234-5678");
        assert_eq!(result.bbox, bbox);
    }

    #[test]
    fn crop_must_confirm_all_other_glyphs_and_geometry() {
        let area = BBox::new(60, 50, 110, 30);
        let mut word = Word::new("fake?demo.test", BBox::new(65, 55, 100, 16));
        assert!(uncertain(&word.text));
        assert!(!uncertain("https://demo.test/?key=fake"));
        let mut other = Word::new("fake@demo.test", BBox::new(35, 5, 70, 16));
        assert!(!repair(&mut word, &other, area));
        other.bbox = BBox::new(5, 5, 100, 16);
        for invalid in [
            "fake@other.dev",
            "fake@demo.tes",
            "fake?demo.test",
            "fake demo.test",
        ] {
            other.text = invalid.into();
            assert!(!repair(&mut word, &other, area));
        }
        other.text = "fake@demo.test".into();
        assert!(repair(&mut word, &other, area));
        assert_eq!(word.text, other.text);
        assert_eq!(word.bbox, BBox::new(65, 55, 100, 16));
    }
}
