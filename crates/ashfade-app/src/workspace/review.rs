//! Guided review of source findings and optional, independent PNG findings.
#[cfg(test)]
use gpui::point;
use gpui::{AnimationExt, AnyElement, SpringAnimation, px, rgb};

use super::*;
use crate::icons::{icon, paths as icon_paths};
use crate::motion::SPRING_POP;

#[derive(Default)]
pub(super) struct Review {
    pub(super) selected: Option<usize>,
    check: Check,
    revision: u64,
    task: Option<Task<()>>,
}

#[derive(Default)]
enum Check {
    #[default]
    Idle,
    Running,
    Results(Vec<CheckItem>, usize),
    Edited,
    Failed,
}

pub(super) struct CheckItem {
    detection: Detection,
    // Only set when a source decision needs review independently of the PNG scan.
    // Indices are valid for this revision only.
    pub(super) skipped: Option<usize>,
}

fn review_items(source: &[Detection], matches: Vec<Detection>) -> Vec<CheckItem> {
    let mut items: Vec<_> = matches
        .into_iter()
        .map(|detection| CheckItem {
            detection,
            skipped: None,
        })
        .collect();
    let png_count = items.len();
    for (index, d) in source.iter().enumerate().filter(|(_, d)| !d.enabled) {
        if source
            .iter()
            .any(|b| b.enabled && edits::contains(b.rect, d.rect))
        {
            continue;
        }
        // A freshly recognized match on the same item already prompts review.
        // Otherwise show the skip explicitly, even if OCR missed it this time.
        let center = BBox::new(
            d.rect.x + d.rect.width / 2,
            d.rect.y + d.rect.height / 2,
            1,
            1,
        );
        if let Some(item) = items[..png_count].iter_mut().find(|item| {
            item.detection.kind == d.kind && edits::contains(item.detection.rect, center)
        }) {
            // OCR boxes can shift on a second pass. Add box must cover both extents.
            item.detection.rect = item.detection.rect.union(d.rect);
        } else {
            items.push(CheckItem {
                detection: d.clone(),
                skipped: Some(index),
            });
        }
    }
    items
}

impl Review {
    pub(super) fn active(&self) -> bool {
        self.selected.is_some() || !matches!(self.check, Check::Idle)
    }

    pub(super) fn invalidate(&mut self) {
        self.task = None;
        self.revision = self.revision.wrapping_add(1);
        self.check = Check::Idle;
    }

    pub(super) fn reset(&mut self) {
        self.invalidate();
        self.selected = None;
    }

    fn complete(&mut self, revision: u64, result: anyhow::Result<Vec<CheckItem>>) -> bool {
        if revision != self.revision || !matches!(self.check, Check::Running) {
            return false;
        }
        self.check = match result {
            Ok(mut boxes) => {
                boxes.sort_by_key(|item| priority(&item.detection));
                Check::Results(boxes, 0)
            }
            Err(_) => Check::Failed,
        };
        true
    }

    fn resolve_current(&mut self) -> Option<BBox> {
        let Check::Results(items, idx) = &mut self.check else {
            return None;
        };
        items.get(*idx)?;
        items.remove(*idx);
        if items.is_empty() {
            // Resolving the last item does not constitute a clean recheck.
            self.check = Check::Edited;
            return None;
        }
        *idx = (*idx).min(items.len() - 1);
        Some(items[*idx].detection.rect)
    }

    pub(super) fn residual(&self) -> Option<&CheckItem> {
        match &self.check {
            Check::Results(items, i) => items.get(*i),
            _ => None,
        }
    }
}

fn priority(d: &Detection) -> (Confidence, u32, u32) {
    (d.confidence, d.rect.y, d.rect.x)
}

fn step(current: Option<usize>, len: usize, back: bool) -> usize {
    match (current, back) {
        (Some(0) | None, true) => len - 1,
        (Some(i), true) => i - 1,
        (Some(i), false) => (i + 1) % len,
        (None, false) => 0,
    }
}

fn ordered(boxes: &[Detection]) -> Vec<usize> {
    let mut order: Vec<_> = (0..boxes.len()).collect();
    order.sort_by_key(|&i| priority(&boxes[i]));
    order
}

