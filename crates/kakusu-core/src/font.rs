//! Minimal zero-dependency 5×7 bitmap pixel font for rendering crisp `Label` chips
//! and generating synthetic test screenshots without system font dependencies.

use image::{Rgb, RgbImage};

/// Width of a single bitmap glyph in pixels at scale 1 (used by unit test fixture rendering).
#[cfg(test)]
const GLYPH_W: u32 = 5;
/// Horizontal advance between characters at scale 1.
#[cfg(test)]
const CHAR_ADVANCE: u32 = 6;

/// Returns 7 row bitmasks (5 LSBs used, bit 4 = leftmost pixel) for an ASCII character.
#[cfg(test)]
#[allow(clippy::too_many_lines)]
const fn glyph_rows(ch: char) -> [u8; 7] {
    match ch {
        'A' | 'a' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' | 'b' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' | 'c' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' | 'd' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' | 'e' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' | 'f' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' | 'g' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' | 'h' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' | 'i' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' | 'j' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' | 'k' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' | 'l' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' | 'm' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' | 'n' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' | 'o' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' | 'p' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' | 'q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' | 'r' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' | 's' => [0x0E, 0x11, 0x10, 0x0E, 0x01, 0x11, 0x0E],
        'T' | 't' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' | 'u' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' | 'v' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' | 'w' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' | 'x' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' | 'y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' | 'z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        _ => [0x00; 7],
    }
}

