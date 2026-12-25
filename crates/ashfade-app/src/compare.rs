//! Native GPUI port of `beui.dev/components/motion/before-after-slider`.
//!
//! Physics & motion fidelity:
//! - `SPRING_GLIDE` (`k=700, c=50, m=0.5`): critically damped glide on click and keyboard input.
//! - `SPRING_MOUSE` (`k=200, c=15, m=0.3`): velocity-driven elastic rope bend (`BEND_SPEED = 2.5`
//!   widths/s, `BEND_MAX = 0.12` of frame height) — ends trail the handle in motion and wobble
//!   straight on settle.
//! - `SPRING_PRESS` (`k=500, c=30, m=0.6`): handle scale (`1.0 / 1.04 / 1.08`), stroke weight
//!   (`4.0->5.5` shadow, `2.0->3.5` core), and parting chevrons (`0 / 1.5 / 3.0 px`).
//! - First-view intro hint sweep (`±10%`, 1.6 s, 250 ms delay, `cubic-bezier(0.77, 0, 0.175, 1)`),
//!   immediately canceled by any pointer or keyboard interaction.
//! - Exact grab-point offset within `HANDLE_RADIUS` (20 px) so grabbing the handle never jumps.

use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnimationExt, Bounds, BoxShadow, ContentMask, PathBuilder, Pixels, RenderImage,
    SpringAnimation, SpringConfig, SpringState, Window, canvas, div, point, prelude::*, px, rgb,
    rgba,
};

use crate::icons::{icon, paths};
use crate::theme::Palette;

/// Critically damped glide spring (`beui` `SPRING_GLIDE`).
const SPRING_GLIDE: SpringConfig = SpringConfig::new(700.0, 50.0, 0.5);

/// Underdamped rope-bend spring (`beui` `SPRING_MOUSE`) — trails during motion and wobbles straight.
const SPRING_MOUSE: SpringConfig = SpringConfig::new(200.0, 15.0, 0.3);

/// Press feedback spring (`beui` `SPRING_PRESS`) for handle scale, stroke thickness, and chevrons.
const SPRING_PRESS: SpringConfig = SpringConfig::new(500.0, 30.0, 0.6);

/// Half the circular handle diameter (`40 px / 2`): grabbing inside preserves pointer offset.
const HANDLE_RADIUS: f32 = 20.0;

/// Divider speed (image widths per second, equivalent to 250 %/s) reaching full rope bend.
const BEND_SPEED: f32 = 2.5;

/// Maximum end trail as a fraction of frame height (`0.12`).
const BEND_MAX: f32 = 0.12;

/// First-view hint parameters (`±10%`, 250 ms delay, 1.6 s duration).
const HINT_REACH: f32 = 0.10;
const HINT_DELAY_SECS: f32 = 0.25;
const HINT_DURATION_SECS: f32 = 1.60;

/// Number of horizontal bands used to clip the `before` texture cleanly along the quadratic curve.
const CURVE_CLIP_BANDS: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum HintState {
    Pending,
    Running { started: Instant, origin: f32 },
    Done,
}

#[derive(Clone, Copy)]
struct Drag {
    /// Pointer offset from the divider center in logical px when grabbed on the handle.
    offset_px: f32,
}

