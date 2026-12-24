//! Offline OCR backends implementing [`ashfade_core::OcrBackend`].
//!
//! The default [`OcrsBackend`] uses pure-Rust [`ocrs`] + [`rten`] with models
//! embedded at compile time (`include_bytes!`) — zero runtime downloads and zero
//! native C/ONNX runtime libraries.

mod retry;
#[cfg(all(feature = "embedded-models", any(target_os = "macos", test)))]
mod short_credentials;
mod url;

use ashfade_core::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};
use image::RgbImage;
use image::imageops::FilterType;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;

#[cfg(target_os = "macos")]
mod apple_vision;

#[cfg(target_os = "macos")]
pub use apple_vision::AppleVisionBackend;

#[cfg(feature = "embedded-models")]
const DETECTION_MODEL_BYTES: &[u8] = include_bytes!("../../../models/text-detection.onnx");

#[cfg(feature = "embedded-models")]
const RECOGNITION_MODEL_BYTES: &[u8] = include_bytes!("../../../models/text-recognition.onnx");

/// Large, mostly blank captures shrink foreground text when the engine resizes
/// the entire frame. Drop only uniform outer margins and restore every coordinate.
/// The original image is still used for QR scanning, preview and export.
fn recognize_content(
    image: &RgbImage,
    recognize: impl FnOnce(&RgbImage) -> Result<OcrOutput, OcrError>,
) -> Result<OcrOutput, OcrError> {
    let recognize = |frame: &RgbImage| {
        let enhanced = retry::stretch(frame);
        recognize(enhanced.as_ref().unwrap_or(frame))
    };
    let Some(area) = foreground_bounds(image) else {
        return recognize(image);
    };
    let crop = image::imageops::crop_imm(image, area.x, area.y, area.width, area.height).to_image();
    let mut result = recognize(&crop)?;
    let translate = |r: &mut BBox| {
        r.x += area.x;
        r.y += area.y;
    };
    for line in &mut result.lines {
        translate(&mut line.bbox);
        for word in &mut line.words {
            translate(&mut word.bbox);
            for glyph in &mut word.char_boxes {
                translate(glyph);
            }
        }
    }
    Ok(result)
}

