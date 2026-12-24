//! Maps document- and line-level text match spans back to pixel rectangles.
//!
//! Handles:
//! - Exact sub-word slicing using per-character boxes when provided by the OCR backend
//! - Proportional character-index interpolation when only word boxes are available
//! - Cross-word matches (e.g., spaced credit cards `4242 4242 4242 4242`)
//! - Multi-line matches (e.g., PEM private key blocks)
//! - Padding and merging overlapping detections while preserving the highest confidence

use std::ops::Range;

use crate::detect::{Detection, TextMatch};
use crate::ocr::{BBox, OcrOutput, Word};

/// Receives only single-line, unambiguous matched values for local review.
/// Values may be sensitive. Never log them or include them in detection reports.
pub type MatchVisitor<'a> = dyn FnMut(BBox, &str) + 'a;

/// Indexed text representation of an [`OcrOutput`] preserving the exact mapping
/// from UTF-8 byte offsets back to `(line_idx, word_idx)` and pixel boxes.
#[derive(Debug, Clone)]
pub struct DocumentIndex {
    /// Joined text across all lines (words separated by `' '`, lines separated by `'\n'`).
    pub text: String,
    words: Vec<IndexedWord>,
}

#[derive(Debug, Clone)]
struct IndexedWord {
    line_idx: usize,
    byte_range: Range<usize>,
    word: Word,
}

impl DocumentIndex {
    /// Builds a [`DocumentIndex`] from OCR output.
    pub fn from_ocr(ocr: &OcrOutput) -> Self {
        let mut text = String::new();
        let mut words = Vec::new();

        for (line_idx, line) in ocr.lines.iter().enumerate() {
            if line_idx > 0 {
                text.push('\n');
            }
            for (word_idx, word) in line.words.iter().enumerate() {
                if word_idx > 0 {
                    text.push(' ');
                }
                let start = text.len();
                text.push_str(&word.text);
                let end = text.len();
                words.push(IndexedWord {
                    line_idx,
                    byte_range: start..end,
                    word: word.clone(),
                });
            }
        }

        Self { text, words }
    }

    /// Converts a set of byte-span [`TextMatch`]es into padded, deduplicated [`Detection`]s.
    ///
    /// Multi-line matches emit one [`Detection`] per covered line so diagonal/blank
    /// whitespace between unrelated columns isn't over-redacted.
    pub fn locate(
        &self,
        matches: &[TextMatch],
        padding_px: u32,
        image_width: u32,
        image_height: u32,
    ) -> Vec<Detection> {
        self.locate_with_values(matches, padding_px, image_width, image_height, None)
    }

    pub(crate) fn locate_with_values(
        &self,
        matches: &[TextMatch],
        padding_px: u32,
        image_width: u32,
        image_height: u32,
        values: Option<&mut MatchVisitor<'_>>,
    ) -> Vec<Detection> {
        let mut raw_entries: Vec<(Detection, Option<&str>)> = Vec::new();

        for m in matches {
            if m.span.is_empty() || self.text.get(m.span.clone()).is_none() {
                continue;
            }

            // Collect per-line union boxes for every word overlapping `m.span`.
            let mut per_line: Vec<(usize, BBox)> = Vec::new();
            let first = self
                .words
                .partition_point(|w| w.byte_range.end <= m.span.start);
            for iw in &self.words[first..] {
                if iw.byte_range.start >= m.span.end {
                    break;
                }

                let local_start = m.span.start.saturating_sub(iw.byte_range.start);
                let local_end = (m.span.end - iw.byte_range.start).min(iw.word.text.len());
                if local_start >= local_end {
                    continue;
                }

                let sub_box = slice_word_box(&iw.word, local_start..local_end);
                if sub_box.width == 0 || sub_box.height == 0 {
                    continue;
                }

                if let Some((_, existing)) = per_line.last_mut().filter(|(l, _)| *l == iw.line_idx)
                {
                    *existing = existing.union(sub_box);
                } else {
                    per_line.push((iw.line_idx, sub_box));
                }
            }

            let matched_val = values.as_ref().map(|_| self.text[m.span.clone()].trim());
            for (_, rect) in per_line {
                let padded = rect.padded(padding_px, image_width, image_height);
                if padded.width > 0 && padded.height > 0 {
                    raw_entries.push((
                        Detection {
                            kind: m.kind,
                            confidence: m.confidence,
                            rect: padded,
                            reason: m.reason.clone(),
                            enabled: true,
                        },
                        matched_val,
                    ));
                }
            }
        }

        let merged = merge_with_sources(raw_entries);
        if let Some(visit) = values {
            for (i, (det, source)) in merged.iter().enumerate() {
                if let MergedSource::Single(value) = *source
                    && !value.is_empty()
                    && !value.contains('\n')
                {
                    // Also refuse permanent exception capture if another distinct box visually
                    // intersects this box (e.g. at large padding) to avoid saving the wrong token.
                    let ambiguous_overlap = merged.iter().enumerate().any(|(j, (other, osrc))| {
                        j != i
                            && det.rect.x < other.rect.right()
                            && other.rect.x < det.rect.right()
                            && det.rect.y < other.rect.bottom()
                            && other.rect.y < det.rect.bottom()
                            && !matches!(*osrc, MergedSource::Single(v) if v == value)
                    });
                    if !ambiguous_overlap {
                        visit(det.rect, value);
                    }
                }
            }
        }
        merged.into_iter().map(|(d, _)| d).collect()
    }
}

