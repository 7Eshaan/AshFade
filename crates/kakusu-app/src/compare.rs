//! Native Split preview. Only the clip and controls animate. The two GPU textures
//! stay registered to the same bounds and never participate in export.

use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnimationExt, Bounds, BoxShadow, ContentMask, PathBuilder, Pixels, RenderImage,
    SpringAnimation, SpringConfig, SpringState, Window, canvas, div, point, prelude::*, px, rgba,
};

use crate::icons::{icon, paths};
use crate::theme::Palette;

const ENDS: SpringConfig = SpringConfig::new(620.0, 44.0, 1.0);
const FLICK_SPEED: f32 = 2.5; // image widths per second

struct Drag {
    last: f32,
    time: Instant,
    speed: f32,
}

/// All coordinates are fractions of the image width until paint time.
pub(crate) struct Compare {
    position: f32,
    target: Option<f32>,
    ends: SpringState,
    last_frame: Option<Instant>,
    drag: Option<Drag>,
    pub(crate) hovered: bool,
}

impl Default for Compare {
    fn default() -> Self {
        Self {
            position: 0.5,
            target: None,
            ends: SpringState {
                position: 0.5,
                velocity: 0.0,
            },
            last_frame: None,
            drag: None,
            hovered: false,
        }
    }
}