fn foreground_bounds(image: &RgbImage) -> Option<BBox> {
    let (w, h) = image.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels <= 2_500_000 {
        return None;
    }
    let bg = image.get_pixel(0, 0);
    if [(w - 1, 0), (0, h - 1), (w - 1, h - 1)]
        .iter()
        .any(|&(x, y)| image.get_pixel(x, y) != bg)
    {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    let max_area = pixels / 2;
    for (y, row) in image
        .as_raw()
        .as_chunks::<3>()
        .0
        .chunks_exact(w as usize)
        .enumerate()
    {
        if let Some(x) = row.iter().position(|p| *p != bg.0) {
            left = left.min(x as u32);
            top = top.min(y as u32);
            right = right.max(row.iter().rposition(|p| *p != bg.0)? as u32 + 1);
            bottom = y as u32 + 1;
            if u64::from(right - left) * u64::from(bottom - top) > max_area {
                return None;
            }
        }
    }
    if left >= right || top >= bottom {
        return None;
    }
    let mut area = BBox::new(left, top, right - left, bottom - top);
    // A panel has ink in all four corners. Bare text needs background
    // around its outermost strokes to avoid cutting through glyphs.
    if [
        (left, top),
        (left, bottom - 1),
        (right - 1, top),
        (right - 1, bottom - 1),
    ]
    .iter()
    .any(|&(x, y)| image.get_pixel(x, y) == bg)
    {
        area = area.padded(12, w, h);
    }
    if area.width < 64 || area.height < 32 {
        return None;
    }
    (u64::from(area.width) * u64::from(area.height) <= pixels / 2).then_some(area)
}

/// Pure-Rust offline OCR backend powered by `ocrs` + `rten`.
pub struct OcrsBackend {
    engine: OcrEngine,
    /// Automatically upscale small images / small monospace text for higher recall.
    adaptive_upscale: bool,
}

impl OcrsBackend {
    /// Constructs an [`OcrsBackend`] from the compile-time embedded ONNX models.
    ///
    /// No disk or network access is performed.
    #[cfg(feature = "embedded-models")]
    pub fn from_embedded() -> Result<Self, OcrError> {
        Self::from_model_bytes(DETECTION_MODEL_BYTES, RECOGNITION_MODEL_BYTES)
    }

    /// Constructs an [`OcrsBackend`] from raw ONNX model byte slices.
    pub fn from_model_bytes(
        detection_model: &'static [u8],
        recognition_model: &'static [u8],
    ) -> Result<Self, OcrError> {
        let det = Model::load_static_slice(detection_model)
            .map_err(|err| OcrError::Backend(format!("loading detection model: {err}")))?;
        let rec = Model::load_static_slice(recognition_model)
            .map_err(|err| OcrError::Backend(format!("loading recognition model: {err}")))?;

        Self::from_models(det, rec)
    }

    /// Constructs an [`OcrsBackend`] from owned ONNX model buffers without requiring
    /// `'static` byte slices.
    pub fn from_owned_model_bytes(
        detection_model: Vec<u8>,
        recognition_model: Vec<u8>,
    ) -> Result<Self, OcrError> {
        let det = Model::load(detection_model)
            .map_err(|err| OcrError::Backend(format!("loading detection model: {err}")))?;
        let rec = Model::load(recognition_model)
            .map_err(|err| OcrError::Backend(format!("loading recognition model: {err}")))?;

        Self::from_models(det, rec)
    }

    fn from_models(det: Model, rec: Model) -> Result<Self, OcrError> {
        let params = OcrEngineParams {
            detection_model: Some(det),
            recognition_model: Some(rec),
            ..Default::default()
        };
        let engine = OcrEngine::new(params)
            .map_err(|err| OcrError::Backend(format!("initializing ocrs engine: {err}")))?;

        Ok(Self {
            engine,
            adaptive_upscale: true,
        })
    }

    /// Enables or disables automatic 2x upscaling for small screenshots / tiny text.
    #[must_use]
    pub const fn with_adaptive_upscale(mut self, enabled: bool) -> Self {
        self.adaptive_upscale = enabled;
        self
    }

    fn recognize_preprocessed(
        &self,
        image: &RgbImage,
        scale: u32,
        invert_dark: bool,
    ) -> Result<OcrOutput, OcrError> {
        let (orig_w, orig_h) = image.dimensions();
        if orig_w == 0 || orig_h == 0 {
            return Ok(OcrOutput::default());
        }

        let work = if scale > 1 {
            let mut resized = image::imageops::resize(
                image,
                orig_w.saturating_mul(scale),
                orig_h.saturating_mul(scale),
                FilterType::CatmullRom,
            );
            if invert_dark {
                for channel in resized.as_mut() {
                    *channel = 255 - *channel;
                }
            }
            std::borrow::Cow::Owned(resized)
        } else if invert_dark {
            // Single-pass inversion into a fresh buffer avoids clone + mutate double memory pass.
            let inverted: Vec<u8> = image.as_raw().iter().map(|&c| 255 - c).collect();
            let buf = RgbImage::from_raw(orig_w, orig_h, inverted)
                .ok_or_else(|| OcrError::Backend("failed to invert image buffer".into()))?;
            std::borrow::Cow::Owned(buf)
        } else {
            std::borrow::Cow::Borrowed(image)
        };

        let img_source = ImageSource::from_bytes(work.as_raw(), work.dimensions())
            .map_err(|err| OcrError::Backend(format!("creating OCR image source: {err}")))?;
        let ocr_input = self
            .engine
            .prepare_input(img_source)
            .map_err(|err| OcrError::Backend(format!("preparing OCR input: {err}")))?;

        let word_rects = self
            .engine
            .detect_words(&ocr_input)
            .map_err(|err| OcrError::Backend(format!("detecting words: {err}")))?;
        let line_rects = self.engine.find_text_lines(&ocr_input, &word_rects);
        let line_texts = self
            .engine
            .recognize_text(&ocr_input, &line_rects)
            .map_err(|err| OcrError::Backend(format!("recognizing text: {err}")))?;

        let mut lines = Vec::new();
        for text_line in line_texts.into_iter().flatten() {
            if let Some(line) = convert_text_line(&text_line, scale, orig_w, orig_h) {
                lines.push(line);
            }
        }

        // Merge fragmented lines that `ocrs.find_text_lines` split along the same visual row
        // (e.g., `Authorization:` + `Bearer` + `<token>`), rejoin tight/underscore-split tokens,
        // and then repair assignments (`KEY-val`, `KEY:"val"`) on the rejoined words.
        let mut lines = merge_colinear_lines(lines);
        for line in &mut lines {
            let mut rejoined = rejoin_tight_words(std::mem::take(&mut line.words), &work, scale);
            for word in &mut rejoined {
                repair_assignment(word, &work, scale);
            }
            if let Some(bbox) = rejoined.iter().map(|w| w.bbox).reduce(BBox::union) {
                line.bbox = bbox;
            }
            line.words = rejoined;
        }

        // Keep reading order deterministic (top-to-bottom, then left-to-right).
        lines.sort_by_key(|line| (line.bbox.y, line.bbox.x));

        tracing::debug!(line_count = lines.len(), "OCR complete");
        Ok(OcrOutput { lines })
    }
}

impl OcrBackend for OcrsBackend {
    fn name(&self) -> &'static str {
        "ocrs-0.14"
    }

    fn recognize(&self, image: &RgbImage) -> Result<OcrOutput, OcrError> {
        recognize_content(image, |content| {
            let mut result = self.recognize_frame(content)?;
            if self.adaptive_upscale {
                self.retry_uncertain(content, &mut result);
                self.retry_url_punctuation(content, &mut result);
            }
            Ok(result)
        })
    }
}

