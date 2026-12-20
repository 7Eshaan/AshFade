//! Image-scoped decisions. Undo replays edits on the latest detector output.
//! No snapshots of OCR, image data, or obsolete automatic boxes.
use std::sync::Arc;

use kakusu_core::{
    BBox, Confidence, Detection, OcrOutput, SecretKind, TextMatch, locate::DocumentIndex,
};

use super::LoadedImage;

#[derive(Clone, Default)]
pub(super) struct Edits {
    manual: Vec<Detection>,
    skipped: Vec<Skip>,
    // Explicit Hide all coverage backed by automatic boxes. If a subsequent
    // scan loses coverage, promote that occurrence to an editable region.
    covered: Vec<BBox>,
}

#[derive(Clone)]
struct Skip {
    kind: SecretKind,
    rect: BBox,
    // Unambiguous values are sensitive and stay in this image's memory only.
    value: Option<Arc<str>>,
    generation: u64,
}

impl Skip {
    fn matches(&self, d: &Detection, value: Option<&str>, generation: u64) -> bool {
        if self.kind != d.kind || self.value.as_deref() != value {
            return false;
        }
        // Never transfer an ambiguous text exception onto new OCR.
        if value.is_none() && self.kind != SecretKind::QrCode {
            return self.generation == generation && self.rect == d.rect;
        }
        let a = self.rect;
        let b = d.rect;
        // Padding changes both sides. Require the same position, not just
        // equal text (there may be multiple copies on a single line).
        let nearby = |l: u32, r: u32, x: u32, y: u32| {
            l < y
                && x < r
                && (u64::from(l) + u64::from(r)).abs_diff(u64::from(x) + u64::from(y)) <= 6
        };
        nearby(a.x, a.right(), b.x, b.right()) && nearby(a.y, a.bottom(), b.y, b.bottom())
    }
}

fn manual_region(rect: BBox) -> Detection {
    Detection {
        kind: SecretKind::Manual,
        confidence: Confidence::High,
        rect,
        enabled: true,
        reason: "Manual region added by user".into(),
    }
}

impl LoadedImage {
    // Detector rules may use the Manual category too. Only user-created
    // boxes in the suffix have editable geometry.
    pub(super) fn replace_findings(
        &mut self,
        boxes: Vec<Detection>,
        values: std::collections::HashMap<BBox, String>,
    ) {
        self.automatic_len = boxes.len();
        self.detections = boxes;
        self.matched_texts = values;
        self.apply_edits();
    }

    pub(super) fn apply_edits(&mut self) {
        self.detections.truncate(self.automatic_len);
        for d in &mut self.detections {
            let value = self.matched_texts.get(&d.rect).map(String::as_str);
            d.enabled = !self
                .edits
                .skipped
                .iter()
                .any(|skip| skip.matches(d, value, self.ocr_generation));
        }
        self.edits.covered.retain(|&rect| {
            if self
                .detections
                .iter()
                .any(|d| d.enabled && contains(d.rect, rect))
            {
                true
            } else {
                self.edits.manual.push(manual_region(rect));
                false
            }
        });
        self.detections.extend_from_slice(&self.edits.manual);
    }

    pub(super) fn checkpoint(&mut self) {
        self.history.push(self.edits.clone());
    }

    pub(super) fn set_enabled(&mut self, index: usize, enabled: bool) {
        let d = &mut self.detections[index];
        if d.enabled == enabled {
            return;
        }
        d.enabled = enabled;
        if index >= self.automatic_len {
            self.edits.manual[index - self.automatic_len].enabled = enabled;
            return;
        }
        let value = self.matched_texts.get(&d.rect).map(String::as_str);
        if enabled {
            self.edits
                .skipped
                .retain(|skip| !skip.matches(d, value, self.ocr_generation));
        } else {
            self.edits.covered.retain(|&r| !contains(d.rect, r));
            self.edits.skipped.push(Skip {
                kind: d.kind,
                rect: d.rect,
                value: value.map(Arc::from),
                generation: self.ocr_generation,
            });
        }
    }

    pub(super) fn add_manual(&mut self, rect: BBox) {
        self.checkpoint();
        self.edits.manual.push(manual_region(rect));
        self.apply_edits();
    }

    pub(super) fn change_manual(&mut self, index: usize, rect: Option<BBox>) {
        if index < self.automatic_len || index >= self.detections.len() {
            return;
        }
        self.checkpoint();
        if let Some(rect) = rect {
            self.edits.manual[index - self.automatic_len].rect = rect;
        } else {
            self.edits.manual.remove(index - self.automatic_len);
        }
        self.apply_edits();
    }

