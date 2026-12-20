//! One transaction per retained source surface. No crop ever authorizes pixels.
//! OCR may be incremental, but detection always sees the entire document.
use image::RgbImage;
use kakusu_core::{BBox, OcrOutput, TextLine};
use std::ops::Range;

use crate::Rules;

const BAND: u32 = 80;
const MAX_MASKS: usize = 2048;

#[derive(Default)]
pub(super) struct Analysis {
    previous: RgbImage,
    document: OcrOutput,
    masks: Vec<BBox>,
}

fn intersects(b: BBox, rows: &Range<u32>) -> bool {
    b.y < rows.end && b.bottom() > rows.start
}

fn shift(line: &mut TextLine, dy: u32) {
    line.bbox.y += dy;
    for word in &mut line.words {
        word.bbox.y += dy;
        for b in &mut word.char_boxes {
            b.y += dy;
        }
    }
}

// Equality, not a hash alone, authorizes reuse. Comparing bytes directly also
// avoids a second pass over unchanged pixels. Never merge distant cursor edits.
fn damage(old: &RgbImage, new: &RgbImage) -> Vec<Range<u32>> {
    let stride = (new.width() * BAND * 3) as usize;
    let mut runs: Vec<Range<u32>> = vec![];
    for (i, (a, b)) in old
        .as_raw()
        .chunks(stride)
        .zip(new.as_raw().chunks(stride))
        .enumerate()
    {
        if a == b {
            continue;
        }
        let y = i as u32 * BAND;
        let end = (y + 2 * BAND).min(new.height());
        let start = y.saturating_sub(BAND);
        if let Some(last) = runs.last_mut()
            && last.end >= start
        {
            last.end = end;
        } else {
            runs.push(start..end);
        }
    }
    runs
}

fn blank(frame: &RgbImage, b: BBox) -> bool {
    let color = frame[(b.x, b.y)];
    (b.y..b.bottom()).all(|y| (b.x..b.right()).all(|x| frame[(x, y)] == color))
}

impl Analysis {
    #[cfg(target_os = "macos")]
    pub(super) fn analyzed(&self) -> &RgbImage {
        &self.previous
    }

    fn recognize(
        &self,
        frame: &RgbImage,
        runs: &[Range<u32>],
        read: &mut impl FnMut(&RgbImage) -> Option<OcrOutput>,
    ) -> Option<OcrOutput> {
        let height = frame.height();
        // Fall back on seam ambiguity or a dirty known finding. Segment edits
        // get a halo for recognition, never a split line at a cache boundary.
        if runs.len() > 3
            || runs.iter().any(|r| {
                self.masks.iter().any(|&b| intersects(b, r))
                    || self.document.lines.iter().any(|l| {
                        intersects(l.bbox, r) && (l.bbox.y < r.start || l.bbox.bottom() > r.end)
                    })
            })
        {
            return read(frame);
        }
        let mut doc = self.document.clone();
        for rows in runs {
            let top = rows.start.saturating_sub(BAND);
            let end = (rows.end + BAND).min(height);
            if top == 0 && end == height {
                return read(frame);
            }
            let crop =
                image::imageops::crop_imm(frame, 0, top, frame.width(), end - top).to_image();
            let mut fresh = read(&crop)?;
            for line in &mut fresh.lines {
                shift(line, top);
            }
            fresh.lines.retain(|l| intersects(l.bbox, rows));
            if fresh
                .lines
                .iter()
                .any(|l| l.bbox.y < rows.start || l.bbox.bottom() > rows.end)
                || doc.lines.iter().any(|l| {
                    intersects(l.bbox, rows)
                        && !fresh
                            .lines
                            .iter()
                            .any(|n| intersects(n.bbox, &(l.bbox.y..l.bbox.bottom())))
                })
            {
                return read(frame);
            }
            doc.lines.retain(|l| !intersects(l.bbox, rows));
            doc.lines.extend(fresh.lines);
        }
        doc.lines.sort_by_key(|l| (l.bbox.y, l.bbox.x));
        Some(doc)
    }

    // Swap the scratch buffer only on success. No partial commit on a failed
    // second crop, timeout or retry. The surface owner serializes these calls.
    pub(super) fn scan(
        &mut self,
        frame: &mut RgbImage,
        rules: &Rules,
        mut read: impl FnMut(&RgbImage) -> Option<OcrOutput>,
    ) -> Option<&[BBox]> {
        let resized = self.previous.dimensions() != frame.dimensions();
        let runs = if resized {
            vec![]
        } else {
            damage(&self.previous, frame)
        };
        if !resized && runs.is_empty() {
            return Some(&self.masks);
        }
        // One bounded parallel pass over the exact same immutable pixels.
        // QR and barcodes can straddle any crop boundary.
        let (doc, mut next) = std::thread::scope(|scope| {
            let codes = scope.spawn(|| rules.visual(frame));
            let doc = if resized {
                read(frame)
            } else {
                self.recognize(frame, &runs, &mut read)
            }?;
            let mut next = rules.detect(&doc, frame);
            next.extend(codes.join().ok()?);
            Some((doc, next))
        })?;
        if !resized {
            // A missed OCR result, changed glyph, padding pixel or caret
            // never erases a previous finding. Only a uniform replacement
            // of its entire area (after full analysis) can retire it.
            for &b in &self.masks {
                if !next.iter().any(|n| n.union(b) == *n)
                    && (!blank(frame, b)
                        || self.previous[(b.x, b.y)] == frame[(b.x, b.y)]
                            && blank(&self.previous, b))
                {
                    next.push(b);
                }
                if next.len() > MAX_MASKS {
                    break;
                }
            }
        }
        if next.len() > MAX_MASKS {
            next = vec![BBox::new(0, 0, frame.width(), frame.height())];
        }
        self.masks = next;
        self.document = doc;
        std::mem::swap(&mut self.previous, frame);
        Some(&self.masks)
    }
}