impl OcrsBackend {
    fn recognize_frame(&self, image: &RgbImage) -> Result<OcrOutput, OcrError> {
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 {
            return Ok(OcrOutput::default());
        }

        let is_dark = is_dark_mode_image(image);
        let small_image = w <= 720 && h <= 540;

        if self.adaptive_upscale && small_image {
            tracing::debug!(w, h, is_dark, "running 2x upscaled OCR pass");
            return self.recognize_preprocessed(image, 2, is_dark);
        }

        let first_pass = self.recognize_preprocessed(image, 1, is_dark)?;
        if !self.adaptive_upscale {
            return Ok(first_pass);
        }

        let pixel_count = u64::from(w) * u64::from(h);
        if pixel_count <= 2_500_000 && should_retry_upscaled(&first_pass) {
            tracing::debug!(
                w,
                h,
                is_dark,
                lines = first_pass.lines.len(),
                "small text or uncertain glyphs detected; retrying with 2x upscale"
            );
            let upscaled = self.recognize_preprocessed(image, 2, is_dark)?;
            if is_better_ocr_pass(&upscaled, &first_pass) {
                return Ok(upscaled);
            }
        }

        Ok(first_pass)
    }
}

fn convert_text_line(
    text_line: &ocrs::TextLine,
    scale: u32,
    orig_w: u32,
    orig_h: u32,
) -> Option<TextLine> {
    let mut raw_words = Vec::new();
    for word in text_line.words() {
        let text = word.to_string();
        if text.is_empty() {
            continue;
        }
        let rect = word.bounding_rect();
        let bbox = rect_to_bbox(
            rect.left(),
            rect.top(),
            rect.right(),
            rect.bottom(),
            scale,
            orig_w,
            orig_h,
        );
        let char_boxes = word
            .chars()
            .iter()
            .map(|c| {
                rect_to_bbox(
                    c.rect.left(),
                    c.rect.top(),
                    c.rect.right(),
                    c.rect.bottom(),
                    scale,
                    orig_w,
                    orig_h,
                )
            })
            .collect();
        raw_words.push(Word {
            text,
            bbox,
            char_boxes,
        });
    }

    if raw_words.is_empty() {
        return None;
    }

    let line_bbox = raw_words
        .iter()
        .map(|w| w.bbox)
        .reduce(BBox::union)
        .unwrap_or_else(|| {
            let r = text_line.bounding_rect();
            rect_to_bbox(
                r.left(),
                r.top(),
                r.right(),
                r.bottom(),
                scale,
                orig_w,
                orig_h,
            )
        });

    Some(TextLine {
        words: raw_words,
        bbox: line_bbox,
    })
}

