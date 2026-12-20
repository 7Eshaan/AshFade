//! Locate straight 1D bar patterns without decoding or retaining their contents.
use super::{Confidence, Detection, SecretKind};
use crate::BBox;
use image::RgbImage;

/// Detect high-contrast, axis-aligned 1D barcode candidates in either polarity.
/// Requires a repeated pattern of varying bar widths. Payloads are never decoded.
/// This heuristic can also match striped graphics. It excludes printed captions.
#[must_use]
pub fn detect_barcodes(image: &RgbImage, padding_px: u32) -> Vec<Detection> {
    let mut boxes = Vec::new();
    for vertical in [false, true] {
        let (width, height) = if vertical {
            (image.height(), image.width())
        } else {
            image.dimensions()
        };
        if width < 40 || height < 16 {
            continue;
        }
        let mut edges = Vec::new();
        let mut bands: Vec<Band> = Vec::new();
        for y in 0..height {
            edges.clear();
            let mut previous = None;
            for x in 0..width {
                let [r, g, b] = if vertical {
                    image.get_pixel(y, x)
                } else {
                    image.get_pixel(x, y)
                }
                .0;
                let dark = u16::from(r) + 2 * u16::from(g) + u16::from(b) < 512;
                if previous.is_some_and(|p| p != dark) {
                    edges.push(x);
                }
                previous = Some(dark);
            }
            for group in edges.chunk_by(|a, b| b - a <= 32) {
                // Split at a quiet zone (typically at least 7 modules wide).
                if group.len() < 26 {
                    continue;
                }
                let unit = group.windows(2).map(|p| p[1] - p[0]).min().unwrap();
                for pattern in group.chunk_by(|a, b| b - a <= unit * 5) {
                    if !plausible(pattern, unit) {
                        continue;
                    }
                    if let Some(band) = bands.iter_mut().find(|b| b.end == y && b.edges == pattern)
                    {
                        band.end += 1;
                    } else {
                        bands.push(Band {
                            edges: pattern.to_vec(),
                            start: y,
                            end: y + 1,
                            unit,
                        });
                    }
                }
            }
            bands.retain(|band| {
                if band.end > y && y + 1 < height {
                    return true;
                }
                if band.end - band.start >= 16 {
                    let left = band.edges[0];
                    let right = band.edges[band.edges.len() - 1];
                    // EAN guard bars may extend five modules beyond the other bars.
                    let top = band.start.saturating_sub(5 * band.unit);
                    let bottom = band.end.saturating_add(5 * band.unit).min(height);
                    let rect = if vertical {
                        BBox::new(top, left, bottom - top, right - left)
                    } else {
                        BBox::new(left, top, right - left, bottom - top)
                    };
                    boxes.push(Detection {
                        kind: SecretKind::Barcode,
                        confidence: Confidence::Medium,
                        rect: rect.padded(padding_px, image.width(), image.height()),
                        enabled: true,
                        reason: "Possible 1D barcode".into(),
                    });
                }
                false
            });
        }
    }
    boxes
}

struct Band {
    edges: Vec<u32>,
    start: u32,
    end: u32,
    unit: u32,
}

fn plausible(edges: &[u32], unit: u32) -> bool {
    // Quiet zones on both sides give an even number of transitions.
    if edges.len() < 26 || !edges.len().is_multiple_of(2) || edges[edges.len() - 1] - edges[0] < 40
    {
        return false;
    }
    let narrow = edges.windows(2).filter(|w| w[1] - w[0] == unit).count();
    narrow >= 5 && edges.len() - 1 - narrow >= 5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RedactionStyle, redact_in_place};
    use image::{Rgb, imageops};
    #[test]
    fn finds_whole_code_in_either_axis_and_polarity() {
        let original = image::load_from_memory(include_bytes!(
            "../../../kakusu-ocr/tests/fixtures/barcode_fake.png"
        ))
        .unwrap()
        .into_rgb8();
        for rotated in [false, true] {
            let mut img = if rotated {
                imageops::rotate90(&original)
            } else {
                original.clone()
            };
            for _ in 0..2 {
                let found = detect_barcodes(&img, 4);
                assert_eq!(found.len(), 1);
                let r = found[0].rect;
                assert_eq!(found[0].kind, SecretKind::Barcode);
                for (x, y, p) in img.enumerate_pixels() {
                    if p != img.get_pixel(0, 0) {
                        assert!(x >= r.x && x < r.right() && y >= r.y && y < r.bottom());
                    }
                }
                for style in [
                    RedactionStyle::Blur,
                    RedactionStyle::Pixelate,
                    RedactionStyle::Solid,
                    RedactionStyle::Label,
                ] {
                    let mut out = img.clone();
                    redact_in_place(&mut out, &found, style);
                    assert_eq!(detect_barcodes(&out, 0), Vec::new());
                }
                imageops::invert(&mut img);
            }
        }
    }

    #[test]
    fn rejects_short_or_uniform_stripes() {
        let grid = RgbImage::from_fn(250, 100, |x, _| Rgb([if x % 4 < 2 { 0 } else { 255 }; 3]));
        assert_eq!(detect_barcodes(&grid, 4), Vec::new());
        let thin = RgbImage::from_fn(250, 12, |x, _| Rgb([if x % 5 < 2 { 0 } else { 255 }; 3]));
        assert_eq!(detect_barcodes(&thin, 4), Vec::new());
    }
}