/// Evaluates `cubic-bezier(0.77, 0.0, 0.175, 1.0)` (`EASE_IN_OUT` from `beui/lib/ease.ts`).
fn ease_in_out_beui(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // Solve B_x(t) = x with Newton-Raphson for p1x=0.77, p2x=0.175.
    let mut t = x;
    for _ in 0..6 {
        let u = 1.0 - t;
        let bx = 3.0 * u * u * t * 0.77 + 3.0 * u * t * t * 0.175 + t * t * t;
        let dbx = 3.0 * u * u * 0.77 + 6.0 * u * t * (0.175 - 0.77) + 3.0 * t * t * (1.0 - 0.175);
        if dbx.abs() < 1e-6 {
            break;
        }
        t = (t - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    // p1y = 0.0, p2y = 1.0 -> B_y(t) = 3*(1-t)*t^2 + t^3 = t^2 * (3 - 2t)
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates the 4-keyframe first-view hint sweep (`[from, right, left, from]` at `[0, 0.3, 0.7, 1]`).
fn eval_hint_position(origin: f32, elapsed_secs: f32) -> (f32, bool) {
    if elapsed_secs <= HINT_DELAY_SECS {
        return (origin, false);
    }
    let norm = (elapsed_secs - HINT_DELAY_SECS) / HINT_DURATION_SECS;
    if norm >= 1.0 {
        return (origin, true);
    }
    let right = (origin + HINT_REACH).min(1.0);
    let left = (origin - HINT_REACH).max(0.0);
    let pos = if norm < 0.3 {
        let k = ease_in_out_beui(norm / 0.3);
        origin + (right - origin) * k
    } else if norm < 0.7 {
        let k = ease_in_out_beui((norm - 0.3) / 0.4);
        right + (left - right) * k
    } else {
        let k = ease_in_out_beui((norm - 0.7) / 0.3);
        left + (origin - left) * k
    };
    (pos, false)
}

/// All normalized positions live in `0.0..=1.0` until paint time.
pub(crate) struct Compare {
    /// Committed logical value (never modified by the visual intro hint).
    committed: f32,
    /// Rendered visual position (tracks `committed` via direct drag, `SPRING_GLIDE`, or intro hint).
    pos: SpringState,
    /// When `Some`, `pos` glides toward the target via `SPRING_GLIDE`.
    glide_target: Option<f32>,
    /// Velocity-driven normalized rope bend (`-1.0..=1.0` target, can slightly overshoot).
    bend: SpringState,
    /// Animated stroke-weight blend (`0.0` rest -> `1.0` dragging) stepped with `SPRING_PRESS`.
    stroke_press: SpringState,
    /// Last displayed position for exact frame-rate-independent velocity measurement.
    prev_pos: f32,
    /// Smoothed visual velocity (image widths / sec).
    velocity: f32,
    last_frame: Option<Instant>,
    drag: Option<Drag>,
    hint: HintState,
    pub(crate) hovered: bool,
}

impl Default for Compare {
    fn default() -> Self {
        Self {
            committed: 0.5,
            pos: SpringState {
                position: 0.5,
                velocity: 0.0,
            },
            glide_target: None,
            bend: SpringState::default(),
            stroke_press: SpringState::default(),
            prev_pos: 0.5,
            velocity: 0.0,
            last_frame: None,
            drag: None,
            hint: HintState::Pending,
            hovered: false,
        }
    }
}

impl Compare {
    pub(crate) const fn held(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn percent(&self) -> f64 {
        f64::from((self.committed * 100.0).round())
    }

    /// Triggers the one-shot first-view hint sweep when entering Split mode (skipped on Reduce Motion).
    pub(crate) fn begin_hint_if_pending(&mut self, now: Instant, reduce_motion: bool) {
        if reduce_motion {
            self.hint = HintState::Done;
            return;
        }
        if self.hint == HintState::Pending && !self.held() && self.glide_target.is_none() {
            self.hint = HintState::Running {
                started: now,
                origin: self.committed,
            };
            self.last_frame.get_or_insert(now);
        }
    }

    fn stop_hint(&mut self) {
        if matches!(self.hint, HintState::Running { .. }) {
            self.pos.position = self.committed;
            self.pos.velocity = 0.0;
            self.prev_pos = self.committed;
        }
        self.hint = HintState::Done;
    }

    /// Pointer press on the stage (`pointer_x_px` relative to stage left, `width_px` stage width).
    /// Grabbing within `HANDLE_RADIUS` keeps pointer offset; clicking elsewhere glides smoothly.
    pub(crate) fn press_px(&mut self, pointer_x_px: f32, width_px: f32, now: Instant) {
        if width_px <= 0.0 {
            return;
        }
        self.stop_hint();
        let divider_px = self.pos.position * width_px;
        let delta = pointer_x_px - divider_px;
        let on_handle = delta.abs() <= HANDLE_RADIUS;
        let offset_px = if on_handle { delta } else { 0.0 };
        self.drag = Some(Drag { offset_px });
        if !on_handle {
            let target = (pointer_x_px / width_px).clamp(0.0, 1.0);
            self.committed = target;
            self.glide_target = Some(target);
        }
        self.last_frame.get_or_insert(now);
    }

    /// Pointer drag movement (`pointer_x_px` relative to stage left, `width_px` stage width).
    pub(crate) fn move_px(&mut self, pointer_x_px: f32, width_px: f32, now: Instant) {
        if width_px <= 0.0 {
            return;
        }
        if let Some(drag) = self.drag {
            let next = ((pointer_x_px - drag.offset_px) / width_px).clamp(0.0, 1.0);
            self.committed = next;
            self.glide_target = None;
            self.pos.position = next;
            self.pos.velocity = 0.0;
            self.last_frame.get_or_insert(now);
        }
    }

    pub(crate) fn release(&mut self, now: Instant) {
        if self.drag.take().is_some() {
            self.last_frame.get_or_insert(now);
        }
    }

    /// Relative keyboard nudge (`±0.01`, `±0.10`, etc.) gliding with `SPRING_GLIDE`.
    pub(crate) fn nudge(&mut self, step: f32) {
        if !self.held() {
            self.stop_hint();
            let next = (self.committed + step).clamp(0.0, 1.0);
            self.committed = next;
            self.glide_target = Some(next);
            self.last_frame.get_or_insert_with(Instant::now);
        }
    }

    /// Absolute keyboard jump (`Home` = 0.0, `End` = 1.0) gliding with `SPRING_GLIDE`.
    pub(crate) fn set_target(&mut self, target: f32) {
        if !self.held() {
            self.stop_hint();
            let next = target.clamp(0.0, 1.0);
            self.committed = next;
            self.glide_target = Some(next);
            self.last_frame.get_or_insert_with(Instant::now);
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.drag = None;
        self.glide_target = None;
        self.hovered = false;
        if matches!(self.hint, HintState::Running { .. }) {
            self.hint = HintState::Pending;
            self.pos.position = self.committed;
            self.pos.velocity = 0.0;
            self.prev_pos = self.committed;
        }
        self.settle();
    }

    fn settle(&mut self) {
        self.pos.velocity = 0.0;
        self.prev_pos = self.pos.position;
        self.velocity = 0.0;
        self.bend = SpringState::default();
        self.stroke_press = SpringState {
            position: f32::from(self.held()),
            velocity: 0.0,
        };
        self.last_frame = None;
    }

    /// Advances glide, intro hint, rope bend, and stroke thickness springs.
    /// Returns `true` only while another display frame is needed (0 Hz when settled).
    pub(crate) fn advance(&mut self, now: Instant, reduce_motion: bool) -> bool {
        let Some(prev) = self.last_frame else {
            return false;
        };
        let dt = now.saturating_duration_since(prev).as_secs_f32().min(0.033);
        self.last_frame = Some(now);

        if reduce_motion {
            self.stop_hint();
            if let Some(target) = self.glide_target.take() {
                self.pos.position = target;
            }
            self.settle();
            return false;
        }

        // 1. Advance hint sweep OR click/key glide spring.
        let mut hint_active = false;
        if let HintState::Running { started, origin } = self.hint {
            let elapsed = now.saturating_duration_since(started).as_secs_f32();
            let (p, done) = eval_hint_position(origin, elapsed);
            self.pos.position = p;
            if done {
                self.hint = HintState::Done;
            } else {
                hint_active = true;
            }
        } else if let Some(target) = self.glide_target {
            self.pos = SPRING_GLIDE.step(self.pos, target, dt);
            if SPRING_GLIDE.is_settled(self.pos, target, 0.0005) {
                self.pos = SpringState {
                    position: target,
                    velocity: 0.0,
                };
                self.glide_target = None;
            }
        }

        // 2. Measure visual velocity (covering drags, glides, and intro hint alike) and drive
        //    the `SPRING_MOUSE` rope-bend spring.
        if dt > 0.0005 {
            let inst_vel = (self.pos.position - self.prev_pos) / dt;
            let smooth = 1.0 - (-dt / 0.018).exp();
            self.velocity += (inst_vel - self.velocity) * smooth;
            self.prev_pos = self.pos.position;
        }
        let pull = (self.velocity / BEND_SPEED).clamp(-1.0, 1.0);
        self.bend = SPRING_MOUSE.step(self.bend, pull, dt);

        // 3. Animate stroke thickness (`SPRING_PRESS`: 0 rest <-> 1 dragging).
        let press_target = f32::from(self.held());
        self.stroke_press = SPRING_PRESS.step(self.stroke_press, press_target, dt);

        // Settle cleanly once all springs and motion have come to rest.
        let bend_settled =
            self.velocity.abs() < 0.01 && SPRING_MOUSE.is_settled(self.bend, 0.0, 0.0015);
        let stroke_settled = SPRING_PRESS.is_settled(self.stroke_press, press_target, 0.002);
        if !hint_active
            && self.glide_target.is_none()
            && !self.held()
            && bend_settled
            && stroke_settled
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
        let position = self.pos.position;
        let bend = self.bend.position;
        let stroke_t = self.stroke_press.position.clamp(0.0, 1.3);
        let held = self.held();
        let hovered = self.hovered;
        let accent = pal.accent;

        let handle_scale = if held {
            1.08
        } else if hovered {
            1.04
        } else {
            1.0
        };
        let chevron_split = if held {
            3.0_f32
        } else if hovered {
            1.5_f32
        } else {
            0.0_f32
        };

        let show_tags = width >= 200.0 && height >= 80.0;
        let before_opacity = ((position - 0.08) / (0.22 - 0.08)).clamp(0.0, 1.0);
        let after_opacity = ((0.92 - position) / (0.92 - 0.78)).clamp(0.0, 1.0);

        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .rounded(px(8.0))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                let divider = CurvedDivider::new(
                                    position,
                                    bend,
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                if let Err(err) =
                                    divider.paint(bounds, &before, after, stroke_t, accent, window)
                                {
                                    tracing::warn!(?err, "failed to paint comparison preview");
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when(show_tags, |el| {
                        el.child(tag(div().left(px(12.0)), "Before", before_opacity))
                            .child(tag(div().right(px(12.0)), "After", after_opacity))
                    }),
            )
            .child(render_handle(
                position,
                width,
                height,
                handle_scale,
                chevron_split,
                accent,
                held || hovered,
            ))
    }
}

fn render_handle(
    position: f32,
    width: f32,
    height: f32,
    handle_scale: f32,
    chevron_split: f32,
    accent: gpui::Hsla,
    active: bool,
) -> impl IntoElement {
    let mut shadows = vec![
        BoxShadow::new(px(0.0), px(4.0), rgba(0x0000_0088).into()).blur_radius(px(14.0)),
        BoxShadow::new(px(0.0), px(1.0), rgba(0x0000_0054).into()).blur_radius(px(3.0)),
    ];
    if active {
        shadows.push(
            BoxShadow::new(px(0.0), px(0.0), accent.opacity(0.38))
                .blur_radius(px(12.0))
                .spread_radius(px(1.0)),
        );
    }

    div()
        .absolute()
        .rounded_full()
        .bg(rgb(0x0005_0505))
        .border_1()
        .border_color(if active { accent } else { accent.opacity(0.84) })
        .shadow(shadows)
        .flex()
        .items_center()
        .justify_center()
        .with_spring(
            "compare-grip-scale",
            SpringAnimation::new(SPRING_PRESS).to(handle_scale),
            move |knob, s| {
                let radius = HANDLE_RADIUS * s;
                knob.left(px(position * width - radius))
                    .top(px(height * 0.5 - radius))
                    .size(px(radius * 2.0))
                    .child(div().flex().items_center().justify_center().with_spring(
                        "compare-chevron-split",
                        SpringAnimation::new(SPRING_PRESS).to(chevron_split),
                        move |row, split| {
                            let ink: gpui::Hsla = rgb(0x00ff_ffff).into();
                            let gap = (split * 2.0 - 4.0).max(-5.0);
                            row.child(div().mr(px(gap * 0.5)).child(icon(
                                paths::CHEVRON_LEFT,
                                13.5,
                                ink,
                            )))
                            .child(
                                div().ml(px(gap * 0.5)).child(icon(
                                    paths::CHEVRON_RIGHT,
                                    13.5,
                                    ink,
                                )),
                            )
                        },
                    ))
            },
        )
}

fn tag(pill: gpui::Div, label: &'static str, opacity: f32) -> impl IntoElement {
    pill.absolute()
        .top(px(12.0))
        .px(px(10.0))
        .h(px(24.0))
        .rounded_full()
        .bg(rgba(0x0a0a_0ac0))
        .border_1()
        .border_color(rgba(0xffff_ff22))
        .flex()
        .items_center()
        .text_color(rgb(0x00ff_ffff))
        .text_size(px(11.5))
        .font_weight(gpui::FontWeight::MEDIUM)
        .opacity(opacity)
        .child(label)
}

#[derive(Clone, Copy)]
struct CurvedDivider {
    middle: f32,
    trail: f32,
    width: f32,
    height: f32,
}

impl CurvedDivider {
    fn new(position: f32, bend: f32, width: f32, height: f32) -> Self {
        let middle = position * width;
        let trail = (bend * BEND_MAX * height).clamp(-width * 0.35, width * 0.35);
        Self {
            middle,
            trail,
            width,
            height,
        }
    }

    /// Exact quadratic Bézier `x(t)` for `P0=(middle-trail, 0), P1=(middle+trail, h/2), P2=(middle-trail, h)`.
    /// Because `y(t) = t * h` is linear in `t`, `x(0.5) == middle` exactly at the handle.
    fn x_at(self, t: f32) -> f32 {
        (self.middle - self.trail + 4.0 * self.trail * t * (1.0 - t)).clamp(0.0, self.width)
    }

    /// Single crisp vertical clip mask used whenever the rope is straight (`|trail| < 0.35`).
    fn straight_clip_mask(self, bounds: Bounds<Pixels>, scale: f32) -> Option<Bounds<Pixels>> {
        let left = f32::from(bounds.left()) * scale;
        let edge_px = (left + self.middle * scale).round();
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
        stroke_t: f32,
        accent: gpui::Hsla,
        window: &mut Window,
    ) -> gpui::Result<()> {
        let corners = gpui::Corners::all(px(8.0));
        let scale = window.scale_factor();

        // 1. Paint full `after` layer once.
        window.paint_image(bounds, bounds, corners, after, 0, false)?;

        // 2. Paint `before` clipped to the straight cut (1 call at rest) or exact curved rope bands.
        if self.trail.abs() < 0.35 {
            if let Some(mask) = self.straight_clip_mask(bounds, scale) {
                window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                    window.paint_image(bounds, bounds, corners, Arc::clone(before), 0, false)
                })?;
            }
        } else {
            let top_px = f32::from(bounds.top()) * scale;
            let left_px = f32::from(bounds.left()) * scale;
            let total_h_px = (self.height * scale).max(1.0);
            for band in 0..CURVE_CLIP_BANDS {
                let y0 = (top_px + (band as f32 / CURVE_CLIP_BANDS as f32) * total_h_px).round();
                let y1 =
                    (top_px + ((band + 1) as f32 / CURVE_CLIP_BANDS as f32) * total_h_px).round();
                if y1 <= y0 {
                    continue;
                }
                let t_mid = (band as f32 + 0.5) / CURVE_CLIP_BANDS as f32;
                let edge_px = (left_px + self.x_at(t_mid) * scale).round();
                if edge_px <= left_px {
                    continue;
                }
                let mask = Bounds::from_corners(
                    point(bounds.left(), px(y0 / scale)),
                    point(px(edge_px / scale).min(bounds.right()), px(y1 / scale)),
                );
                window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                    window.paint_image(bounds, bounds, corners, Arc::clone(before), 0, false)
                })?;
            }
        }

        // 3. Paint the smooth quadratic Bézier divider stroke (`4.0->5.5` dark halo, `2.0->3.5` Ember accent).
        let end_x = bounds.left() + px(self.middle - self.trail);
        let ctrl_x = bounds.left() + px(self.middle + self.trail);
        let mid_y = bounds.top() + px(self.height * 0.5);

        let shadow_w = 4.0 + 1.5 * stroke_t;
        let core_w = 2.0 + 1.5 * stroke_t;
        let dark: gpui::Hsla = rgb(0x0000_0000).into();

        for (stroke_w, color) in [
            (shadow_w, dark.opacity(0.42)),
            (core_w, accent.opacity(0.98)),
        ] {
            let mut line = PathBuilder::stroke(px(stroke_w));
            line.move_to(point(end_x, bounds.top()));
            if self.trail.abs() < 0.2 {
                line.line_to(point(end_x, bounds.bottom()));
            } else {
                line.curve_to(point(end_x, bounds.bottom()), point(ctrl_x, mid_y));
            }
            window.paint_path(line.build()?, color);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{Bounds, point, px, size};

    use super::{Compare, CurvedDivider, eval_hint_position};

    fn settle(compare: &mut Compare, mut now: Instant) {
        for _ in 0..240 {
            now += Duration::from_millis(10);
            if !compare.advance(now, false) {
                assert_eq!(compare.last_frame, None);
                assert_eq!(compare.glide_target, None);
                assert!(compare.bend.position.abs() < 0.01);
                return;
            }
        }
        panic!("comparison did not settle");
    }

    #[test]
    fn click_glides_and_grabbing_handle_preserves_pointer_offset() {
        let mut compare = Compare::default();
        let start = Instant::now();
        // Click far right -> starts glide toward 80%
        compare.press_px(800.0, 1000.0, start);
        compare.release(start);
        assert!(compare.advance(start + Duration::from_millis(16), false));
        assert!(compare.pos.position > 0.5);
        settle(&mut compare, start + Duration::from_millis(16));
        assert_eq!(compare.percent(), 80.0);

        // Grab 10px right of the handle center (within HANDLE_RADIUS=20) -> no jump!
        let t2 = start + Duration::from_secs(3);
        compare.press_px(810.0, 1000.0, t2);
        compare.move_px(710.0, 1000.0, t2 + Duration::from_millis(16));
        assert_eq!(compare.percent(), 70.0);
        compare.release(t2 + Duration::from_millis(16));
        settle(&mut compare, t2 + Duration::from_millis(16));
        assert_eq!(compare.percent(), 70.0);
    }

    #[test]
    fn fast_drag_bends_rope_and_wobbles_straight_on_stop() {
        let mut compare = Compare::default();
        let start = Instant::now();
        compare.press_px(500.0, 1000.0, start);
        let mut t = start;
        for step in 1..=6 {
            t += Duration::from_millis(16);
            compare.move_px(500.0 + step as f32 * 50.0, 1000.0, t);
            compare.advance(t, false);
        }
        assert!(
            compare.bend.position > 0.15,
            "expected positive bend during fast rightward drag, got {}",
            compare.bend.position
        );
        compare.release(t);
        settle(&mut compare, t);
        assert_eq!(compare.percent(), 80.0);
        assert_eq!(compare.bend.position, 0.0);
    }

    #[test]
    fn intro_hint_sweeps_both_ways_and_user_input_cancels_it() {
        let (p0, done0) = eval_hint_position(0.5, 0.1);
        assert!(!done0 && (p0 - 0.5).abs() < 1e-5);
        let (pr, _) = eval_hint_position(0.5, 0.25 + 1.6 * 0.3);
        assert!((pr - 0.6).abs() < 0.005);
        let (pl, _) = eval_hint_position(0.5, 0.25 + 1.6 * 0.7);
        assert!((pl - 0.4).abs() < 0.005);
        let (pend, done_end) = eval_hint_position(0.5, 2.0);
        assert!(done_end && (pend - 0.5).abs() < 1e-5);

        let mut compare = Compare::default();
        let start = Instant::now();
        compare.begin_hint_if_pending(start, false);
        assert!(compare.advance(start + Duration::from_millis(600), false));
        assert!(compare.pos.position > 0.51);
        // Committed value stays 50% while hint plays
        assert_eq!(compare.percent(), 50.0);
        // Any user nudge cancels hint immediately
        compare.nudge(0.1);
        assert_eq!(compare.percent(), 60.0);
    }

    #[test]
    fn repeated_keys_accumulate_and_reduced_motion_snaps() {
        let mut compare = Compare::default();
        for _ in 0..3 {
            compare.nudge(-0.1);
        }
        assert!(!compare.advance(Instant::now(), true));
        assert_eq!(compare.percent(), 20.0);
        compare.set_target(1.0);
        settle(&mut compare, Instant::now());
        assert_eq!(compare.percent(), 100.0);
        compare.press_px(400.0, 1000.0, Instant::now());
        compare.cancel();
        assert!(!compare.held());
        assert!(!compare.advance(Instant::now(), false));
    }

    #[test]
    fn quadratic_curve_passes_through_handle_and_straight_clip_aligns() {
        let d = CurvedDivider::new(0.5, 0.8, 400.0, 200.0);
        assert!((d.x_at(0.5) - 200.0).abs() < 1e-4);
        assert!(d.x_at(0.0) < 200.0);
        assert!((d.x_at(0.0) - d.x_at(1.0)).abs() < 1e-4);

        let bounds = Bounds::new(point(px(-20.0), px(12.0)), size(px(360.0), px(240.0)));
        for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
            let mask = CurvedDivider::new(0.5, 0.0, 360.0, 240.0)
                .straight_clip_mask(bounds, scale)
                .unwrap();
            assert_eq!(mask.top(), bounds.top());
            assert_eq!(mask.bottom(), bounds.bottom());
            assert!((f32::from(mask.right()) - 160.0).abs() * scale <= 0.501);
        }

        let narrow = Bounds::new(point(px(1.0), px(2.0)), size(px(4.0), px(100.0)));
        assert_eq!(
            CurvedDivider::new(0.0, 0.0, 4.0, 100.0).straight_clip_mask(narrow, 2.0),
            None
        );
        assert_eq!(
            CurvedDivider::new(1.0, 0.0, 4.0, 100.0).straight_clip_mask(narrow, 2.0),
            Some(narrow)
        );
    }
}