    pub(super) fn identifier(&self, index: usize) -> Option<&str> {
        let d = self.detections.get(index)?;
        if self.ocr.is_none() || index >= self.automatic_len || d.kind == SecretKind::QrCode {
            return None;
        }
        self.matched_texts.get(&d.rect).map(String::as_str)
    }

    pub(super) fn hide_all(&mut self, index: usize, padding: u32) -> usize {
        let Some((ocr, value)) = self.ocr.as_ref().zip(self.identifier(index)) else {
            return 0;
        };
        let boxes = occurrences(ocr, value, padding, self.original.dimensions());
        let enable: Vec<_> = (0..self.automatic_len)
            .filter(|&i| !self.detections[i].enabled && self.identifier(i) == Some(value))
            .collect();
        let before = self.edits.clone();
        let mut count = enable.len();
        for i in enable {
            self.set_enabled(i, true);
        }
        for found in boxes {
            let rect = found.rect;
            if self
                .edits
                .manual
                .iter()
                .any(|d| d.enabled && contains(d.rect, rect))
            {
                continue;
            }
            if !self
                .detections
                .iter()
                .any(|d| d.enabled && contains(d.rect, rect))
            {
                if let Some(i) = self.detections.iter().position(|d| d.rect == rect) {
                    self.set_enabled(i, true);
                    count += 1;
                    if i >= self.automatic_len {
                        continue;
                    }
                } else {
                    self.edits.manual.push(manual_region(rect));
                    count += 1;
                    continue;
                }
            }
            if !self.edits.covered.contains(&rect) {
                self.edits.covered.push(rect);
            }
        }
        if count > 0 || before.covered != self.edits.covered {
            self.history.push(before);
            self.apply_edits();
        }
        count
    }
}

pub(super) fn contains(a: BBox, b: BBox) -> bool {
    a.x <= b.x && a.y <= b.y && a.right() >= b.right() && a.bottom() >= b.bottom()
}