/// Computes the pixel bounding box for UTF-8 byte sub-span `local_span` inside `word`.
///
/// Uses exact per-character bounding boxes if available, otherwise interpolates
/// linearly across `word.bbox.width` by Unicode scalar count.
pub fn slice_word_box(word: &Word, local_span: Range<usize>) -> BBox {
    if local_span.start == 0 && local_span.end >= word.text.len() {
        return word.bbox;
    }

    let total_chars = word.text.chars().count();
    if total_chars == 0 || word.bbox.width == 0 || word.bbox.height == 0 {
        return word.bbox;
    }

    let start_char = byte_to_char_idx(&word.text, local_span.start);
    let end_char = byte_to_char_idx(&word.text, local_span.end).min(total_chars);
    if start_char >= end_char {
        return word.bbox;
    }

    // Prefer exact per-character boxes from `ocrs` when count matches.
    if word.char_boxes.len() == total_chars
        && let Some(combined) = word.char_boxes[start_char..end_char]
            .iter()
            .copied()
            .filter(|b| b.width > 0 && b.height > 0)
            .reduce(BBox::union)
    {
        return combined;
    }

    // Fallback: proportional character interpolation inside `word.bbox`.
    let x1 = word.bbox.x.saturating_add(
        ((u64::from(word.bbox.width) * start_char as u64) / total_chars as u64) as u32,
    );
    let x2 = word.bbox.x.saturating_add(
        ((u64::from(word.bbox.width) * end_char as u64).div_ceil(total_chars as u64)) as u32,
    );
    let x2 = x2.max(x1.saturating_add(1)).min(word.bbox.right());

    BBox::new(x1, word.bbox.y, x2.saturating_sub(x1), word.bbox.height)
}

fn byte_to_char_idx(s: &str, byte_offset: usize) -> usize {
    let clamped = byte_offset.min(s.len());
    s.char_indices()
        .take_while(|&(idx, _)| idx < clamped)
        .count()
}

#[derive(Clone, Copy)]
enum MergedSource<'a> {
    None,
    Single(&'a str),
    Ambiguous,
}

impl MergedSource<'_> {
    fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::None, x) | (x, Self::None) => x,
            (Self::Single(a), Self::Single(b)) if a == b => Self::Single(a),
            _ => Self::Ambiguous,
        }
    }
}