impl Compare {
    pub(crate) const fn held(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn percent(&self) -> f64 {
        f64::from((self.position * 100.0).round())
    }

    pub(crate) fn press(&mut self, at: f32, now: Instant) {
        self.drag = Some(Drag {
            last: at,
            time: now,
            speed: 0.0,
        });
        self.target = Some(at);
        self.last_frame.get_or_insert(now);
    }

    pub(crate) fn move_to(&mut self, at: f32, now: Instant) {
        if let Some(drag) = &mut self.drag {
            let dt = now.duration_since(drag.time).as_secs_f32().max(0.001);
            // Desktop mouse events can arrive in bursts. Smooth over one frame so
            // the last couple of pixels of a slow drag cannot trigger a flick.
            let speed = (at - drag.last) / dt;
            drag.speed += (speed - drag.speed) * (1.0 - (-dt / 0.016).exp());
            drag.last = at;
            drag.time = now;
            self.target = None;
            self.position = at;
            self.last_frame.get_or_insert(now);
        }
    }

    pub(crate) fn release(&mut self, now: Instant) {
        // A quick movement followed by a pause is a precise placement, not a flick.
        if let Some(drag) = self.drag.take()
            && now.duration_since(drag.time).as_millis() < 80
            && drag.speed.abs() > FLICK_SPEED
        {
            self.target = Some(if drag.speed > 0.0 { 1.0 } else { 0.0 });
            self.last_frame.get_or_insert(now);
        }
    }

    pub(crate) fn nudge(&mut self, step: f32) {
        if !self.held() {
            self.target = Some((self.target.unwrap_or(self.position) + step).clamp(0.0, 1.0));
            self.last_frame.get_or_insert_with(Instant::now);
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.drag = None;
        self.target = None;
        self.hovered = false;
        self.settle();
    }

    fn settle(&mut self) {
        self.ends = SpringState {
            position: self.position,
            velocity: 0.0,
        };
        self.last_frame = None;
    }

    /// Return true only while another display frame is needed.
    pub(crate) fn advance(&mut self, now: Instant, reduce_motion: bool) -> bool {
        let Some(prev) = self.last_frame else {
            return false;
        };
        let dt = now.saturating_duration_since(prev).as_secs_f32().min(0.033);
        self.last_frame = Some(now);
        if let Some(target) = self.target {
            self.position += (target - self.position) * (1.0 - 0.0004_f32.powf(dt));
            if reduce_motion || (target - self.position).abs() < 0.0005 {
                self.position = target;
                self.target = None;
            }
        }
        // GPUI's analytic spring keeps the response consistent across refresh rates.
        self.ends = ENDS.step(self.ends, self.position, dt);
        if reduce_motion
            || (self.target.is_none()
                && (self.position - self.ends.position).abs() < 0.0006
                && self.ends.velocity.abs() < 0.002)
        {
            self.settle();
            return false;
        }
        true
    }

    pub(crate) fn overlay(
        &self,
        before: Arc<RenderImage>,
        after: Arc<RenderImage>,
        width: f32,
        height: f32,
        pal: &Palette,
    ) -> impl IntoElement {
        let accent = pal.accent;
        let ink = pal.accent_text;
        let position = self.position;
        let scale = if self.held() {
            0.9
        } else if self.hovered {
            1.08
        } else {
            1.0
        };
        let show_tags = width >= 200.0 && height >= 80.0;
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                let divider = Divider::new(position, f32::from(bounds.size.width));
                                if let Err(err) =
                                    divider.paint(bounds, &before, after, accent, window)
                                {
                                    tracing::warn!(?err, "failed to paint comparison preview");
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when(show_tags, |el| {
                        el.child(tag(div().left(px(12.0)), "Before", position >= 0.3))
                            .child(tag(div().right(px(12.0)), "After", position <= 0.7))
                    }),
            )
            // Render the circular grip outside `.overflow_hidden()` so it is never clipped in half
            // when dragged or flicked to 0% or 100%.
            .child(
                div()
                    .absolute()
                    .rounded_full()
                    .bg(accent)
                    .shadow(vec![
                        BoxShadow::new(px(0.0), px(2.0), rgba(0x1718_1a40).into())
                            .blur_radius(px(12.0)),
                    ])
                    .flex()
                    .items_center()
                    .justify_center()
                    .with_spring(
                        "compare-grip",
                        SpringAnimation::new(SpringConfig::new(450.0, 28.0, 1.0)).to(scale),
                        move |knob, s| {
                            let radius = 18.0 * s;
                            knob.left(px(position * width - radius))
                                .top(px(height * 0.5 - radius))
                                .size(px(radius * 2.0))
                                .child(icon(paths::SPLIT, 16.0 * s, ink))
                        },
                    ),
            )
    }
}

fn tag(pill: gpui::Div, label: &'static str, visible: bool) -> impl IntoElement {
    pill.absolute()
        .top(px(12.0))
        .px(px(12.0))
        .py(px(4.0))
        .rounded_full()
        .bg(rgba(0x1718_1a99))
        .text_color(rgba(0xffff_ffff))
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(label)
        .with_spring(
            label,
            SpringAnimation::new(SpringConfig::new(2500.0, 100.0, 1.0)).to(f32::from(visible)),
            gpui::Styled::opacity,
        )
}

#[derive(Clone, Copy)]
struct Divider {
    x: f32,
}

impl Divider {
    fn new(position: f32, width: f32) -> Self {
        Self {
            x: position * width,
        }
    }

    /// Single crisp vertical clip mask (at most 2 `paint_image` calls total per frame).
    fn clip_mask(self, bounds: Bounds<Pixels>, scale: f32) -> Option<Bounds<Pixels>> {
        let left = f32::from(bounds.left()) * scale;
        let edge_px = (left + self.x * scale).round();
        if edge_px <= left {
            return None;
        }
        let right = px(edge_px / scale).min(bounds.right());
        Some(Bounds::from_corners(
            point(bounds.left(), bounds.top()),
            point(right, bounds.bottom()),
        ))
    }

    fn paint(
        self,
        bounds: Bounds<Pixels>,
        before: &Arc<RenderImage>,
        after: Arc<RenderImage>,
        accent: gpui::Hsla,
        window: &mut Window,
    ) -> gpui::Result<()> {
        let corners = gpui::Corners::all(px(6.0));
        window.paint_image(bounds, bounds, corners, after, 0, false)?;
        if let Some(mask) = self.clip_mask(bounds, window.scale_factor()) {
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                window.paint_image(bounds, bounds, corners, Arc::clone(before), 0, false)
            })?;
        }

        let line_x = bounds.left() + px(self.x);
        for (width, alpha) in [(10.0, 0.08), (5.0, 0.18), (2.0, 1.0)] {
            let mut line = PathBuilder::stroke(px(width));
            line.move_to(point(line_x, bounds.top()));
            line.line_to(point(line_x, bounds.bottom()));
            window.paint_path(line.build()?, accent.opacity(alpha));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{Bounds, point, px, size};

    use super::{Compare, Divider};

    fn settle(compare: &mut Compare, mut now: Instant) {
        for _ in 0..150 {
            now += Duration::from_millis(10);
            if !compare.advance(now, false) {
                assert_eq!(compare.last_frame, None);
                assert_eq!(compare.target, None);
                assert_eq!(compare.ends.position, compare.position);
                return;
            }
        }
        panic!("comparison did not settle");
    }

    #[test]
    fn click_glides_then_drag_interrupts_and_stays_under_pointer() {
        let mut compare = Compare::default();
        let start = Instant::now();
        compare.press(0.8, start);
        compare.release(start);
        assert!(compare.advance(start + Duration::from_millis(16), false));
        assert!((0.5..0.8).contains(&compare.position));
        assert!(compare.ends.position < compare.position);
        compare.press(0.6, start + Duration::from_millis(20));
        let now = start + Duration::from_millis(120);
        compare.move_to(0.7, now);
        assert_eq!(compare.percent(), 70.0);
        compare.release(now);
        settle(&mut compare, now);
        assert_eq!(compare.percent(), 70.0);
    }

    #[test]
    fn quick_flick_goes_to_either_edge_but_a_pause_stops_it() {
        for (at, edge) in [(0.3, 0.0), (0.7, 100.0)] {
            for delay in [0, 100] {
                let mut compare = Compare::default();
                let start = Instant::now();
                compare.press(0.5, start);
                compare.move_to(at, start + Duration::from_millis(30));
                let release = start + Duration::from_millis(30 + delay);
                compare.release(release);
                settle(&mut compare, release);
                assert_eq!(
                    compare.percent(),
                    if delay == 0 {
                        edge
                    } else {
                        f64::from((at * 100.0).round())
                    }
                );
            }
        }
    }

    #[test]
    fn batched_small_movements_never_fling_the_handle() {
        let mut compare = Compare::default();
        let start = Instant::now();
        compare.press(0.5, start);
        for i in 1..=3 {
            compare.move_to(0.5 + i as f32 * 0.01, start + Duration::from_millis(i));
        }
        compare.release(start + Duration::from_millis(4));
        settle(&mut compare, start + Duration::from_millis(4));
        assert_eq!(compare.percent(), 53.0);
    }

    #[test]
    fn repeated_keys_accumulate_and_reduced_motion_snaps() {
        let mut compare = Compare::default();
        for _ in 0..3 {
            compare.nudge(-0.1);
        }
        assert!(!compare.advance(Instant::now(), true));
        assert_eq!(compare.percent(), 20.0);
        for _ in 0..10 {
            compare.nudge(0.1);
        }
        settle(&mut compare, Instant::now());
        assert_eq!(compare.percent(), 100.0);
        compare.press(0.4, Instant::now());
        compare.cancel();
        assert!(!compare.held());
        assert!(!compare.advance(Instant::now(), false));
        assert_eq!(compare.percent(), 100.0);
    }

    #[test]
    fn straight_clip_mask_aligns_to_device_pixels_and_endpoints() {
        let bounds = Bounds::new(point(px(-20.0), px(12.0)), size(px(360.0), px(240.0)));
        for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
            let mask = Divider::new(0.5, 360.0).clip_mask(bounds, scale).unwrap();
            assert_eq!(mask.top(), bounds.top());
            assert_eq!(mask.bottom(), bounds.bottom());
            assert!((f32::from(mask.right()) - 160.0).abs() * scale <= 0.501);
        }

        let narrow = Bounds::new(point(px(1.0), px(2.0)), size(px(4.0), px(100.0)));
        assert_eq!(Divider::new(0.0, 4.0).clip_mask(narrow, 2.0), None);
        assert_eq!(Divider::new(1.0, 4.0).clip_mask(narrow, 2.0), Some(narrow));
    }
}