fn occurrences(
    ocr: &OcrOutput,
    value: &str,
    padding: u32,
    (width, height): (u32, u32),
) -> Vec<Detection> {
    if value.trim().is_empty() || value.contains('\n') {
        return Vec::new();
    }
    let index = DocumentIndex::from_ocr(ocr);
    let matches = index
        .text
        .char_indices()
        .filter(|(start, _)| index.text[*start..].starts_with(value))
        .map(|(start, _)| TextMatch {
            kind: SecretKind::Manual,
            confidence: Confidence::High,
            span: start..start + value.len(),
            reason: String::new(),
        })
        .collect::<Vec<_>>();
    index.locate(&matches, padding, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;
    use kakusu_core::{TextLine, Word};

    fn session() -> LoadedImage {
        let img = RgbImage::new(320, 120);
        LoadedImage {
            original_render: crate::worker::rgb_to_render_image(&img),
            original: Arc::new(img),
            redacted_render: None,
            preview_scratch: RgbImage::default(),
            ocr: Some(OcrOutput::default()),
            detections: Vec::new(),
            automatic_len: 0,
            matched_texts: std::collections::HashMap::new(),
            history: crate::history::History::default(),
            edits: Edits::default(),
            ocr_generation: 1,
            backend_name: None,
            scan_ms: None,
        }
    }

    fn auto(rect: BBox) -> Detection {
        Detection {
            kind: SecretKind::Token,
            ..manual_region(rect)
        }
    }

    fn undo(s: &mut LoadedImage) {
        s.edits = s.history.undo(s.edits.clone()).unwrap();
        s.apply_edits();
    }

    fn redo(s: &mut LoadedImage) {
        s.edits = s.history.redo(s.edits.clone()).unwrap();
        s.apply_edits();
    }

    #[test]
    fn skip_tracks_only_same_value_kind_and_position_across_rescans() {
        let mut s = session();
        let a = BBox::new(20, 8, 40, 12);
        let b = BBox::new(110, 8, 40, 12);
        let padded = a.padded(6, 320, 120);
        s.replace_findings(vec![auto(a)], [(a, "demo".into())].into());
        s.checkpoint();
        s.set_enabled(0, false);
        s.replace_findings(vec![], std::collections::HashMap::new());
        s.ocr_generation += 1;
        s.replace_findings(
            vec![auto(b), auto(padded)],
            [(b, "demo".into()), (padded, "demo".into())].into(),
        );
        assert!(s.detections[0].enabled);
        assert!(!s.detections[1].enabled);
        undo(&mut s);
        assert!(s.detections.iter().all(|d| d.enabled));
        redo(&mut s);
        assert!(!s.detections[1].enabled);
        s.replace_findings(vec![auto(a)], [(a, "changed".into())].into());
        assert!(s.detections[0].enabled);
        s.replace_findings(
            vec![Detection {
                kind: SecretKind::ApiKey,
                ..auto(a)
            }],
            [(a, "demo".into())].into(),
        );
        assert!(s.detections[0].enabled);
    }

    #[test]
    fn ambiguous_skip_expires_on_fresh_ocr_but_qr_position_persists() {
        let mut s = session();
        let a = BBox::new(20, 8, 40, 12);
        let qr = Detection {
            kind: SecretKind::QrCode,
            ..auto(BBox::new(80, 10, 50, 50))
        };
        let boxes = vec![auto(a), qr];
        s.replace_findings(boxes.clone(), std::collections::HashMap::new());
        for i in 0..2 {
            assert_eq!(s.identifier(i), None);
            assert_eq!(s.hide_all(i, 4), 0);
            s.set_enabled(i, false);
        }
        s.replace_findings(boxes.clone(), std::collections::HashMap::new());
        assert!(s.detections.iter().all(|d| !d.enabled));
        s.ocr_generation += 1;
        s.replace_findings(boxes, std::collections::HashMap::new());
        assert!(s.detections[0].enabled);
        assert!(!s.detections[1].enabled);
    }

    #[test]
    fn manual_history_replays_on_latest_detections_even_with_custom_manual_category() {
        let mut s = session();
        let a = BBox::new(20, 8, 40, 12);
        let b = BBox::new(110, 8, 40, 12);
        s.add_manual(a);
        s.change_manual(0, Some(b));
        s.checkpoint();
        s.set_enabled(0, false);
        s.replace_findings(
            vec![manual_region(a), auto(a)],
            std::collections::HashMap::new(),
        );
        s.change_manual(0, None);
        assert_eq!(s.detections.len(), 3);
        assert!(!s.detections[2].enabled);
        s.change_manual(2, None);
        assert_eq!(s.detections.len(), 2);
        undo(&mut s);
        assert!(!s.detections[2].enabled);
        undo(&mut s);
        assert_eq!(s.detections[2], manual_region(b));
        undo(&mut s);
        assert_eq!(s.detections[2], manual_region(a));
        undo(&mut s);
        assert_eq!(s.detections, vec![manual_region(a), auto(a)]);
        redo(&mut s);
        assert_eq!(s.detections[2], manual_region(a));
    }

    #[test]
    fn hide_all_is_literal_case_sensitive_and_one_undo_step() {
        let mut s = session();
        let a = BBox::new(10, 8, 40, 12);
        let b = BBox::new(80, 8, 40, 12);
        let c = BBox::new(150, 8, 40, 12);
        let different_case = BBox::new(220, 8, 40, 12);
        s.ocr = Some(OcrOutput {
            lines: vec![TextLine {
                bbox: a.union(different_case),
                words: vec![
                    Word::new("café", a),
                    Word::new("café", b),
                    Word::new("café", c),
                    Word::new("Café", different_case),
                ],
            }],
        });
        s.replace_findings(
            vec![auto(a), auto(b)],
            [(a, "café".into()), (b, "café".into())].into(),
        );
        s.set_enabled(0, false);
        assert_eq!(s.hide_all(0, 0), 2);
        assert_eq!(s.detections, vec![auto(a), auto(b), manual_region(c)]);
        assert_eq!(s.hide_all(0, 0), 0);
        assert_eq!(s.identifier(2), None);
        undo(&mut s);
        assert!(!s.history.can_undo());
        assert!(!s.detections[0].enabled);
        assert_eq!(s.detections.len(), 2);
        redo(&mut s);
        s.replace_findings(vec![auto(b)], [(b, "café".into())].into());
        assert_eq!(
            s.detections,
            vec![auto(b), manual_region(c), manual_region(a)]
        );
        s.set_enabled(0, false);
        s.apply_edits();
        assert!(!s.detections[0].enabled);
        assert_eq!(s.detections.len(), 3);
    }

    #[test]
    fn overlapping_substrings_cover_both_ends_and_respect_padding() {
        let r = BBox::new(0, 0, 50, 10);
        let ocr = OcrOutput {
            lines: vec![TextLine {
                bbox: r,
                words: vec![Word::new("ababa", r)],
            }],
        };
        let hits = occurrences(&ocr, "aba", 2, (60, 20));
        assert!(hits.iter().any(|d| d.rect.x == 0));
        assert!(hits.iter().any(|d| d.rect.right() == 52));
        assert_eq!(occurrences(&ocr, " ", 0, (60, 20)), Vec::new());
        assert_eq!(occurrences(&ocr, "a\nb", 0, (60, 20)), Vec::new());
    }
}
