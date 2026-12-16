//! Irreversible pixel redaction styles and metadata-free PNG encoding.
//!
//! Plain Gaussian blur and small-cell pixelation can often be reversed via
//! deconvolution or Depix-style dictionary attacks because original glyph geometry
//! leaks into the blurred/averaged output.
//!
//! **Kakusu destroys the original pixels before rendering any visual effect:**
//! every style synthesizes the replacement region strictly from the *surrounding
//! context ring outside the bounding box* (zero interior secret pixels are ever
//! sampled), then applies cosmetic styling (frosted blur, coarse mosaic cells,
//! solid bar, or category label chip) on top. Mutual information between the
//! original secret glyphs and the redacted box is mathematically zero.

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::detect::{Detection, SecretKind};
use crate::font::{draw_label_text_aa, measure_label_width};
use crate::ocr::BBox;

/// Visual style used to render an irreversible redaction region.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactionStyle {
    /// Context-synthesized frosted replacement followed by cosmetic blur (default).
    #[default]
    Blur,
    /// Large coarse mosaic cells synthesized strictly from surrounding context.
    Pixelate,
    /// Clean opaque bar with adaptive contrast.
    Solid,
    /// Clean color-coded chip displaying the secret category (e.g., `API KEY`, `EMAIL`).
    Label,
}

/// Errors produced when encoding a redacted PNG.
#[derive(Debug, Error)]
pub enum RedactError {
    /// PNG encoding failed.
    #[error("failed to encode metadata-free PNG: {0}")]
    Encode(String),
}

/// Applies all enabled `detections` irreversibly to `image` in place.
pub fn redact_in_place(image: &mut RgbImage, detections: &[Detection], style: RedactionStyle) {
    let (img_w, img_h) = image.dimensions();
    if img_w == 0 || img_h == 0 {
        return;
    }

    // Snapshot the untouched source so overlapping boxes never read half-redacted borders.
    let source = image.clone();

    for detection in detections.iter().filter(|d| d.enabled) {
        let rect = clamp_box(detection.rect, img_w, img_h);
        if rect.width == 0 || rect.height == 0 {
            continue;
        }

        match style {
            RedactionStyle::Blur => apply_irreversible_blur(&source, image, rect),
            RedactionStyle::Pixelate => apply_irreversible_pixelate(&source, image, rect),
            RedactionStyle::Solid => apply_solid(&source, image, rect),
            RedactionStyle::Label => apply_label(&source, image, rect, detection.kind),
        }
    }
}

/// Encodes `image` as a fresh RGB PNG with **zero metadata** (no EXIF, no tEXt/iTXt chunks).
pub fn encode_clean_png(image: &RgbImage) -> Result<Vec<u8>, RedactError> {
    let mut buf = Vec::new();
    let encoder = PngEncoder::new(&mut buf);
    encoder
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|err| RedactError::Encode(err.to_string()))?;
    Ok(buf)
}

/// Surrounding edge colors sampled strictly *outside* `rect`.
#[derive(Debug, Clone, Copy)]
struct BorderPalette {
    top: [f32; 3],
    bottom: [f32; 3],
    left: [f32; 3],
    right: [f32; 3],
    mean: [f32; 3],
}

fn sample_border_palette(src: &RgbImage, rect: BBox) -> BorderPalette {
    let (img_w, img_h) = src.dimensions();
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right().min(img_w);
    let y1 = rect.bottom().min(img_h);

    let ring = 3u32;

    let top = average_region(src, x0, y0.saturating_sub(ring), x1, y0);
    let bottom = average_region(src, x0, y1, x1, y1.saturating_add(ring).min(img_h));
    let left = average_region(src, x0.saturating_sub(ring), y0, x0, y1);
    let right = average_region(src, x1, y0, x1.saturating_add(ring).min(img_w), y1);

    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    for side in [top, bottom, left, right].into_iter().flatten() {
        sum[0] += side[0];
        sum[1] += side[1];
        sum[2] += side[2];
        count += 1.0;
    }

    let fallback = if count > 0.0 {
        [sum[0] / count, sum[1] / count, sum[2] / count]
    } else {
        // Entire image is covered by the box; use neutral slate.
        [28.0, 32.0, 40.0]
    };

    BorderPalette {
        top: top.unwrap_or(fallback),
        bottom: bottom.unwrap_or(fallback),
        left: left.unwrap_or(fallback),
        right: right.unwrap_or(fallback),
        mean: fallback,
    }
}