/// Merges `TextLine` fragments that sit on the same visual horizontal row (significant vertical
/// overlap) so headers like `Authorization: Bearer <token>` or JSON key-value pairs aren't
/// broken across artificial newlines or out-of-order reading lines.
pub(crate) fn merge_colinear_lines(mut lines: Vec<TextLine>) -> Vec<TextLine> {
    if lines.len() <= 1 {
        return lines;
    }

    lines.sort_by_key(|line| (line.bbox.y, line.bbox.x));
    let mut merged: Vec<TextLine> = Vec::with_capacity(lines.len());

    for line in lines {
        if let Some(existing) = merged
            .iter_mut()
            .find(|e| lines_share_visual_row(e.bbox, line.bbox))
        {
            existing.words.extend(line.words);
            existing.bbox = existing.bbox.union(line.bbox);
        } else {
            merged.push(line);
        }
    }

    for line in &mut merged {
        line.words.sort_by_key(|w| w.bbox.x);
    }
    merged
}

fn lines_share_visual_row(a: BBox, b: BBox) -> bool {
    let y0 = if a.y > b.y { a.y } else { b.y };
    let a_bot = a.bottom();
    let b_bot = b.bottom();
    let y1 = if a_bot < b_bot { a_bot } else { b_bot };
    if y1 <= y0 {
        return false;
    }
    let overlap = y1 - y0;
    let min_h = if a.height < b.height {
        a.height
    } else {
        b.height
    };
    // A tall OCR artifact (often QR texture) must not bridge separate text rows.
    a.height.max(b.height) <= min_h.saturating_mul(2) && overlap.saturating_mul(2) >= min_h
}

/// Estimates whether the image is predominantly dark-themed (e.g., dark terminal / IDE)
/// by sampling a uniform grid of pixels. `ocrs` models are trained mostly on dark-on-light
/// text, so inverting dark screenshots significantly improves recognition recall.
fn is_dark_mode_image(image: &RgbImage) -> bool {
    let (width, height) = image.dimensions();
    let step_x = (width / 32).max(1);
    let step_y = (height / 32).max(1);

    let mut dark_samples = 0u64;
    let mut total = 0u64;
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let rgb = image.get_pixel(x, y).0;
            let luma =
                (u32::from(rgb[0]) * 299 + u32::from(rgb[1]) * 587 + u32::from(rgb[2]) * 114)
                    / 1000;
            if luma < 96 {
                dark_samples += 1;
            }
            total += 1;
            x += step_x;
        }
        y += step_y;
    }

    total > 0 && dark_samples * 100 >= total * 55
}

// A missing '=' can split an assignment or be read as a dash. Require two
// separated horizontal strokes in the middle of one character cell.
fn looks_like_equals(cell: BBox, work: &RgbImage, scale: u32) -> bool {
    if cell.width < 5 || cell.height < 8 {
        return false;
    }
    let inset = cell.width / 5;
    let x0 = (cell.x + inset) * scale;
    let x1 = ((cell.right() - inset) * scale).min(work.width());
    if x0 >= x1 {
        return false;
    }
    let mut bands = 0;
    let mut previous = false;
    for y in cell.y * scale..(cell.bottom() * scale).min(work.height()) {
        let ink = (x0..x1)
            .filter(|&x| {
                let [r, g, b] = work.get_pixel(x, y).0;
                u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 < 175_000
            })
            .count();
        let stroke = ink * 4 >= (x1 - x0) as usize * 3;
        if stroke && !previous {
            bands += 1;
        }
        previous = stroke;
    }
    bands == 2
}

fn repair_assignment(word: &mut Word, pixels: &RgbImage, scale: u32) {
    if !word.text.contains(['-', '=', ':']) || word.char_boxes.len() != word.text.chars().count() {
        return;
    }
    let mut chars: Vec<_> = word.text.chars().collect();
    for i in 1..chars.len().saturating_sub(1) {
        let cell = word.char_boxes[i];
        if chars[i] == '-'
            && chars[i - 1].is_ascii_alphabetic()
            && chars[i + 1].is_ascii_alphanumeric()
            && looks_like_equals(cell, pixels, scale)
        {
            chars[i] = '=';
        }
        if matches!(chars[i], '"' | '\'') && matches!(chars[i - 1], '=' | ':') {
            // OCR can assign part of the first value glyph to the opening quote.
            let next = &mut word.char_boxes[i + 1];
            let extra = (cell.width / 3).min(next.x.saturating_sub(cell.x));
            next.x -= extra;
            next.width += extra;
        }
        if chars[i] == '=' {
            // OCR sometimes assigns the left stroke of the first value glyph
            // to a wide '=' cell. Give a narrow glyph that margin back.
            let next = &mut word.char_boxes[i + 1];
            let extra =
                (cell.width.saturating_sub(next.width) / 2).min(next.x.saturating_sub(cell.x));
            next.x -= extra;
            next.width += extra;
        }
    }
    word.text = chars.into_iter().collect();
}