fn framing(rect: BBox, dims: (u32, u32), fit: (f32, f32, f32)) -> (f32, (f32, f32)) {
    let (w, h, scale) = fit;
    let zoom = (w * 0.72 / (rect.width.max(1) as f32 * scale))
        .min(h * 0.48 / (rect.height.max(1) as f32 * scale))
        .clamp(1.0, 4.0);
    let offset = |extent: u32, origin: u32, length: u32| {
        (extent as f32 * 0.5 - (origin as f32 + length as f32 * 0.5)) * zoom * scale
    };
    (
        zoom,
        (
            offset(dims.0, rect.x, rect.width),
            offset(dims.1, rect.y, rect.height),
        ),
    )
}

fn check_png(
    engine: &OcrEngineHandle,
    image: &RgbImage,
    boxes: &[Detection],
    config: &AppConfig,
) -> anyhow::Result<Vec<Detection>> {
    // PNG encoding is lossless RGB8 -> RGB8; scanning the rendered RGB directly avoids a
    // redundant ~300-600ms deflate + inflate round-trip while inspecting the exact exported pixels.
    let rendered = crate::worker::render_redacted_rgb(image, boxes, config.style);
    Ok(engine.scan(&rendered, config)?.detections)
}

impl AshFadeWorkspace {
    pub(super) fn exit_active_review(&mut self, cx: &mut Context<Self>) {
        if self.review.active() {
            self.finish_review(cx);
        }
    }

    pub(super) fn finish_review(&mut self, cx: &mut Context<Self>) {
        self.review.reset();
        self.hovered_detection = None;
        self.handle_zoom_reset(cx);
    }

    fn focus_finding(&mut self, rect: BBox, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.session else { return };
        let dims = s.original.dimensions();
        (self.zoom, self.pan) = framing(rect, dims, Self::compute_fit_rect(dims.0, dims.1, window));
        self.show_overlays = true;
        self.hovered_detection = None;
        cx.notify();
    }

    fn navigate(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.session else { return };
        let rect = if let Check::Results(items, i) = &mut self.review.check
            && !items.is_empty()
        {
            *i = step(Some(*i), items.len(), back);
            items[*i].detection.rect
        } else {
            if s.detections.is_empty() || matches!(self.review.check, Check::Running) {
                return;
            }
            let order = ordered(&s.detections);
            let pos = self
                .review
                .selected
                .and_then(|idx| order.iter().position(|&i| i == idx));
            let idx = order[step(pos, order.len(), back)];
            self.review.invalidate();
            self.review.selected = Some(idx);
            s.detections[idx].rect
        };
        self.focus_finding(rect, window, cx);
    }