fn average_region(src: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> Option<[f32; 3]> {
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let rgb = src.get_pixel(x, y).0;
            sum_r += u64::from(rgb[0]);
            sum_g += u64::from(rgb[1]);
            sum_b += u64::from(rgb[2]);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let nf = count as f32;
    Some([sum_r as f32 / nf, sum_g as f32 / nf, sum_b as f32 / nf])
}

fn bilinear_border_color(palette: &BorderPalette, u: f32, v: f32) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let horiz = palette.left[c] * (1.0 - u) + palette.right[c] * u;
        let vert = palette.top[c] * (1.0 - v) + palette.bottom[c] * v;
        out[c] = f32::midpoint(horiz, vert);
    }
    out
}

/// Synthesizes a frosted, context-blended replacement strictly from outside border pixels,
/// then applies a 2-pass separable box blur for visual polish. Zero interior pixels are read.
fn apply_irreversible_blur(src: &RgbImage, dst: &mut RgbImage, rect: BBox) {
    let palette = sample_border_palette(src, rect);
    let w = rect.width as usize;
    let h = rect.height as usize;

    // Subtle frosted contrast shift so the user can clearly see where redaction happened.
    let luma = 0.299 * palette.mean[0] + 0.587 * palette.mean[1] + 0.114 * palette.mean[2];
    let frost_shift: f32 = if luma < 128.0 { 22.0 } else { -22.0 };

    // 1. Synthesize coarse frosted base strictly from border palette + deterministic wave.
    let mut buf = vec![[0.0f32; 3]; w * h];
    let wf = (w.saturating_sub(1)).max(1) as f32;
    let hf = (h.saturating_sub(1)).max(1) as f32;

    for ly in 0..h {
        let v = ly as f32 / hf;
        // Soft vertical feathering at top/bottom 15% edges for a natural frosted blur look.
        let edge_v = (v.min(1.0 - v) * 5.0).clamp(0.0, 1.0);
        for lx in 0..w {
            let u = lx as f32 / wf;
            let edge_u = (u.min(1.0 - u) * 8.0).clamp(0.0, 1.0);
            let mask = edge_u * edge_v;

            let base = bilinear_border_color(&palette, u, v);
            // Deterministic coarse organic shimmer (depends only on box coordinates, not pixels).
            let wave = ((lx as f32 * 0.28 + ly as f32 * 0.17).sin()
                * (lx as f32 * 0.11 - ly as f32 * 0.23).cos())
                * 8.0;

            let idx = ly * w + lx;
            for c in 0..3 {
                buf[idx][c] = (base[c] + (frost_shift + wave) * mask).clamp(0.0, 255.0);
            }
        }
    }

    // 2. Apply cosmetic separable box blur (two passes approximate a smooth Gaussian).
    let radius = (rect.height / 4).clamp(2, 8) as usize;
    let mut scratch = vec![[0.0f32; 3]; w * h];
    for _ in 0..2 {
        box_blur_horizontal(&buf, &mut scratch, w, h, radius);
        box_blur_vertical(&scratch, &mut buf, w, h, radius);
    }

    // 3. Composite frosted pill with anti-aliased rounded corners against border-only background.
    // Zero interior pixels are ever read — corners seamlessly blend into `bilinear_border_color`.
    let cx = (w as f32) * 0.5;
    let cy = (h as f32) * 0.5;
    let half_w = (cx - 0.5).max(0.5);
    let half_h = (cy - 0.5).max(0.5);
    let corner_r = (half_w.min(half_h) * 0.45).clamp(1.5, 6.0);
    let rim_shift: f32 = if luma < 128.0 { 16.0 } else { -16.0 };

    for ly in 0..h {
        let ny = ly as f32 / hf;
        let fy = ly as f32 + 0.5;
        for lx in 0..w {
            let nx = lx as f32 / wf;
            let fx = lx as f32 + 0.5;
            let sdf = sd_rounded_box(fx, fy, cx, cy, half_w, half_h, corner_r);
            let pill_cov = (0.6 - sdf).clamp(0.0, 1.0);
            let rim_cov = (1.15 - sdf.abs()).clamp(0.0, 1.0) * pill_cov * 0.45;

            let bg = bilinear_border_color(&palette, nx, ny);
            let pix = buf[ly * w + lx];
            let red = (bg[0] + (pix[0] - bg[0]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let green = (bg[1] + (pix[1] - bg[1]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let blue = (bg[2] + (pix[2] - bg[2]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst.put_pixel(
                rect.x + lx as u32,
                rect.y + ly as u32,
                Rgb([red, green, blue]),
            );
        }
    }
}

fn box_blur_horizontal(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, radius: usize) {
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius + 1).min(w);
            let mut acc = [0.0f32; 3];
            for xi in x0..x1 {
                let p = src[row + xi];
                acc[0] += p[0];
                acc[1] += p[1];
                acc[2] += p[2];
            }
            let n = (x1 - x0) as f32;
            dst[row + x] = [acc[0] / n, acc[1] / n, acc[2] / n];
        }
    }
}

fn box_blur_vertical(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, radius: usize) {
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius + 1).min(h);
        let n = (y1 - y0) as f32;
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for yi in y0..y1 {
                let p = src[yi * w + x];
                acc[0] += p[0];
                acc[1] += p[1];
                acc[2] += p[2];
            }
            dst[y * w + x] = [acc[0] / n, acc[1] / n, acc[2] / n];
        }
    }
}