/// Rejoins adjacent OCR words on the same line when their horizontal pixel gap is smaller
/// than a real space character — preventing `ocrs` from splitting URLs, emails, and
/// `KEY=value` secrets at `.`, `:`, or `_`. Also inspects preprocessed dark-on-light pixels
/// in single-character gaps to reconstruct lost equals signs and baseline underscores.
fn rejoin_tight_words(words: Vec<Word>, work: &RgbImage, scale: u32) -> Vec<Word> {
    if words.len() <= 1 {
        return words;
    }

    let mut char_widths: Vec<u32> = words
        .iter()
        .flat_map(|w| w.char_boxes.iter().map(|b| b.width))
        .filter(|&w| w > 0)
        .collect();
    if char_widths.is_empty() {
        return words;
    }
    char_widths.sort_unstable();
    let median_char_w = char_widths[char_widths.len() / 2].max(4);
    // A real space is typically >= ~0.75 * char_width; split punctuation gaps are smaller.
    let tight_gap = (median_char_w * 45) / 100;
    // When `ocrs` breaks a URL/email/key across `.`, `:`, `/`, `_`, `=`, or `@`,
    // the reported gap can be up to ~1.8 * char_width even with no real space.
    let connector_gap = (median_char_w * 180) / 100;
    let symbol_max_gap = (median_char_w * 165) / 100;

    let mut merged: Vec<Word> = Vec::with_capacity(words.len());
    for word in words {
        if let Some(prev) = merged.last_mut() {
            let gap = word.bbox.x.saturating_sub(prev.bbox.right());
            let prev_ends_connector = prev.text.chars().last().is_some_and(is_token_connector);
            let next_starts_connector = word.text.chars().next().is_some_and(is_token_connector);

            let should_join = gap <= tight_gap
                || ((prev_ends_connector || next_starts_connector) && gap <= connector_gap);
            if should_join {
                prev.text.push_str(&word.text);
                prev.bbox = prev.bbox.union(word.bbox);
                prev.char_boxes.extend(word.char_boxes);
                continue;
            }

            let gap_box = BBox::new(
                prev.bbox.right(),
                prev.bbox.y.min(word.bbox.y),
                gap,
                prev.bbox.height.max(word.bbox.height),
            );
            if gap > tight_gap && gap <= symbol_max_gap {
                let separator = if prev.text.ends_with(|c: char| c.is_ascii_alphabetic())
                    && word.text.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && looks_like_equals(gap_box, work, scale)
                {
                    '='
                } else if gap_has_baseline_underscore(prev.bbox, word.bbox, work, scale) {
                    '_'
                } else {
                    merged.push(word);
                    continue;
                };
                prev.text.push(separator);
                prev.char_boxes.push(gap_box);
                prev.text.push_str(&word.text);
                prev.bbox = prev.bbox.union(word.bbox);
                prev.char_boxes.extend(word.char_boxes);
                continue;
            }
        }
        merged.push(word);
    }

    merged
}