    fn start_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.session else { return };
        if self.scan.export_error(false).is_some() || matches!(self.review.check, Check::Running) {
            return;
        }
        let original = Arc::clone(&s.original);
        let boxes = s.detections.clone();
        let config = self.config.clone();
        let engine = self.engine.clone();
        self.finish_review(cx);
        self.handle_set_view_mode(ViewMode::Redacted, window, cx);
        self.review.check = Check::Running;
        let revision = self.review.revision;
        self.review.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    check_png(&engine, &original, &boxes, &config)
                        .map(|found| review_items(&boxes, found))
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if !view.review.complete(revision, result) {
                    return;
                }
                if let Some(d) = view.review.residual() {
                    view.focus_finding(d.detection.rect, window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn review_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session.is_none()
            || self.view_mode == ViewMode::Split
            || self.drag_selection.is_some()
            || self.edit_drag.is_some()
            || self.pan_drag.is_some()
            || self.scan.export_error(false).is_some()
        {
            return false;
        }
        match key {
            "k" | "j" => self.navigate(key == "k", window, cx),
            "v" => self.start_check(window, cx),
            "x" => {
                if let Some(item) = self.review.residual() {
                    let Some(s) = &mut self.session else {
                        return false;
                    };
                    if let Some(i) = item.skipped {
                        s.checkpoint();
                        s.set_enabled(i, true);
                    } else {
                        s.add_manual(item.detection.rect);
                    }
                    // Keep remaining check results intact instead of wiping items 2..N.
                    let next_rect = self.review.resolve_current();
                    self.rebuild_redacted_preview_preserving_review(window, cx);
                    if let Some(rect) = next_rect {
                        self.focus_finding(rect, window, cx);
                    }
                    self.show_toast(
                        "Region hidden · Press V to recheck after edits",
                        false,
                        window,
                        cx,
                    );
                } else if let Some(i) = self.review.selected {
                    self.handle_toggle_detection(i, window, cx);
                }
            }
            "a" => {
                if let Some(i) = self.review.selected
                    && let Some(s) = self.session.as_mut()
                    && s.identifier(i).is_some()
                {
                    let count = s.hide_all(i, self.config.padding_px);
                    if count != 0 {
                        self.rebuild_redacted_preview(window, cx);
                    }
                    let msg = if count == 0 {
                        "All exact OCR matches already covered".into()
                    } else {
                        format!("Additional regions hidden · {count}")
                    };
                    self.show_toast(msg, false, window, cx);
                }
            }
            "done" => self.finish_review(cx),
            _ => return false,
        }
        true
    }

    pub(super) fn check_overlay(&self, scale: f32, pal: &Palette) -> Option<AnyElement> {
        if !self.show_overlays {
            return None;
        }
        let b = self.review.residual()?.detection.rect;
        Some(
            div()
                .absolute()
                .left(px(b.x as f32 * scale))
                .top(px(b.y as f32 * scale))
                .w(px(b.width as f32 * scale))
                .h(px(b.height as f32 * scale))
                .rounded(px(4.0))
                .border_2()
                .border_color(pal.accent)
                .bg(gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.2))
                .shadow(Palette::detection_box_shadows(true))
                .into_any_element(),
        )
    }