/// Synthesizes large coarse mosaic cells strictly from surrounding border context.
fn apply_irreversible_pixelate(src: &RgbImage, dst: &mut RgbImage, rect: BBox) {
    let palette = sample_border_palette(src, rect);
    let cell = (rect.height / 2).clamp(8, 24);
    let wf = rect.width.saturating_sub(1).max(1) as f32;
    let hf = rect.height.saturating_sub(1).max(1) as f32;
    let luma = 0.299 * palette.mean[0] + 0.587 * palette.mean[1] + 0.114 * palette.mean[2];
    let base_shift: f32 = if luma < 128.0 { 18.0 } else { -18.0 };

    let mut cy = 0u32;
    while cy < rect.height {
        let cell_h = cell.min(rect.height - cy);
        let v = (cy + cell_h / 2) as f32 / hf;
        let mut cx = 0u32;
        while cx < rect.width {
            let cell_w = cell.min(rect.width - cx);
            let u = (cx + cell_w / 2) as f32 / wf;
            let base = bilinear_border_color(&palette, u, v);

            // Deterministic per-cell tone jitter derived strictly from cell grid coords.
            let gx = (rect.x + cx) / cell;
            let gy = (rect.y + cy) / cell;
            let hash = gx
                .wrapping_mul(0x9E37_79B9)
                .xor_mix(gy.wrapping_mul(0x85EB_CA6B));
            let jitter = ((hash & 0x1F) as f32 - 15.5) * 1.1;

            let color = Rgb([
                (base[0] + base_shift + jitter).round().clamp(0.0, 255.0) as u8,
                (base[1] + base_shift + jitter).round().clamp(0.0, 255.0) as u8,
                (base[2] + base_shift + jitter).round().clamp(0.0, 255.0) as u8,
            ]);

            for dy in 0..cell_h {
                for dx in 0..cell_w {
                    dst.put_pixel(rect.x + cx + dx, rect.y + cy + dy, color);
                }
            }
            cx += cell;
        }
        cy += cell;
    }
}

trait XorMix {
    fn xor_mix(self, other: Self) -> Self;
}

impl XorMix for u32 {
    fn xor_mix(self, other: Self) -> Self {
        let mut x = self ^ other;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x
    }
}

/// Renders an opaque adaptive-contrast rounded bar with subtle editorial sheen.
fn apply_solid(src: &RgbImage, dst: &mut RgbImage, rect: BBox) {
    let palette = sample_border_palette(src, rect);
    let luma = 0.299 * palette.mean[0] + 0.587 * palette.mean[1] + 0.114 * palette.mean[2];
    let fill = if luma < 128.0 {
        Rgb([30, 31, 29])
    } else {
        Rgb([22, 22, 20])
    };
    let border = if luma < 128.0 {
        Rgb([68, 68, 62])
    } else {
        Rgb([46, 46, 42])
    };

    fill_rounded_pill(dst, rect, &palette, fill, border);
}

