//! Purposeful GPUI 0.3 motion physics and micro-interaction primitives.
//!
//! Motion vocabulary adapted from Geist, Bluma, Bencho, Skiper UI, and beui.dev:
//! - Analytic GPUI springs (`SpringConfig`) that settle to 0 frames/sec at rest (preserving 0.0%
//!   idle CPU).
//! - Bencho-inspired liquid droplet toggle switches (`render_liquid_toggle`) with custom
//!   accent fills (Green for Auto-Watch, Ember Orange for Settings toggles).
//! - Crisp Ember Orange optical scanning shimmer pill (`render_scanning_shimmer_pill`).
//! - Subtle directional settle for live numeric counters (padding, zoom).

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnimationPhase, Hsla, SharedString, SpringAnimation, SpringConfig,
    div, ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px,
};

use crate::theme::Palette;

/// Crisp spring for segmented control thumbs (`beui` `SPRING_LAYOUT` tuned for GPUI).
pub(crate) const SPRING_TAB: SpringConfig = SpringConfig::new(470.0, 36.0, 1.0);

/// Liquid droplet toggle spring giving switches a tactile SwiftUI/Bencho snap.
pub(crate) const SPRING_TOGGLE: SpringConfig = SpringConfig::new(440.0, 33.0, 1.0);

/// Silky macOS sheet spring for the slide-over Settings drawer.
pub(crate) const SPRING_SHEET: SpringConfig = SpringConfig::new(380.0, 36.0, 1.0);

/// Snappy spring for floating badges, tooltips, and confirmation pops (`beui` `SPRING_PRESS`).
pub(crate) const SPRING_POP: SpringConfig = SpringConfig::new(500.0, 30.0, 0.6);

/// Computes `(left_px, width_px)` for a Bencho-style liquid droplet switch thumb at `phase` (`0..1`).
pub(crate) fn liquid_thumb_geometry(
    phase: f32,
    track_w: f32,
    knob_d: f32,
    pad: f32,
    max_stretch: f32,
) -> (f32, f32) {
    let p = phase.clamp(0.0, 1.0);
    let stretch = (4.0 * p * (1.0 - p)).powf(0.85) * max_stretch;
    let width = knob_d + stretch;
    let travel = (track_w - 2.0 * pad - knob_d).max(0.0);
    let center_x = pad + knob_d * 0.5 + p * travel;
    let max_left = (track_w - pad - width).max(pad);
    let left = (center_x - width * 0.5).clamp(pad, max_left);
    (left, width)
}

/// Renders a Bencho-inspired liquid droplet toggle switch with a sharp Geist `on_color` fill.
pub(crate) fn render_liquid_toggle(
    id: impl Into<SharedString>,
    active: bool,
    on_color: Hsla,
    pal: &Palette,
) -> impl IntoElement {
    const TRACK_W: f32 = 32.0;
    const TRACK_H: f32 = 18.0;
    const KNOB_D: f32 = 12.0;
    const PAD: f32 = 2.0;
    const MAX_STRETCH: f32 = 5.5;

    let id_str = id.into();
    let track_id = SharedString::from(format!("liq-track-{id_str}"));
    let thumb_id = SharedString::from(format!("liq-thumb-{id_str}"));

    let off_bg = pal.switch_off_bg;
    let off_border = pal.border_default;
    let off_thumb = pal.switch_off_thumb;
    let on_thumb = pal.switch_on_thumb;
    let thumb_shadows = pal.thumb_shadows();

    div()
        .relative()
        .flex_shrink_0()
        .w(px(TRACK_W))
        .h(px(TRACK_H))
        .rounded_full()
        .border_1()
        .with_spring(
            track_id,
            SpringAnimation::new(SPRING_TOGGLE).to(active),
            move |track, phase: AnimationPhase| {
                let bg: Hsla = phase.interpolate_clamped(off_bg, on_color);
                let border: Hsla = phase.interpolate_clamped(off_border, on_color);
                track.bg(bg).border_color(border)
            },
        )
        .child(
            div()
                .absolute()
                .top(px(PAD))
                .h(px(KNOB_D))
                .rounded_full()
                .shadow(thumb_shadows)
                .with_spring(
                    thumb_id,
                    SpringAnimation::new(SPRING_TOGGLE).to(active),
                    move |thumb, phase: AnimationPhase| {
                        let (left, width) =
                            liquid_thumb_geometry(phase.0, TRACK_W - 2.0, KNOB_D, PAD, MAX_STRETCH);
                        let color: Hsla = phase.interpolate_clamped(off_thumb, on_thumb);
                        thumb.left(px(left)).w(px(width)).bg(color)
                    },
                ),
        )
}