    fn review_title(&self, s: &LoadedImage, selected: Option<&Detection>) -> String {
        match &self.review.check {
            Check::Running => "Checking rendered PNG…".to_owned(),
            Check::Edited => "Image edited · Press V to check again".into(),
            Check::Failed => "PNG check failed · Review manually".into(),
            Check::Results(items, _) if items.is_empty() => {
                "No matches on recheck · OCR can miss text".into()
            }
            Check::Results(items, i) => format!(
                "{}  {} / {}   ·   {}",
                if items[*i].skipped.is_some() {
                    "Skipped in original"
                } else {
                    "Possible PNG match"
                },
                i + 1,
                items.len(),
                items[*i].detection.kind.chip_label()
            ),
            Check::Idle => {
                if let Some(idx) = self.review.selected
                    && let Some(d) = selected
                {
                    let order = ordered(&s.detections);
                    let pos = order.iter().position(|&i| i == idx).unwrap_or(0);
                    format!(
                        "{} / {}   ·   {}   ·   {} confidence",
                        pos + 1,
                        order.len(),
                        d.kind.chip_label(),
                        Self::confidence_label(d.confidence)
                    )
                } else if s.detections.is_empty() {
                    "No findings · Review visually".into()
                } else {
                    "Review".into()
                }
            }
        }
    }
    fn render_review_button(
        key: &'static str,
        label: &'static str,
        hint: &'static str,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let is_primary = key == "v";
        div()
            .id(key)
            .role(gpui::Role::Button)
            .aria_label(label)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(26.))
            .px_2p5()
            .rounded(px(6.))
            .bg(if is_primary {
                pal.accent_bg
            } else {
                pal.bg_surface
            })
            .border_1()
            .border_color(if is_primary {
                pal.accent_border
            } else {
                pal.border_default
            })
            .text_color(if is_primary {
                pal.accent_text
            } else {
                pal.text_primary
            })
            .font_weight(if is_primary {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .hover(move |el| {
                if is_primary {
                    el.bg(pal.accent_bg).border_color(pal.accent)
                } else {
                    el.bg(pal.bg_hover).border_color(pal.border_strong)
                }
            })
            .child(label)
            .child(Self::render_kbd(hint, pal))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.review_key(key, window, cx);
            }))
    }

    pub(super) fn render_review(
        &self,
        s: &LoadedImage,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        // Hide the Guided Review toolbar until the user activates review (`J`/`K`) or
        // `Check PNG` (`V`), keeping the editor canvas clean and spacious by default.
        if !self.review.active()
            || self.view_mode == ViewMode::Split
            || self.scan.export_error(false).is_some()
        {
            return div().into_any_element();
        }
        let residual = self.review.residual();
        let selected = self.review.selected.and_then(|i| s.detections.get(i));
        let title = self.review_title(s, selected);
        let nav = residual.is_some()
            || (matches!(self.review.check, Check::Idle) && !s.detections.is_empty());
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_5()
            .flex_wrap()
            .py_2()
            .flex_shrink_0()
            .bg(pal.bg_chrome)
            .border_t_1()
            .border_color(pal.border_subtle)
            .text_size(px(11.5))
            .text_color(pal.text_secondary)
            .whitespace_nowrap()
            .child(icon(icon_paths::CAPTURE, 13.5, pal.accent))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child(title),
            )
            .when(nav, |el| {
                el.child(Self::render_review_button("k", "Previous", "K", pal, cx))
                    .child(Self::render_review_button("j", "Next", "J", pal, cx))
            })
            .when_some(selected, |el, d| {
                el.child(Self::render_review_button(
                    "x",
                    if d.enabled { "Skip" } else { "Hide" },
                    "X",
                    pal,
                    cx,
                ))
            })
            .when(
                self.review.selected.and_then(|i| s.identifier(i)).is_some(),
                |el| {
                    el.child(Self::render_review_button(
                        "a",
                        "Hide all matches",
                        "A",
                        pal,
                        cx,
                    ))
                },
            )
            .when_some(residual, |el, item| {
                el.child(Self::render_review_button(
                    "x",
                    if item.skipped.is_some() {
                        "Hide"
                    } else {
                        "Add box"
                    },
                    "X",
                    pal,
                    cx,
                ))
            })
            .child(div().flex_1())
            .when(self.review.active(), |el| {
                el.child(Self::render_review_button("done", "Done", "Esc", pal, cx))
            })
            .when(!matches!(self.review.check, Check::Running), |el| {
                el.child(Self::render_review_button("v", "Check PNG", "V", pal, cx))
            })
            .with_spring(
                "review-bar-enter",
                SpringAnimation::new(SPRING_POP).to(1.0_f32).from(0.0_f32),
                |el, t| el.opacity(t.clamp(0.0, 1.0)),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
pub(super) struct EditDrag {
    pub(super) index: usize,
    pub(super) rect: BBox,
    original: BBox,
    corner: Option<(bool, bool)>,
    start: Point<Pixels>,
    scale: (f32, f32),
    dims: (u32, u32),
    moved: bool,
}

impl EditDrag {
    pub(super) fn update(&mut self, pos: Point<Pixels>) {
        let dx = f32::from(pos.x - self.start.x);
        let dy = f32::from(pos.y - self.start.y);
        self.moved |= dx.abs().max(dy.abs()) >= 3.0;
        if !self.moved {
            return;
        }
        let (dx, dy) = (
            (dx * self.scale.0).round() as i32,
            (dy * self.scale.1).round() as i32,
        );
        let bounds = self.original;
        let (width, height) = self.dims;
        self.rect = if let Some((right, bottom)) = self.corner {
            let min_w = bounds.width.clamp(1, 6);
            let min_h = bounds.height.clamp(1, 6);
            let x = if right {
                bounds.x.min(width.saturating_sub(1))
            } else {
                bounds
                    .x
                    .saturating_add_signed(dx)
                    .min(bounds.right().saturating_sub(min_w))
            };
            let y = if bottom {
                bounds.y.min(height.saturating_sub(1))
            } else {
                bounds
                    .y
                    .saturating_add_signed(dy)
                    .min(bounds.bottom().saturating_sub(min_h))
            };
            let r = if right {
                let lo = bounds.x.saturating_add(min_w).min(width);
                bounds.right().saturating_add_signed(dx).clamp(lo, width)
            } else {
                bounds.right().min(width)
            };
            let bot = if bottom {
                let lo = bounds.y.saturating_add(min_h).min(height);
                bounds.bottom().saturating_add_signed(dy).clamp(lo, height)
            } else {
                bounds.bottom().min(height)
            };
            BBox::new(
                x,
                y,
                r.saturating_sub(x).max(1),
                bot.saturating_sub(y).max(1),
            )
        } else {
            BBox::new(
                bounds
                    .x
                    .saturating_add_signed(dx)
                    .min(width.saturating_sub(bounds.width)),
                bounds
                    .y
                    .saturating_add_signed(dy)
                    .min(height.saturating_sub(bounds.height)),
                bounds.width,
                bounds.height,
            )
        };
    }
}

impl AshFadeWorkspace {
    pub(super) fn begin_edit(
        &mut self,
        index: usize,
        corner: Option<(bool, bool)>,
        start: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.pan_drag.is_some() {
            return;
        }
        let (Some(session), Some(bounds)) = (&self.session, self.image_bounds.get()) else {
            return;
        };
        let Some(d) = session
            .detections
            .get(index)
            .filter(|_| index >= session.automatic_len)
        else {
            return;
        };
        let dims = session.original.dimensions();
        self.edit_drag = Some(EditDrag {
            index,
            original: d.rect,
            rect: d.rect,
            corner,
            start,
            dims,
            moved: false,
            scale: (
                dims.0 as f32 / f32::from(bounds.size.width).max(1.),
                dims.1 as f32 / f32::from(bounds.size.height).max(1.),
            ),
        });
        cx.notify();
    }

    pub(super) fn commit_drag(
        &mut self,
        drag: EditDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.session.as_mut()
            && session
                .detections
                .get(drag.index)
                .is_some_and(|d| drag.index >= session.automatic_len && d.rect == drag.original)
        {
            if drag.rect != drag.original {
                session.change_manual(drag.index, Some(drag.rect));
                self.rebuild_redacted_preview(window, cx);
            } else if !drag.moved && drag.corner.is_none() {
                self.handle_toggle_detection(drag.index, window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn resize_handles(
        index: usize,
        width: f32,
        height: f32,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        // Hide corner handles on very small boxes so they never swallow move/toggle clicks.
        if width < 20.0 || height < 20.0 {
            return Vec::new();
        }
        [(false, false), (true, false), (true, true), (false, true)]
            .into_iter()
            .enumerate()
            .map(|(n, (r, b))| {
                div()
                    .id(("resize", index * 4 + n))
                    .absolute()
                    .left(px(if r { width - 4.5 } else { -4.5 }))
                    .top(px(if b { height - 4.5 } else { -4.5 }))
                    .size(px(9.))
                    .rounded(px(2.5))
                    .border_1()
                    .border_color(pal.accent)
                    .bg(rgb(0x00ff_ffff))
                    .shadow(pal.thumb_shadows())
                    .cursor(if r == b {
                        gpui::CursorStyle::ResizeUpLeftDownRight
                    } else {
                        gpui::CursorStyle::ResizeUpRightDownLeft
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.begin_edit(index, Some((r, b)), e.position, cx);
                        }),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(confidence: Confidence, x: u32, y: u32) -> Detection {
        Detection {
            rect: BBox::new(x, y, 20, 10),
            kind: SecretKind::Token,
            confidence,
            enabled: true,
            reason: String::new(),
        }
    }

    #[test]
    fn review_prioritizes_uncertain_then_reading_order_and_wraps_both_ways() {
        let mut boxes = vec![
            finding(Confidence::High, 0, 0),
            finding(Confidence::Low, 0, 30),
            finding(Confidence::Medium, 20, 10),
            finding(Confidence::Low, 50, 5),
            finding(Confidence::Low, 5, 5),
        ];
        boxes[3].enabled = false;
        assert_eq!(ordered(&boxes), vec![4, 3, 1, 2, 0]);
        assert_eq!(step(None, 5, false), 0);
        assert_eq!(step(None, 5, true), 4);
        assert_eq!(step(Some(4), 5, false), 0);
        assert_eq!(step(Some(0), 5, true), 4);
        assert_eq!(step(Some(0), 1, true), 0);
        assert_eq!(step(Some(0), 1, false), 0);
    }

    #[test]
    fn framing_centers_edge_boxes_at_fit_scale_and_clamps_zoom() {
        for (x, y) in [(0, 0), (980, 490), (490, 245)] {
            let (z, (dx, dy)) = framing(BBox::new(x, y, 20, 10), (1000, 500), (500., 250., 0.5));
            assert!((z - 4.).abs() < f32::EPSILON);
            assert!(((x as f32 + 10. - 500.) * 0.5 * z + dx).abs() < 0.1);
            assert!(((y as f32 + 5. - 250.) * 0.5 * z + dy).abs() < 0.1);
        }
        let (z, _) = framing(BBox::new(0, 0, 1000, 500), (1000, 500), (500., 250., 0.5));
        assert!((z - 1.).abs() < f32::EPSILON);
    }

    fn drag(corner: Option<(bool, bool)>) -> EditDrag {
        let rect = BBox::new(10, 20, 30, 40);
        EditDrag {
            index: 0,
            original: rect,
            rect,
            corner,
            start: point(px(0.), px(0.)),
            scale: (2., 0.5),
            dims: (100, 80),
            moved: false,
        }
    }

    #[test]
    fn move_ignores_click_jitter_and_clamps_in_image_pixels_without_drift() {
        let mut d = drag(None);
        d.update(point(px(2.), px(-2.)));
        assert!(!d.moved);
        assert_eq!(d.rect, d.original);
        d.update(point(px(200.), px(-200.)));
        assert_eq!(d.rect, BBox::new(70, 0, 30, 40));
        d.update(point(px(-200.), px(200.)));
        assert_eq!(d.rect, BBox::new(0, 40, 30, 40));
        d.update(point(px(4.), px(4.)));
        assert_eq!(d.rect, BBox::new(18, 22, 30, 40));
        d.update(d.start);
        assert!(d.moved);
        assert_eq!(d.rect, d.original);
    }

    #[test]
    fn every_corner_keeps_its_opposite_anchor_and_a_nonempty_region() {
        for right in [false, true] {
            for bottom in [false, true] {
                let mut d = drag(Some((right, bottom)));
                let x = if right { 300. } else { -300. };
                let y = if bottom { 300. } else { -300. };
                d.update(point(px(x), px(y)));
                assert_eq!(d.rect.x, if right { 10 } else { 0 });
                assert_eq!(d.rect.y, if bottom { 20 } else { 0 });
                assert_eq!(d.rect.right(), if right { 100 } else { 40 });
                assert_eq!(d.rect.bottom(), if bottom { 80 } else { 60 });
                d.update(point(px(-x), px(-y)));
                assert_eq!(d.rect.width, 6);
                assert_eq!(d.rect.height, 6);
                assert_eq!(d.rect.x, if right { 10 } else { 34 });
                assert_eq!(d.rect.y, if bottom { 20 } else { 54 });
            }
        }
    }

    #[test]
    fn stale_and_duplicate_checks_cannot_replace_current_findings() {
        let mut review = Review {
            check: Check::Running,
            ..Review::default()
        };
        let old = review.revision;
        review.reset();
        assert!(!review.active());
        review.check = Check::Running;
        assert!(!review.complete(old, Ok(vec![])));
        let low = finding(Confidence::Low, 10, 20);
        assert!(review.complete(
            review.revision,
            Ok(review_items(
                &[],
                vec![finding(Confidence::High, 0, 0), low.clone()]
            ))
        ));
        assert!(!review.complete(review.revision, Ok(vec![])));
        assert_eq!(review.residual().map(|item| &item.detection), Some(&low));
        review.invalidate();
        assert!(review.residual().is_none());
    }

    #[test]
    fn resolving_last_item_requires_a_new_check_before_reporting_no_matches() {
        let mut review = Review {
            check: Check::Running,
            ..Review::default()
        };
        let items = review_items(
            &[],
            vec![
                finding(Confidence::High, 0, 0),
                finding(Confidence::High, 20, 0),
            ],
        );
        assert!(review.complete(review.revision, Ok(items)));
        assert!(review.resolve_current().is_some());
        assert!(review.resolve_current().is_none());
        assert!(matches!(review.check, Check::Edited));
        assert!(review.active());
    }

    #[test]
    fn failed_recheck_is_distinct_from_no_matches() {
        let mut review = Review {
            check: Check::Running,
            ..Review::default()
        };
        assert!(review.complete(review.revision, Err(anyhow::anyhow!("synthetic failure"))));
        assert!(matches!(review.check, Check::Failed));
        review.invalidate();
        review.check = Check::Running;
        assert!(review.complete(review.revision, Ok(vec![])));
        assert!(matches!(review.check,Check::Results(ref v,0) if v.is_empty()));
    }

    #[test]
    fn source_skip_is_distinct_from_a_png_match_and_disappears_when_covered() {
        let mut skipped = finding(Confidence::High, 10, 20);
        skipped.enabled = false;
        let source = [skipped.clone()];
        let items = review_items(&source, vec![]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].skipped, Some(0));
        let found = finding(Confidence::Medium, 11, 21);
        let full = found.rect.union(skipped.rect);
        let items = review_items(&source, vec![found]);
        assert_eq!(items[0].detection.rect, full);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].skipped, None);
        let covered = Detection {
            kind: SecretKind::Manual,
            enabled: true,
            ..skipped.clone()
        };
        assert_eq!(review_items(&[skipped, covered], vec![]).len(), 0);
    }

    #[test]
    fn recheck_surfaces_skipped_sample_email_and_verifies_all_four_styles() {
        let image = image::load_from_memory(SAMPLE_DEMO_PNG)
            .unwrap()
            .into_rgb8();
        let engine = OcrEngineHandle::default();
        let mut config = AppConfig {
            ocr_engine: crate::config::OcrEngineKind::Ocrs,
            ..AppConfig::default()
        };
        let mut boxes = engine.scan(&image, &config).unwrap().detections;
        boxes
            .iter_mut()
            .find(|d| d.kind == SecretKind::Email)
            .unwrap()
            .enabled = false;
        let matches = check_png(&engine, &image, &boxes, &config).unwrap();
        let items = review_items(&boxes, matches);
        let email = items
            .iter()
            .find(|item| item.detection.kind == SecretKind::Email)
            .unwrap();
        if let Some(i) = email.skipped {
            boxes[i].enabled = true;
        } else {
            boxes.push(Detection {
                kind: SecretKind::Manual,
                ..email.detection.clone()
            });
        }
        for style in [
            RedactionStyle::Blur,
            RedactionStyle::Pixelate,
            RedactionStyle::Solid,
            RedactionStyle::Label,
        ] {
            config.style = style;
            let residuals = check_png(&engine, &image, &boxes, &config).unwrap();
            assert!(
                !residuals.iter().any(|d| d.kind == SecretKind::Email),
                "{style:?}"
            );
        }
    }

    #[test]
    fn actual_png_recheck_sees_skipped_qr_and_respects_detector_settings() {
        let image = image::load_from_memory(include_bytes!(
            "../../../ashfade-ocr/tests/fixtures/twofa_qr_modal_fake.png"
        ))
        .unwrap()
        .into_rgb8();
        let original = image.clone();
        let engine = OcrEngineHandle::default();
        let mut config = AppConfig {
            ocr_engine: crate::config::OcrEngineKind::Ocrs,
            ..AppConfig::default()
        };
        let mut boxes = engine.scan(&image, &config).unwrap().detections;
        let qr = |d: &Detection| d.kind == SecretKind::QrCode;
        let check = |boxes: &[Detection], config: &AppConfig| {
            check_png(&engine, &image, boxes, config)
                .unwrap()
                .iter()
                .any(qr)
        };
        assert!(!check(&boxes, &config));
        boxes.iter_mut().find(|d| qr(d)).unwrap().enabled = false;
        assert!(check(&boxes, &config));
        config.detect_qr_codes = false;
        assert!(!check(&boxes, &config));
        assert_eq!(image, original);
    }
}