/// Renders an editorial color-coded rounded pill chip with anti-aliased vector typography
/// (`API KEY`, `SECRET`, `EMAIL`, `QR CODE`, etc.). Zero interior pixels are ever read.
fn apply_label(src: &RgbImage, dst: &mut RgbImage, rect: BBox, kind: SecretKind) {
    let palette = sample_border_palette(src, rect);
    let (fill, border, text_color) = label_colors(kind);
    fill_rounded_pill(dst, rect, &palette, fill, border);

    let label = kind.chip_label();
    let max_h = (rect.height as f32 * 0.50).clamp(6.0, 26.0);
    let max_w = (rect.width as f32 - 10.0).max(0.0);
    if max_w < 8.0 || rect.height < 10 {
        return;
    }

    let raw_w = measure_label_width(label, max_h);
    let glyph_h = if raw_w > max_w && raw_w > 0.0 {
        (max_h * (max_w / raw_w)).max(5.5)
    } else {
        max_h
    };
    let text_w = measure_label_width(label, glyph_h);
    if text_w + 6.0 <= rect.width as f32 && glyph_h + 4.0 <= rect.height as f32 {
        let tx = rect.x as f32 + (rect.width as f32 - text_w) * 0.5;
        let ty = rect.y as f32 + (rect.height as f32 - glyph_h) * 0.5;
        draw_label_text_aa(
            dst,
            label,
            (tx, ty),
            glyph_h,
            text_color,
            (
                rect.x.saturating_add(2),
                rect.y.saturating_add(1),
                rect.right().saturating_sub(2),
                rect.bottom().saturating_sub(1),
            ),
        );
    }
}

/// Signed distance to a centered rounded rectangle.
fn sd_rounded_box(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
) -> f32 {
    let qx = (px - cx).abs() - (half_w - radius);
    let qy = (py - cy).abs() - (half_h - radius);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - radius
}

/// Renders an anti-aliased rounded pill with a crisp 1px border and subtle top sheen,
/// blending exterior corner pixels strictly against `bilinear_border_color(&palette, u, v)`.
fn fill_rounded_pill(
    dst: &mut RgbImage,
    rect: BBox,
    palette: &BorderPalette,
    fill: Rgb<u8>,
    border: Rgb<u8>,
) {
    let width = rect.width;
    let height = rect.height;
    let wf = width.saturating_sub(1).max(1) as f32;
    let hf = height.saturating_sub(1).max(1) as f32;
    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let half_w = (cx - 0.5).max(0.5);
    let half_h = (cy - 0.5).max(0.5);
    let radius = (half_w.min(half_h) * 0.52).clamp(2.0, 7.0);

    for ly in 0..height {
        let ny = ly as f32 / hf;
        let fy = ly as f32 + 0.5;
        // Subtle vertical architectural sheen (+7 at top edge fading to 0 at bottom)
        let sheen = (1.0 - ny) * 7.0;
        for lx in 0..width {
            let nx = lx as f32 / wf;
            let fx = lx as f32 + 0.5;
            let sdf = sd_rounded_box(fx, fy, cx, cy, half_w, half_h, radius);
            let outer_cov = (0.65 - sdf).clamp(0.0, 1.0);
            let inner_cov = (0.65 - (sdf + 1.15)).clamp(0.0, 1.0);

            let bg = bilinear_border_color(palette, nx, ny);
            let mut rgb = [0u8; 3];
            for ch in 0..3 {
                let fill_c = (f32::from(fill.0[ch]) + sheen).min(255.0);
                let border_c = f32::from(border.0[ch]);
                let pill_c = border_c + (fill_c - border_c) * inner_cov;
                let final_c = bg[ch] + (pill_c - bg[ch]) * outer_cov;
                rgb[ch] = final_c.round().clamp(0.0, 255.0) as u8;
            }
            dst.put_pixel(rect.x + lx, rect.y + ly, Rgb(rgb));
        }
    }
}

