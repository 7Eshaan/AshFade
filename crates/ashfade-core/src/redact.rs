//! Irreversible pixel redaction styles and metadata-free PNG encoding.
//!
//! Plain Gaussian blur and small-cell pixelation can often be reversed via
//! deconvolution or Depix-style dictionary attacks because original glyph geometry
//! leaks into the blurred/averaged output.
//!
//! **AshFade destroys the original pixels before rendering any visual effect:**
//! every style synthesizes the replacement region strictly from the *surrounding
//! context ring*, excluding every enabled box before reading pixels. For fixed
//! boxes and classifications, changing any pixels inside their union cannot
//! influence the output. Detection coverage is a separate concern.

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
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

    // All writes stay inside this union. Excluding it from every read also
    // makes previously drawn pills invisible to later palettes, without a copy.
    let regions: Vec<_> = detections
        .iter()
        .filter(|d| d.enabled)
        .map(|d| (clamp_box(d.rect, img_w, img_h), d.kind))
        .filter(|(r, _)| r.width > 0 && r.height > 0)
        .collect();
    let mut neighbors = Vec::new();
    let mut blur_scratch = BlurScratch::default();
    for &(rect, kind) in &regions {
        let outer = rect.padded(RING, img_w, img_h);
        neighbors.clear();
        neighbors.extend(regions.iter().filter_map(|&(r, _)| {
            (r != rect
                && r.x < outer.right()
                && outer.x < r.right()
                && r.y < outer.bottom()
                && outer.y < r.bottom())
            .then_some(r)
        }));
        let palette = sample_border_palette(image, rect, &neighbors);
        match style {
            RedactionStyle::Blur => {
                apply_irreversible_blur(palette, image, rect, &mut blur_scratch);
            }
            RedactionStyle::Pixelate => apply_irreversible_pixelate(palette, image, rect),
            RedactionStyle::Solid => apply_solid(palette, image, rect),
            RedactionStyle::Label => apply_label(palette, image, rect, kind),
        }
    }
}

/// Encodes `image` as a fresh RGB PNG with **zero metadata** (no EXIF, no tEXt/iTXt chunks).
pub fn encode_clean_png(image: &RgbImage) -> Result<Vec<u8>, RedactError> {
    let est_cap = ((image.width() as usize).saturating_mul(image.height() as usize) / 2).max(4096);
    let mut buf = Vec::with_capacity(est_cap);
    let encoder = PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, FilterType::Sub);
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

const RING: u32 = 3;

