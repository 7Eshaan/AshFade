//! Maps text-level match spans back to pixel bounding boxes.

use crate::detect::{Detection, TextMatch};
use crate::ocr::{BBox, TextLine};

/// Maps byte spans in a line's joined text into pixel rectangles.
///
/// Full multi-line, cross-word, and sub-word interpolation lands in M1.
pub fn locate_line_matches(
    line: &TextLine,
    matches: &[TextMatch],
    padding_px: u32,
    image_width: u32,
    image_height: u32,
) -> Vec<Detection> {
    if line.words.is_empty() || matches.is_empty() {
        return Vec::new();
    }

    matches
        .iter()
        .map(|m| Detection {
            kind: m.kind,
            confidence: m.confidence,
            rect: line.bbox.padded(padding_px, image_width, image_height),
            reason: m.reason.clone(),
            enabled: true,
        })
        .collect()
}

/// Merges overlapping or near-adjacent bounding boxes within `gap_px`.
pub fn merge_boxes(boxes: &[BBox], gap_px: u32) -> Vec<BBox> {
    let mut merged: Vec<BBox> = Vec::with_capacity(boxes.len());
    for &b in boxes {
        if let Some(existing) = merged.iter_mut().find(|e| boxes_near(**e, b, gap_px)) {
            *existing = existing.union(b);
        } else {
            merged.push(b);
        }
    }
    merged
}

const fn boxes_near(a: BBox, b: BBox, gap_px: u32) -> bool {
    a.x <= b.right().saturating_add(gap_px)
        && b.x <= a.right().saturating_add(gap_px)
        && a.y <= b.bottom().saturating_add(gap_px)
        && b.y <= a.bottom().saturating_add(gap_px)
}