/// Renders an Ember Orange shimmer status pill while OCR or PNG verification runs.
/// Only mounted during active background work so idle CPU remains strictly 0.0%.
pub(crate) fn render_scanning_shimmer_pill(
    id: &'static str,
    label: &'static str,
    pal: &Palette,
) -> impl IntoElement {
    let beam_edge = gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.0);
    let beam_core = gpui::hsla(
        pal.accent.h,
        pal.accent.s,
        pal.accent.l,
        if pal.is_dark() { 0.24 } else { 0.14 },
    );

    div()
        .relative()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap_2()
        .h(px(24.0))
        .px_2p5()
        .rounded_full()
        .bg(pal.accent_bg)
        .border_1()
        .border_color(pal.accent_border)
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(64.0))
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(beam_edge, 0.0),
                    linear_color_stop(beam_core, 0.5),
                ))
                .with_animation(
                    SharedString::from(format!("shimmer-band-{id}")),
                    Animation::new(Duration::from_millis(1200)).repeat(),
                    |el, t| {
                        let x = -64.0 + t * 230.0;
                        el.left(px(x))
                    },
                ),
        )
        .child(
            div()
                .relative()
                .w(px(5.5))
                .h(px(5.5))
                .rounded_full()
                .bg(pal.accent)
                .with_animation(
                    SharedString::from(format!("shimmer-dot-{id}")),
                    Animation::new(Duration::from_millis(900))
                        .repeat()
                        .with_easing(gpui::pulsating_between(0.3, 1.0)),
                    gpui::Styled::opacity,
                ),
        )
        .child(
            div()
                .relative()
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(pal.accent_text)
                .child(label),
        )
}

/// Renders a crisp settling numeric readout keyed by `revision` (padding px, zoom %).
pub(crate) fn render_rolling_readout(
    id_prefix: &'static str,
    revision: usize,
    text: impl Into<SharedString>,
    font_family: &'static str,
    color: Hsla,
    size_px: f32,
) -> impl IntoElement {
    div()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .font_family(font_family)
                .text_size(px(size_px))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(color)
                .child(text.into())
                .with_animation(
                    (id_prefix, revision),
                    Animation::new(Duration::from_millis(170)).with_easing(ease_out_quint()),
                    |el, t| el.opacity(0.45 + 0.55 * t).mt(px((1.0 - t) * 4.0)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::liquid_thumb_geometry;

    #[test]
    fn liquid_thumb_is_circular_at_endpoints_and_stretches_inside_track() {
        let track_w = 30.0;
        let knob_d = 12.0;
        let pad = 2.0;
        let max_stretch = 5.5;

        let (left0, w0) = liquid_thumb_geometry(0.0, track_w, knob_d, pad, max_stretch);
        assert!((left0 - pad).abs() < 1e-4);
        assert!((w0 - knob_d).abs() < 1e-4);

        let (left1, w1) = liquid_thumb_geometry(1.0, track_w, knob_d, pad, max_stretch);
        assert!((left1 + w1 - (track_w - pad)).abs() < 1e-4);
        assert!((w1 - knob_d).abs() < 1e-4);

        let (left_mid, w_mid) = liquid_thumb_geometry(0.5, track_w, knob_d, pad, max_stretch);
        assert!(w_mid > knob_d + 4.0);
        assert!(left_mid >= pad);
        assert!(left_mid + w_mid <= track_w - pad + 1e-4);

        for p in [-0.2_f32, 0.25, 0.75, 1.25] {
            let (l, w) = liquid_thumb_geometry(p, track_w, knob_d, pad, max_stretch);
            assert!(l >= pad - 1e-4);
            assert!(l + w <= track_w - pad + 1e-4);
        }
    }
}