/// Checks whether the horizontal pixel gap between `left` and `right` contains a dropped
/// baseline underscore (`_`) in the dark-on-light preprocessed image `work`: ink along the
/// bottom baseline strip with empty whitespace above it.
fn gap_has_baseline_underscore(left: BBox, right: BBox, work: &RgbImage, scale: u32) -> bool {
    let scale = scale.max(1);
    let (img_w, img_h) = work.dimensions();
    // Inset 1 logical pixel from each side so overhanging neighbor strokes (e.g. `t`, `f`)
    // don't register as upper ink inside the gap.
    let raw_gx0 = left.right().saturating_mul(scale).min(img_w);
    let raw_gx1 = right.x.saturating_mul(scale).min(img_w);
    let inset = scale.min(raw_gx1.saturating_sub(raw_gx0) / 4);
    let gx0 = raw_gx0.saturating_add(inset);
    let gx1 = raw_gx1.saturating_sub(inset);
    if gx1 <= gx0.saturating_add(2) {
        return false;
    }

    let top = left.y.min(right.y).saturating_mul(scale).min(img_h);
    let bot = left
        .bottom()
        .max(right.bottom())
        .saturating_mul(scale)
        .min(img_h);
    let h = bot.saturating_sub(top);
    if h < 6 {
        return false;
    }

    let upper_end = top + (h * 60) / 100;
    let base_start = top + (h * 68) / 100;
    let base_end = (bot + 4 * scale).min(img_h);
    if base_end <= base_start {
        return false;
    }

    let total_cols = gx1 - gx0;
    let mut upper_ink_cols = 0u32;
    let mut base_ink_cols = 0u32;

    for x in gx0..gx1 {
        let mut has_upper = false;
        for y in top..upper_end {
            let p = work.get_pixel(x, y).0;
            let luma =
                (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000;
            if luma < 175 {
                has_upper = true;
                break;
            }
        }
        if has_upper {
            upper_ink_cols += 1;
        }

        let mut has_base = false;
        for y in base_start..base_end {
            let p = work.get_pixel(x, y).0;
            let luma =
                (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000;
            if luma < 190 {
                has_base = true;
                break;
            }
        }
        if has_base {
            base_ink_cols += 1;
        }
    }

    // Underscore spans >= 45% of the gap width along the baseline while leaving the upper band
    // mostly empty (allowing up to 35% for adjacent glyph crossbars like `t`, `f`, `T` overhanging
    // into the edge of the gap).
    base_ink_cols * 100 >= total_cols * 45 && upper_ink_cols * 100 <= total_cols * 35
}

const fn is_token_connector(ch: char) -> bool {
    matches!(ch, '.' | ':' | '/' | '_' | '=' | '@')
}

fn should_retry_upscaled(output: &OcrOutput) -> bool {
    let mut heights: Vec<u32> = output
        .lines
        .iter()
        .flat_map(|line| line.words.iter().map(|w| w.bbox.height))
        .filter(|&h| h > 0)
        .collect();

    if heights.is_empty() {
        return true;
    }

    // If `ocrs` emitted replacement `?` characters inside alphanumeric tokens (low-confidence
    // glyphs at 1x resolution), retrying at 2x CatmullRom upscale frequently recovers them.
    if count_uncertain_glyphs(output) >= 2 {
        return true;
    }

    heights.sort_unstable();
    let median = heights[heights.len() / 2];
    median < 14
}

fn is_better_ocr_pass(candidate: &OcrOutput, baseline: &OcrOutput) -> bool {
    let cand_uncertain = count_uncertain_glyphs(candidate);
    let base_uncertain = count_uncertain_glyphs(baseline);
    if cand_uncertain > base_uncertain
        || candidate.lines.len().saturating_add(1) < baseline.lines.len()
    {
        return false;
    }
    if cand_uncertain < base_uncertain {
        return true;
    }
    let cand_chars: usize = candidate
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .map(|w| w.text.len())
        .sum();
    let base_chars: usize = baseline
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .map(|w| w.text.len())
        .sum();
    cand_chars >= base_chars
}

fn count_uncertain_glyphs(output: &OcrOutput) -> usize {
    output
        .lines
        .iter()
        .flat_map(|line| line.words.iter())
        .map(|w| {
            // Skip URLs, Rust `foo?;`, TS `a?.b`, and plain English questions (`sure?`).
            if w.text.contains("://") {
                return 0;
            }
            let bytes = w.text.as_bytes();
            bytes
                .iter()
                .enumerate()
                .filter(|&(i, &b)| {
                    if b != b'?' {
                        return false;
                    }
                    let next = bytes.get(i + 1).copied();
                    // Ignore Rust `?;` / `?)` / `?,` and TypeScript `?.`.
                    if matches!(next, Some(b';' | b'.' | b')' | b',')) {
                        return false;
                    }
                    // Ignore trailing `?` on short plain-word English questions (`sure?`, `"why?"`).
                    if matches!(next, None | Some(b'"' | b'\''))
                        && bytes[..i]
                            .iter()
                            .all(|c| c.is_ascii_alphabetic() || *c == b'"' || *c == b'\'')
                    {
                        return false;
                    }
                    true
                })
                .count()
        })
        .sum()
}

fn rect_to_bbox(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale: u32,
    max_w: u32,
    max_h: u32,
) -> BBox {
    let scale_i = i32::try_from(scale).unwrap_or(1).max(1);
    let left = (left.max(0) / scale_i) as u32;
    let top = (top.max(0) / scale_i) as u32;
    // Ceiling division on right/bottom so we never clip the last pixel of a glyph.
    let right = ((right.max(0) + scale_i - 1) / scale_i) as u32;
    let bottom = ((bottom.max(0) + scale_i - 1) / scale_i) as u32;

    let x = left.min(max_w);
    let y = top.min(max_h);
    let x2 = right.min(max_w);
    let y2 = bottom.min(max_h);

    BBox::new(x, y, x2.saturating_sub(x), y2.saturating_sub(y))
}

/// Lightweight stub OCR backend useful for unit tests that do not need ML inference.
#[derive(Debug, Default, Clone, Copy)]
pub struct StubOcrBackend;

impl OcrBackend for StubOcrBackend {
    fn name(&self) -> &'static str {
        "stub"
    }

    fn recognize(&self, _image: &RgbImage) -> Result<OcrOutput, OcrError> {
        Ok(OcrOutput::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn tall_artifact_cannot_merge_separate_rows() {
        let lines = [(0, 10, 12), (160, 8, 90), (0, 50, 12)]
            .into_iter()
            .map(|(x, y, h)| {
                let bbox = BBox::new(x, y, 100, h);
                TextLine {
                    words: vec![Word::new("sample", bbox)],
                    bbox,
                }
            })
            .collect();
        assert_eq!(merge_colinear_lines(lines).len(), 3);
    }

    #[test]
    fn assignment_repair_requires_two_ink_bands() {
        let cell = BBox::new(10, 0, 10, 20);
        let mut word = Word {
            text: "A-B".into(),
            bbox: BBox::new(0, 0, 30, 20),
            char_boxes: vec![BBox::new(0, 0, 10, 20), cell, BBox::new(20, 0, 10, 20)],
        };
        let mut pixels = RgbImage::from_pixel(60, 40, Rgb([255; 3]));
        for y in [15, 23] {
            for x in 20..40 {
                pixels.put_pixel(x, y, Rgb([0; 3]));
            }
            repair_assignment(&mut word, &pixels, 2);
            assert_eq!(word.text, if y == 15 { "A-B" } else { "A=B" });
        }
    }

    #[test]
    fn margin_crop_restores_line_word_and_glyph_coordinates() {
        let mut frame = RgbImage::new(2000, 1300);
        assert_eq!(foreground_bounds(&frame), None);
        for (x, y) in [(500, 400), (700, 500)] {
            frame.put_pixel(x, y, Rgb([1; 3]));
        }
        let area = foreground_bounds(&frame).unwrap();
        assert_eq!(area, BBox::new(488, 388, 225, 125));
        let result = recognize_content(&frame, |crop| {
            assert_eq!(crop.dimensions(), (225, 125));
            let bbox = BBox::new(12, 12, 11, 14);
            Ok(OcrOutput {
                lines: vec![TextLine {
                    bbox,
                    words: vec![Word {
                        text: "x".into(),
                        bbox,
                        char_boxes: vec![bbox],
                    }],
                }],
            })
        })
        .unwrap();
        let line = &result.lines[0];
        assert_eq!(line.bbox, BBox::new(500, 400, 11, 14));
        assert_eq!(line.words[0].bbox, line.bbox);
        assert_eq!(line.words[0].char_boxes, [line.bbox]);
        frame.put_pixel(1999, 1299, Rgb([1; 3]));
        assert_eq!(foreground_bounds(&frame), None);
    }

    #[test]
    fn stub_backend_returns_empty_output() {
        let img = RgbImage::new(16, 16);
        let out = StubOcrBackend.recognize(&img).expect("stub OCR succeeds");
        assert_eq!(out.lines, Vec::new());
    }

    #[cfg(feature = "embedded-models")]
    #[test]
    fn embedded_ocrs_backend_initializes_offline() {
        let backend = OcrsBackend::from_embedded().expect("embedded models load cleanly");
        assert_eq!(backend.name(), "ocrs-0.14");
        let blank = RgbImage::new(64, 32);
        let out = backend
            .recognize(&blank)
            .expect("OCR on blank image succeeds");
        assert_eq!(out.lines, Vec::new());
    }
}