/// Draws `text` at `origin = (x, y)` in `color` with integer pixel `scale`, clipped to `clip_max = (max_x, max_y)`.
#[cfg(test)]
pub(crate) fn draw_text(
    img: &mut RgbImage,
    text: &str,
    origin: (u32, u32),
    scale: u32,
    color: Rgb<u8>,
    clip_max: (u32, u32),
) {
    let scale = scale.max(1);
    let (x, y) = origin;
    let (img_w, img_h) = img.dimensions();
    let limit_x = clip_max.0.min(img_w);
    let limit_y = clip_max.1.min(img_h);

    for (idx, ch) in text.chars().enumerate() {
        let gx = x.saturating_add((idx as u32).saturating_mul(CHAR_ADVANCE * scale));
        if gx >= limit_x {
            break;
        }
        let rows = glyph_rows(ch);
        for (ry, &mask) in rows.iter().enumerate() {
            for rx in 0..GLYPH_W {
                if (mask >> (4 - rx)) & 1 == 1 {
                    let base_x = gx.saturating_add(rx * scale);
                    let base_y = y.saturating_add((ry as u32) * scale);
                    for dy in 0..scale {
                        let py = base_y.saturating_add(dy);
                        if py >= limit_y {
                            continue;
                        }
                        for dx in 0..scale {
                            let px = base_x.saturating_add(dx);
                            if px < limit_x {
                                img.put_pixel(px, py, color);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Normalized vector stroke segment `(x0, y0, x1, y1)` in `[0.0..=1.0]` glyph space.
type Seg = (f32, f32, f32, f32);

/// Clean geometric uppercase sans-serif vector strokes for anti-aliased `Label` chips.
/// Covers all characters used in `SecretKind::chip_label()` (`A-Z`, `0-9`, `/`, `-`, space).
#[allow(clippy::too_many_lines)]
fn vector_glyph(ch: char) -> &'static [Seg] {
    match ch.to_ascii_uppercase() {
        'A' => &[
            (0.05, 1.0, 0.50, 0.0),
            (0.50, 0.0, 0.95, 1.0),
            (0.22, 0.66, 0.78, 0.66),
        ],
        'B' => &[
            (0.10, 0.0, 0.10, 1.0),
            (0.10, 0.0, 0.66, 0.0),
            (0.66, 0.0, 0.86, 0.14),
            (0.86, 0.14, 0.86, 0.34),
            (0.86, 0.34, 0.66, 0.48),
            (0.10, 0.48, 0.70, 0.48),
            (0.70, 0.48, 0.92, 0.62),
            (0.92, 0.62, 0.92, 0.85),
            (0.92, 0.85, 0.70, 1.0),
            (0.70, 1.0, 0.10, 1.0),
        ],
        'C' => &[
            (0.90, 0.18, 0.70, 0.0),
            (0.70, 0.0, 0.30, 0.0),
            (0.30, 0.0, 0.10, 0.22),
            (0.10, 0.22, 0.10, 0.78),
            (0.10, 0.78, 0.30, 1.0),
            (0.30, 1.0, 0.70, 1.0),
            (0.70, 1.0, 0.90, 0.82),
        ],
        'D' => &[
            (0.10, 0.0, 0.10, 1.0),
            (0.10, 0.0, 0.62, 0.0),
            (0.62, 0.0, 0.90, 0.24),
            (0.90, 0.24, 0.90, 0.76),
            (0.90, 0.76, 0.62, 1.0),
            (0.62, 1.0, 0.10, 1.0),
        ],
        'E' => &[
            (0.12, 0.0, 0.12, 1.0),
            (0.12, 0.0, 0.88, 0.0),
            (0.12, 0.49, 0.76, 0.49),
            (0.12, 1.0, 0.88, 1.0),
        ],
        'F' => &[
            (0.14, 0.0, 0.14, 1.0),
            (0.14, 0.0, 0.88, 0.0),
            (0.14, 0.49, 0.76, 0.49),
        ],
        'G' => &[
            (0.90, 0.18, 0.70, 0.0),
            (0.70, 0.0, 0.30, 0.0),
            (0.30, 0.0, 0.10, 0.22),
            (0.10, 0.22, 0.10, 0.78),
            (0.10, 0.78, 0.30, 1.0),
            (0.30, 1.0, 0.72, 1.0),
            (0.72, 1.0, 0.90, 0.80),
            (0.90, 0.80, 0.90, 0.54),
            (0.90, 0.54, 0.54, 0.54),
        ],
        'H' => &[
            (0.12, 0.0, 0.12, 1.0),
            (0.88, 0.0, 0.88, 1.0),
            (0.12, 0.49, 0.88, 0.49),
        ],
        'I' => &[
            (0.50, 0.0, 0.50, 1.0),
            (0.24, 0.0, 0.76, 0.0),
            (0.24, 1.0, 0.76, 1.0),
        ],
        'J' => &[
            (0.76, 0.0, 0.76, 0.78),
            (0.76, 0.78, 0.54, 1.0),
            (0.54, 1.0, 0.28, 1.0),
            (0.28, 1.0, 0.12, 0.82),
        ],
        'K' => &[
            (0.12, 0.0, 0.12, 1.0),
            (0.88, 0.0, 0.16, 0.54),
            (0.34, 0.42, 0.90, 1.0),
        ],
        'L' => &[(0.14, 0.0, 0.14, 1.0), (0.14, 1.0, 0.88, 1.0)],
        'M' => &[
            (0.08, 1.0, 0.08, 0.0),
            (0.08, 0.0, 0.50, 0.60),
            (0.50, 0.60, 0.92, 0.0),
            (0.92, 0.0, 0.92, 1.0),
        ],
        'N' => &[
            (0.12, 1.0, 0.12, 0.0),
            (0.12, 0.0, 0.88, 1.0),
            (0.88, 1.0, 0.88, 0.0),
        ],
        'O' => &[
            (0.30, 0.0, 0.70, 0.0),
            (0.70, 0.0, 0.90, 0.22),
            (0.90, 0.22, 0.90, 0.78),
            (0.90, 0.78, 0.70, 1.0),
            (0.70, 1.0, 0.30, 1.0),
            (0.30, 1.0, 0.10, 0.78),
            (0.10, 0.78, 0.10, 0.22),
            (0.10, 0.22, 0.30, 0.0),
        ],
        'P' => &[
            (0.12, 0.0, 0.12, 1.0),
            (0.12, 0.0, 0.68, 0.0),
            (0.68, 0.0, 0.90, 0.16),
            (0.90, 0.16, 0.90, 0.38),
            (0.90, 0.38, 0.68, 0.54),
            (0.68, 0.54, 0.12, 0.54),
        ],
        'Q' => &[
            (0.30, 0.0, 0.70, 0.0),
            (0.70, 0.0, 0.90, 0.22),
            (0.90, 0.22, 0.90, 0.74),
            (0.90, 0.74, 0.70, 0.96),
            (0.70, 0.96, 0.30, 0.96),
            (0.30, 0.96, 0.10, 0.74),
            (0.10, 0.74, 0.10, 0.22),
            (0.10, 0.22, 0.30, 0.0),
            (0.60, 0.74, 0.94, 1.02),
        ],
        'R' => &[
            (0.12, 0.0, 0.12, 1.0),
            (0.12, 0.0, 0.68, 0.0),
            (0.68, 0.0, 0.88, 0.16),
            (0.88, 0.16, 0.88, 0.36),
            (0.88, 0.36, 0.68, 0.52),
            (0.68, 0.52, 0.12, 0.52),
            (0.56, 0.52, 0.90, 1.0),
        ],
        'S' => &[
            (0.86, 0.16, 0.68, 0.0),
            (0.68, 0.0, 0.30, 0.0),
            (0.30, 0.0, 0.12, 0.16),
            (0.12, 0.16, 0.12, 0.34),
            (0.12, 0.34, 0.30, 0.47),
            (0.30, 0.47, 0.70, 0.53),
            (0.70, 0.53, 0.88, 0.66),
            (0.88, 0.66, 0.88, 0.84),
            (0.88, 0.84, 0.70, 1.0),
            (0.70, 1.0, 0.30, 1.0),
            (0.30, 1.0, 0.12, 0.84),
        ],
        'T' => &[(0.06, 0.0, 0.94, 0.0), (0.50, 0.0, 0.50, 1.0)],
        'U' => &[
            (0.12, 0.0, 0.12, 0.76),
            (0.12, 0.76, 0.32, 1.0),
            (0.32, 1.0, 0.68, 1.0),
            (0.68, 1.0, 0.88, 0.76),
            (0.88, 0.76, 0.88, 0.0),
        ],
        'V' => &[(0.08, 0.0, 0.50, 1.0), (0.50, 1.0, 0.92, 0.0)],
        'W' => &[
            (0.06, 0.0, 0.26, 1.0),
            (0.26, 1.0, 0.50, 0.36),
            (0.50, 0.36, 0.74, 1.0),
            (0.74, 1.0, 0.94, 0.0),
        ],
        'X' => &[(0.10, 0.0, 0.90, 1.0), (0.90, 0.0, 0.10, 1.0)],
        'Y' => &[
            (0.08, 0.0, 0.50, 0.50),
            (0.92, 0.0, 0.50, 0.50),
            (0.50, 0.50, 0.50, 1.0),
        ],
        'Z' => &[
            (0.10, 0.0, 0.90, 0.0),
            (0.90, 0.0, 0.10, 1.0),
            (0.10, 1.0, 0.90, 1.0),
        ],
        '/' => &[(0.76, 0.0, 0.24, 1.0)],
        '-' => &[(0.18, 0.50, 0.82, 0.50)],
        _ => &[],
    }
}

/// Proportional advance width factor relative to `glyph_h` for clean editorial kerning.
fn glyph_advance_factor(ch: char) -> f32 {
    match ch.to_ascii_uppercase() {
        ' ' => 0.44,
        'I' => 0.52,
        'M' | 'W' => 0.88,
        '/' => 0.58,
        _ => 0.74,
    }
}

/// Measures the rendered pixel width of `text` at floating-point cap height `glyph_h`.
pub(crate) fn measure_label_width(text: &str, glyph_h: f32) -> f32 {
    let spacing = glyph_h * 0.16;
    let mut width = 0.0_f32;
    for (idx, ch) in text.chars().enumerate() {
        if idx > 0 {
            width += spacing;
        }
        width += glyph_h * glyph_advance_factor(ch);
    }
    width
}

/// Renders smooth, anti-aliased vector-stroke uppercase typography centered at `(origin_x, origin_y)`
/// with cap height `glyph_h`, alpha-blended onto `img` inside `clip`.
pub(crate) fn draw_label_text_aa(
    img: &mut RgbImage,
    text: &str,
    origin: (f32, f32),
    glyph_h: f32,
    color: Rgb<u8>,
    clip: (u32, u32, u32, u32),
) {
    let (img_w, img_h) = img.dimensions();
    let left_bound = clip.0.min(img_w);
    let top_bound = clip.1.min(img_h);
    let right_bound = clip.2.min(img_w);
    let bottom_bound = clip.3.min(img_h);
    if left_bound >= right_bound || top_bound >= bottom_bound || glyph_h < 5.0 {
        return;
    }

    let stroke_r = (glyph_h * 0.095).clamp(0.55, 2.4);
    let max_d = stroke_r + 0.55;
    let max_d_sq = max_d * max_d;
    let aa_pad = stroke_r + 1.25;
    let spacing = glyph_h * 0.16;
    let mut cursor_x = origin.0;
    let origin_y = origin.1;
    let mut prepared: Vec<(f32, f32, f32, f32, f32)> = Vec::with_capacity(12);

    for ch in text.chars() {
        let gw = glyph_h * glyph_advance_factor(ch);
        let segs = vector_glyph(ch);
        if !segs.is_empty() {
            prepared.clear();
            for &(ax, ay, bx, by) in segs {
                let x0 = cursor_x + ax * gw;
                let y0 = origin_y + ay * glyph_h;
                let bax = (bx - ax) * gw;
                let bay = (by - ay) * glyph_h;
                let inv_denom = 1.0 / (bax * bax + bay * bay).max(1e-6);
                prepared.push((x0, y0, bax, bay, inv_denom));
            }
            let min_x =
                ((cursor_x - aa_pad).floor().max(left_bound as f32) as u32).min(right_bound);
            let min_y =
                ((origin_y - aa_pad).floor().max(top_bound as f32) as u32).min(bottom_bound);
            let max_x = ((cursor_x + gw + aa_pad).ceil().max(0.0) as u32).min(right_bound);
            let max_y = ((origin_y + glyph_h + aa_pad).ceil().max(0.0) as u32).min(bottom_bound);

            for py in min_y..max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..max_x {
                    let fx = px as f32 + 0.5;
                    let mut min_d_sq = f32::INFINITY;
                    for &(ax, ay, bax, bay, inv_denom) in &prepared {
                        let pax = fx - ax;
                        let pay = fy - ay;
                        let h = ((pax * bax + pay * bay) * inv_denom).clamp(0.0, 1.0);
                        let dx = pax - bax * h;
                        let dy = pay - bay * h;
                        let d_sq = dx * dx + dy * dy;
                        if d_sq < min_d_sq {
                            min_d_sq = d_sq;
                        }
                    }
                    if min_d_sq < max_d_sq {
                        let cov = (max_d - min_d_sq.sqrt()).clamp(0.0, 1.0);
                        if cov > 0.01 {
                            let dst = img.get_pixel(px, py).0;
                            let out = Rgb([
                                lerp_u8(dst[0], color.0[0], cov),
                                lerp_u8(dst[1], color.0[1], cov),
                                lerp_u8(dst[2], color.0[2], cov),
                            ]);
                            img.put_pixel(px, py, out);
                        }
                    }
                }
            }
        }
        cursor_x += gw + spacing;
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}