fn sample_border_palette(src: &RgbImage, rect: BBox, neighbors: &[BBox]) -> BorderPalette {
    let (img_w, img_h) = src.dimensions();
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right().min(img_w);
    let y1 = rect.bottom().min(img_h);

    let top = average_region(src, neighbors, x0, y0.saturating_sub(RING), x1, y0);
    let bottom = average_region(
        src,
        neighbors,
        x0,
        y1,
        x1,
        y1.saturating_add(RING).min(img_h),
    );
    let left = average_region(src, neighbors, x0.saturating_sub(RING), y0, x0, y1);
    let right = average_region(
        src,
        neighbors,
        x1,
        y0,
        x1.saturating_add(RING).min(img_w),
        y1,
    );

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
        // No safe pixels on any side. Use neutral slate.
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

fn average_region(
    src: &RgbImage,
    neighbors: &[BBox],
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> Option<[f32; 3]> {
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            if neighbors
                .iter()
                .any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            {
                continue;
            }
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

#[derive(Default)]
struct BlurScratch {
    buf: Vec<[f32; 3]>,
    rows: Vec<[f32; 3]>,
    sums: Vec<[f32; 3]>,
    trig_x: Vec<[f32; 4]>,
}

/// Synthesizes a frosted, context-blended replacement strictly from outside border pixels,
/// then applies a 2-pass separable box blur for visual polish. Zero interior pixels are read.
fn apply_irreversible_blur(
    palette: BorderPalette,
    dst: &mut RgbImage,
    rect: BBox,
    scratch: &mut BlurScratch,
) {
    let w = rect.width as usize;
    let h = rect.height as usize;

    // Subtle frosted contrast shift so the user can clearly see where redaction happened.
    let luma = 0.299 * palette.mean[0] + 0.587 * palette.mean[1] + 0.114 * palette.mean[2];
    let frost_shift: f32 = if luma < 128.0 { 22.0 } else { -22.0 };

    // 1. Synthesize coarse frosted base strictly from border palette + deterministic wave.
    // Precompute O(W) trig tables and use angle-addition per row to avoid O(W*H) trig calls.
    scratch.buf.resize(w * h, [0.0; 3]);
    scratch.trig_x.clear();
    scratch.trig_x.reserve(w);
    for lx in 0..w {
        let xf = lx as f32;
        let (s1, c1) = (xf * 0.28).sin_cos();
        let (s2, c2) = (xf * 0.11).sin_cos();
        scratch.trig_x.push([s1, c1, s2, c2]);
    }
    let wf = (w.saturating_sub(1)).max(1) as f32;
    let hf = (h.saturating_sub(1)).max(1) as f32;

    for ly in 0..h {
        let yf = ly as f32;
        let v = yf / hf;
        // Soft vertical feathering at top/bottom 15% edges for a natural frosted blur look.
        let edge_v = (v.min(1.0 - v) * 5.0).clamp(0.0, 1.0);
        let (sy1, cy1) = (yf * 0.17).sin_cos();
        let (sy2, cy2) = (yf * 0.23).sin_cos();
        let row_out = &mut scratch.buf[ly * w..(ly + 1) * w];
        for (lx, out_pix) in row_out.iter_mut().enumerate() {
            let u = lx as f32 / wf;
            let edge_u = (u.min(1.0 - u) * 8.0).clamp(0.0, 1.0);
            let mask = edge_u * edge_v;

            let base = bilinear_border_color(&palette, u, v);
            let [sx1, cx1, sx2, cx2] = scratch.trig_x[lx];
            let sin_term = sx1 * cy1 + cx1 * sy1;
            let cos_term = cx2 * cy2 + sx2 * sy2;
            let wave = sin_term * cos_term * 8.0;

            for c in 0..3 {
                out_pix[c] = (base[c] + (frost_shift + wave) * mask).clamp(0.0, 255.0);
            }
        }
    }

    // 2. Apply cosmetic separable box blur (two passes approximate a smooth Gaussian).
    let radius = (rect.height / 4).clamp(2, 8) as usize;
    scratch.rows.resize(w * h.min(2 * radius + 1), [0.0; 3]);
    scratch.sums.resize(w, [0.0; 3]);
    for _ in 0..2 {
        box_blur(
            &mut scratch.buf,
            w,
            h,
            radius,
            &mut scratch.rows,
            &mut scratch.sums,
        );
    }

    // 3. Composite frosted pill with anti-aliased rounded corners against border-only background.
    // Zero interior pixels are ever read — corners seamlessly blend into `bilinear_border_color`.
    let cx = (w as f32) * 0.5;
    let cy = (h as f32) * 0.5;
    let half_w = (cx - 0.5).max(0.5);
    let half_h = (cy - 0.5).max(0.5);
    let corner_r = (half_w.min(half_h) * 0.45).min(6.0);
    let rim_shift: f32 = if luma < 128.0 { 16.0 } else { -16.0 };

    // Beyond the rim the pill is opaque. Only the two edge rows
    // and the rounded ends need an SDF and background blend.
    let margin = (corner_r + 2.0).ceil() as usize;
    for ly in 0..h {
        let ny = ly as f32 / hf;
        let fy = ly as f32 + 0.5;
        let interior = ly >= 2 && ly + 2 < h && 2 * margin < w;
        let start = (rect.y as usize + ly) * dst.width() as usize + rect.x as usize;
        let row = &mut dst.as_mut().as_chunks_mut::<3>().0[start..start + w];
        let pixels = &scratch.buf[ly * w..(ly + 1) * w];
        if interior {
            for (out, pix) in row[margin..w - margin].iter_mut().zip(&pixels[margin..]) {
                *out = pix.map(|v| v.round() as u8);
            }
        }
        let ends = if interior {
            [0..margin, w - margin..w]
        } else {
            [0..w, 0..0]
        };
        for lx in ends.into_iter().flatten() {
            let nx = lx as f32 / wf;
            let fx = lx as f32 + 0.5;
            let sdf = sd_rounded_box(fx, fy, cx, cy, half_w, half_h, corner_r);
            let pill_cov = (0.6 - sdf).clamp(0.0, 1.0);
            let rim_cov = (1.15 - sdf.abs()).clamp(0.0, 1.0) * pill_cov * 0.45;

            let bg = bilinear_border_color(&palette, nx, ny);
            let pix = pixels[lx];
            let red = (bg[0] + (pix[0] - bg[0]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let green = (bg[1] + (pix[1] - bg[1]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let blue = (bg[2] + (pix[2] - bg[2]) * pill_cov + rim_shift * rim_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            row[lx] = [red, green, blue];
        }
    }
}

// Keep only the horizontally filtered rows in the vertical window. Each
// input row is consumed before its output overwrites it, including at edges.
fn box_blur(
    buf: &mut [[f32; 3]],
    w: usize,
    h: usize,
    radius: usize,
    rows: &mut [[f32; 3]],
    sums: &mut [[f32; 3]],
) {
    sums.fill([0.; 3]);
    let capacity = rows.len();
    let slot = |y: usize| (y * w) % capacity;
    for y in 0..h {
        if y > radius {
            let start = slot(y - radius - 1);
            for (sum, old) in sums.iter_mut().zip(&rows[start..]) {
                for c in 0..3 {
                    sum[c] -= old[c];
                }
            }
        }
        let bottom = (y + radius + 1).min(h);
        for incoming in (if y == 0 { 0 } else { y + radius })..bottom {
            let src = &buf[incoming * w..(incoming + 1) * w];
            let start = slot(incoming);
            let row = &mut rows[start..start + w];
            let mut acc = [0.0f32; 3];
            for p in src.iter().take(radius) {
                for c in 0..3 {
                    acc[c] += p[c];
                }
            }
            for x in 0..w {
                let inv = 1.0 / ((x + radius + 1).min(w) - x.saturating_sub(radius)) as f32;
                for c in 0..3 {
                    if x > radius {
                        acc[c] -= src[x - radius - 1][c];
                    }
                    if x + radius < w {
                        acc[c] += src[x + radius][c];
                    }
                    let v = acc[c] * inv;
                    row[x][c] = v;
                    sums[x][c] += v;
                }
            }
        }
        let inv = 1.0 / (bottom - y.saturating_sub(radius)) as f32;
        for (pixel, sum) in buf[y * w..].iter_mut().zip(sums.iter()) {
            *pixel = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
        }
    }
}

/// Synthesizes large coarse mosaic cells strictly from surrounding border context.
fn apply_irreversible_pixelate(palette: BorderPalette, dst: &mut RgbImage, rect: BBox) {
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
fn apply_solid(palette: BorderPalette, dst: &mut RgbImage, rect: BBox) {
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
fn apply_label(palette: BorderPalette, dst: &mut RgbImage, rect: BBox, kind: SecretKind) {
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

/// Signed distance to a centered rounded rectangle (avoids `sqrt` for all non-corner pixels).
#[inline]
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
    let out = if qx > 0.0 && qy > 0.0 {
        qx.hypot(qy)
    } else {
        qx.max(qy).max(0.0)
    };
    out + qx.max(qy).min(0.0) - radius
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
    let radius = (half_w.min(half_h) * 0.52).min(7.0);
    // Pixels deeper than `interior_margin` from every edge have `outer_cov == inner_cov == 1.0`.
    let interior_margin = (radius + 2.5).ceil() as u32;
    let inner_left = interior_margin.min(width);
    let inner_right = width.saturating_sub(interior_margin);
    // Away from the rounded ends the signed distance is simply the
    // negative distance to the nearest straight edge. At 2 px both
    // coverages have saturated, even on rows inside the corner radius.
    let inner_top = 2;
    let inner_bottom = height.saturating_sub(2);

    for ly in 0..height {
        let ny = ly as f32 / hf;
        let fy = ly as f32 + 0.5;
        // Subtle vertical architectural sheen (+7 at top edge fading to 0 at bottom)
        let sheen = (1.0 - ny) * 7.0;
        let interior_rgb = Rgb([
            (f32::from(fill.0[0]) + sheen).round().clamp(0.0, 255.0) as u8,
            (f32::from(fill.0[1]) + sheen).round().clamp(0.0, 255.0) as u8,
            (f32::from(fill.0[2]) + sheen).round().clamp(0.0, 255.0) as u8,
        ]);
        let paint_edge = |img: &mut RgbImage, lx: u32| {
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
            img.put_pixel(rect.x + lx, rect.y + ly, Rgb(rgb));
        };

        if ly >= inner_top && ly < inner_bottom && inner_left < inner_right {
            for lx in 0..inner_left {
                paint_edge(dst, lx);
            }
            let row = (rect.y + ly) as usize * dst.width() as usize + rect.x as usize;
            dst.as_mut().as_chunks_mut::<3>().0
                [row + inner_left as usize..row + inner_right as usize]
                .fill(interior_rgb.0);
            for lx in inner_right..width {
                paint_edge(dst, lx);
            }
        } else {
            for lx in 0..width {
                paint_edge(dst, lx);
            }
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

    #[test]
    fn rolling_blur_matches_clipped_reference_windows() {
        for (w, h, r) in [
            (1usize, 1usize, 2usize),
            (2, 18, 8),
            (17, 3, 2),
            (32, 41, 7),
        ] {
            let src: Vec<_> = (0..w * h)
                .map(|i| [(i % 251) as f32, 13., (i % 79) as f32])
                .collect();
            let mut actual = src.clone();
            super::box_blur(
                &mut actual,
                w,
                h,
                r,
                &mut vec![[0.; 3]; w * h.min(2 * r + 1)],
                &mut vec![[0.; 3]; w],
            );
            for y in 0..h {
                for x in 0..w {
                    let mut expected = [0.; 3];
                    let mut n = 0.;
                    for j in y.saturating_sub(r)..(y + r + 1).min(h) {
                        for i in x.saturating_sub(r)..(x + r + 1).min(w) {
                            for c in 0..3 {
                                expected[c] += src[j * w + i][c];
                            }
                            n += 1.;
                        }
                    }
                    for c in 0..3 {
                        assert!((expected[c] / n - actual[y * w + x][c]).abs() < 0.001);
                    }
                }
            }
        }
    }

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

    const STYLES: [RedactionStyle; 4] = [
        RedactionStyle::Blur,
        RedactionStyle::Pixelate,
        RedactionStyle::Solid,
        RedactionStyle::Label,
    ];

    fn detection(rect: BBox, kind: SecretKind) -> Detection {
        Detection {
            rect,
            kind,
            enabled: true,
            confidence: Confidence::High,
            reason: String::new(),
        }
    }

    // Parse chunk boundaries. Searching the compressed bytes for strings can
    // mistake part of a pixel stream for metadata or miss a new ancillary chunk.
    fn assert_clean_png(bytes: &[u8], image: &RgbImage) {
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let mut rest = &bytes[8..];
        let mut chunks = Vec::new();
        while !rest.is_empty() {
            let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            chunks.push(&rest[4..8]);
            rest = &rest[12 + length..]; // length, type, data, CRC
        }
        let [header, data @ .., end] = chunks.as_slice() else {
            panic!("incomplete PNG")
        };
        assert_eq!(*header, b"IHDR");
        assert!(!data.is_empty() && data.iter().all(|chunk| *chunk == b"IDAT"));
        assert_eq!(*end, b"IEND");
        let decoded = image::load_from_memory(bytes).unwrap();
        assert_eq!(decoded.color(), image::ColorType::Rgb8);
        assert_eq!(&decoded.into_rgb8(), image);
    }

    #[test]
    fn clean_png_contains_no_metadata_chunks() {
        let area = BBox::new(106, 26, 144, 26);
        for style in STYLES {
            let mut image = render_string_in_box("fake_test", area);
            redact_in_place(&mut image, &[detection(area, SecretKind::ApiKey)], style);
            assert_clean_png(&encode_clean_png(&image).unwrap(), &image);
        }
    }

    fn assert_union_independent(boxes: &[Detection], seed: u8) {
        let a = RgbImage::from_fn(64, 40, |x, y| Rgb([x as u8, seed, y as u8]));
        let mut b = a.clone();
        let covered = |x, y| {
            boxes.iter().any(|d| {
                let r = d.rect;
                d.enabled && r.x <= x && x < r.right() && r.y <= y && y < r.bottom()
            })
        };
        for (x, y, pixel) in b.enumerate_pixels_mut() {
            if covered(x, y) {
                *pixel = Rgb([255 - x as u8, !seed, 255 - y as u8]);
            }
        }
        for style in STYLES {
            let (mut first, mut second) = (a.clone(), b.clone());
            redact_in_place(&mut first, boxes, style);
            redact_in_place(&mut second, boxes, style);
            assert!(
                first == second,
                "interior affected {style:?} with {boxes:?}"
            );
            for (x, y, pixel) in first.enumerate_pixels() {
                if !covered(x, y) {
                    assert_eq!(pixel, a.get_pixel(x, y));
                }
            }
        }
    }

    #[test]
    fn adjacent_nested_overlapping_and_edge_boxes_exclude_every_enabled_region() {
        let mut boxes = vec![
            detection(BBox::new(0, 0, 24, 28), SecretKind::Manual),
            detection(BBox::new(24, 0, 25, 22), SecretKind::QrCode),
            detection(BBox::new(4, 5, 16, 17), SecretKind::Email),
            detection(BBox::new(20, 12, 26, 28), SecretKind::ApiKey),
            detection(BBox::new(51, 2, u32::MAX, u32::MAX), SecretKind::Token),
        ];
        assert_union_independent(&boxes, 100);
        boxes.reverse();
        assert_union_independent(&boxes, 123);
        boxes.push(detection(BBox::new(0, 0, 64, 40), SecretKind::Manual));
        assert_union_independent(&boxes, 0);
    }

    #[test]
    fn surrounded_box_uses_neutral_palette_and_disabled_neighbors_are_ignored() {
        let r = BBox::new(16, 0, 32, 40);
        let mut boxes = vec![
            detection(r, SecretKind::Manual),
            detection(BBox::new(0, 0, 16, 40), SecretKind::QrCode),
            detection(BBox::new(48, 0, 16, 40), SecretKind::Token),
        ];
        let image = RgbImage::from_pixel(64, 40, Rgb([255, 255, 255]));
        let mut output = image.clone();
        redact_in_place(&mut output, &boxes, RedactionStyle::Solid);
        assert_eq!(*output.get_pixel(16, 0), Rgb([28, 32, 40]));
        boxes[1].enabled = false;
        boxes[2].enabled = false;
        let mut output = image.clone();
        let mut single = image;
        redact_in_place(&mut output, &boxes, RedactionStyle::Blur);
        redact_in_place(&mut single, &boxes[..1], RedactionStyle::Blur);
        assert_eq!(output, single);
    }

    proptest! {
        #[test]
        fn changing_pixels_across_random_unions_preserves_the_output(
            rects in prop::collection::vec((0..65u32,0..41u32,0..40u32,0..32u32,any::<bool>()), 1..8),
            seed in any::<u8>(),
        ) {
            let mut boxes = vec![detection(BBox::new(12, 10, 32, 20), SecretKind::ApiKey)];
            for (x,y,w,h,enabled) in rects {
                let mut d = detection(BBox::new(x,y,w,h), SecretKind::Manual);
                d.enabled = enabled;
                boxes.push(d);
            }
            assert_union_independent(&boxes, seed);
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