fn merge_with_sources(
    mut entries: Vec<(Detection, Option<&str>)>,
) -> Vec<(Detection, MergedSource<'_>)> {
    // Sort higher confidence first, then top-to-bottom, left-to-right.
    entries.sort_by(|(a, _), (b, _)| {
        b.confidence
            .cmp(&a.confidence)
            .then_with(|| a.rect.y.cmp(&b.rect.y))
            .then_with(|| a.rect.x.cmp(&b.rect.x))
    });

    let mut merged: Vec<(Detection, MergedSource<'_>)> = Vec::with_capacity(entries.len());
    for (det, raw_src) in entries {
        let mut src = raw_src.map_or(MergedSource::None, MergedSource::Single);
        let mut combined = det;
        let mut idx = 0;
        while idx < merged.len() {
            if boxes_overlap_significantly(merged[idx].0.rect, combined.rect) {
                let (existing, existing_src) = merged.swap_remove(idx);
                let rect = existing.rect.union(combined.rect);
                src = existing_src.combine(src);
                // A bridge may absorb several existing boxes in any order.
                if existing.confidence >= combined.confidence {
                    combined = existing;
                }
                combined.rect = rect;
                // The union can reach an earlier nonintersecting box.
                idx = 0;
            } else {
                idx += 1;
            }
        }
        merged.push((combined, src));
    }

    // Return in reading order for stable UI chips and snapshot tests.
    merged.sort_by_key(|(d, _)| (d.rect.y, d.rect.x));
    merged
}

/// Merges overlapping detections (e.g., when both `KnownFormatDetector` and `ContextDetector`
/// match the same API key), keeping the higher-confidence classification and explanation.
pub fn merge_overlapping_detections(detections: Vec<Detection>) -> Vec<Detection> {
    let entries = detections.into_iter().map(|d| (d, None)).collect();
    merge_with_sources(entries)
        .into_iter()
        .map(|(d, _)| d)
        .collect()
}

/// Returns `true` if two boxes intersect with meaningful vertical overlap (same line).
const fn boxes_overlap_significantly(a: BBox, b: BBox) -> bool {
    let x_overlap_start = if a.x > b.x { a.x } else { b.x };
    let a_r = a.right();
    let b_r = b.right();
    let x_overlap_end = if a_r < b_r { a_r } else { b_r };
    if x_overlap_end <= x_overlap_start {
        return false;
    }

    let y_overlap_start = if a.y > b.y { a.y } else { b.y };
    let a_b = a.bottom();
    let b_b = b.bottom();
    let y_overlap_end = if a_b < b_b { a_b } else { b_b };
    if y_overlap_end <= y_overlap_start {
        return false;
    }

    let y_overlap = y_overlap_end - y_overlap_start;
    let min_h = if a.height < b.height {
        a.height
    } else {
        b.height
    };
    y_overlap.saturating_mul(2) >= min_h
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{DocumentIndex, slice_word_box};
    use crate::detect::{Confidence, SecretKind, TextMatch};
    use crate::ocr::{BBox, OcrOutput, TextLine, Word};

    #[test]
    fn bridge_merge_preserves_strongest_finding_and_revisits_expanded_bounds() {
        use crate::detect::Detection;
        let finding = |rect, confidence| Detection {
            kind: SecretKind::Email,
            confidence,
            rect,
            reason: format!("{confidence:?}"),
            enabled: true,
        };
        for (a, b, c) in [
            (
                BBox::new(0, 0, 10, 10),
                BBox::new(15, 0, 10, 10),
                BBox::new(8, 0, 10, 10),
            ),
            (
                BBox::new(0, 0, 10, 10),
                BBox::new(12, 0, 10, 20),
                BBox::new(8, 9, 10, 10),
            ),
        ] {
            let merged = super::merge_overlapping_detections(vec![
                finding(a, Confidence::High),
                finding(b, Confidence::Medium),
                finding(c, Confidence::Low),
            ]);
            assert_eq!(merged, [finding(a.union(b).union(c), Confidence::High)]);
        }
    }

    #[test]
    fn sub_word_interpolation_redacts_only_value_after_equals() {
        // "API_KEY=12345678" is 16 chars wide over 160px (10px/char).
        let word = Word::new("API_KEY=12345678", BBox::new(10, 20, 160, 14));
        let sub = slice_word_box(&word, 8..16);
        assert_eq!(sub, BBox::new(90, 20, 80, 14));
    }

    #[test]
    fn cross_word_and_multiline_matches_produce_clean_boxes() {
        let ocr = OcrOutput {
            lines: vec![
                TextLine {
                    words: vec![
                        Word::new("card:", BBox::new(10, 10, 40, 14)),
                        Word::new("4242", BBox::new(60, 10, 32, 14)),
                        Word::new("4242", BBox::new(100, 10, 32, 14)),
                    ],
                    bbox: BBox::new(10, 10, 122, 14),
                },
                TextLine {
                    words: vec![Word::new("line2secret", BBox::new(10, 40, 90, 14))],
                    bbox: BBox::new(10, 40, 90, 14),
                },
            ],
        };
        let index = DocumentIndex::from_ocr(&ocr);
        // Span covering "4242 4242" on line 0.
        let card_start = index.text.find("4242 4242").unwrap();
        let dets = index.locate(
            &[TextMatch {
                span: card_start..(card_start + 9),
                kind: SecretKind::Financial,
                confidence: Confidence::High,
                reason: "test card".into(),
            }],
            2,
            300,
            200,
        );
        assert_eq!(dets.len(), 1);
        assert_eq!(dets[0].rect, BBox::new(58, 8, 76, 18));
    }

    proptest! {
        #[test]
        fn slice_word_box_always_stays_within_word_bounds(
            x in 0u32..1000,
            y in 0u32..1000,
            w in 1u32..500,
            h in 1u32..100,
            len in 1usize..40,
            raw_start in 0usize..40,
            raw_end in 0usize..40,
        ) {
            let text = "a".repeat(len);
            let s = raw_start.min(len.saturating_sub(1));
            let e = raw_end.clamp(s + 1, len);
            let word = Word::new(text, BBox::new(x, y, w, h));
            let sliced = slice_word_box(&word, s..e);
            prop_assert!(sliced.x >= word.bbox.x);
            prop_assert!(sliced.y == word.bbox.y);
            prop_assert!(sliced.right() <= word.bbox.right());
            prop_assert!(sliced.height == word.bbox.height);
            prop_assert!(sliced.width >= 1);
        }
    }
}