const fn label_colors(kind: SecretKind) -> (Rgb<u8>, Rgb<u8>, Rgb<u8>) {
    match kind {
        SecretKind::ApiKey | SecretKind::PrivateKey => {
            (Rgb([58, 20, 13]), Rgb([229, 72, 43]), Rgb([253, 201, 190]))
        }
        SecretKind::Token | SecretKind::EnvSecret => {
            (Rgb([54, 34, 10]), Rgb([217, 138, 43]), Rgb([253, 225, 184]))
        }
        SecretKind::Financial | SecretKind::GovernmentId => {
            (Rgb([58, 17, 27]), Rgb([217, 67, 98]), Rgb([253, 199, 211]))
        }
        SecretKind::Email | SecretKind::Phone => {
            (Rgb([15, 37, 59]), Rgb([61, 139, 214]), Rgb([199, 226, 252]))
        }
        SecretKind::NetworkAddress => {
            (Rgb([13, 41, 28]), Rgb([46, 158, 107]), Rgb([181, 237, 209]))
        }
        SecretKind::QrCode => (Rgb([59, 24, 17]), Rgb([224, 93, 68]), Rgb([253, 210, 201])),
        SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual => (
            Rgb([36, 35, 31]),
            Rgb([138, 135, 126]),
            Rgb([235, 232, 224]),
        ),
    }
}

fn clamp_box(rect: BBox, max_w: u32, max_h: u32) -> BBox {
    let x = rect.x.min(max_w);
    let y = rect.y.min(max_h);
    let x2 = rect.right().min(max_w);
    let y2 = rect.bottom().min(max_h);
    BBox::new(x, y, x2.saturating_sub(x), y2.saturating_sub(y))
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};
    use proptest::prelude::*;

    use super::{RedactionStyle, encode_clean_png, redact_in_place};
    use crate::detect::{Confidence, Detection, SecretKind};
    use crate::font::draw_text;
    use crate::ocr::BBox;

    fn render_string_in_box(text: &str, box_rect: BBox) -> RgbImage {
        let mut img = RgbImage::from_pixel(260, 80, Rgb([18, 22, 30]));
        // Draw realistic surrounding terminal text outside the target box.
        draw_text(
            &mut img,
            "API_KEY=",
            (8, box_rect.y + 4),
            2,
            Rgb([148, 163, 184]),
            (260, 80),
        );
        // Render the secret inside `box_rect`.
        draw_text(
            &mut img,
            text,
            (box_rect.x + 2, box_rect.y + 4),
            2,
            Rgb([248, 250, 252]),
            (box_rect.right(), box_rect.bottom()),
        );
        img
    }

    #[test]
    fn clean_png_contains_no_metadata_chunks() {
        let img = RgbImage::from_pixel(32, 16, Rgb([10, 20, 30]));
        let bytes = encode_clean_png(&img).expect("clean PNG encodes");
        // PNG signature + verify no EXIF / tEXt / iTXt / zTXt chunk markers appear.
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        for forbidden in [b"eXIf", b"tEXt", b"iTXt", b"zTXt"] {
            assert!(
                !bytes.windows(4).any(|w| w == forbidden),
                "unexpected metadata chunk {forbidden:?} in clean PNG"
            );
        }
    }

    // Required irreversibility property test:
    // Render two arbitrary distinct strings into the same bounding box, redact both
    // across EVERY redaction style, and prove the outputs are indistinguishable (within ε).
    proptest! {
        #[test]
        fn irreversibility_two_different_secrets_produce_identical_redaction(
            s1 in "[A-Za-z0-9_=-]{4,14}",
            s2 in "[A-Za-z0-9_=-]{4,14}",
        ) {
            prop_assume!(s1 != s2);

            let rect = BBox::new(106, 26, 144, 26);
            let detection = Detection {
                kind: SecretKind::ApiKey,
                confidence: Confidence::High,
                rect,
                reason: "property test".into(),
                enabled: true,
            };

            for style in [
                RedactionStyle::Blur,
                RedactionStyle::Pixelate,
                RedactionStyle::Solid,
                RedactionStyle::Label,
            ] {
                let mut img1 = render_string_in_box(&s1, rect);
                let mut img2 = render_string_in_box(&s2, rect);
                // Sanity: inputs actually differ before redaction.
                prop_assert_ne!(&img1, &img2);

                redact_in_place(&mut img1, std::slice::from_ref(&detection), style);
                redact_in_place(&mut img2, std::slice::from_ref(&detection), style);

                let max_channel_diff = img1
                    .as_raw()
                    .iter()
                    .zip(img2.as_raw().iter())
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max()
                    .unwrap_or(0);

                // Strictly zero bits of interior secret pixels leak into the output.
                prop_assert!(
                    max_channel_diff <= 1,
                    "style {style:?} leaked pixel difference {max_channel_diff} for `{s1}` vs `{s2}`"
                );
            }
        }
    }
}
