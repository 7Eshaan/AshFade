//! Workspace chrome: monochrome header, elastic spring switchers, bottom action bar, backdrop grid, and toast.

use std::time::Duration;

use ashfade_core::{Preset, RedactionStyle};
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Context, PathBuilder, SharedString,
    SpringAnimation, WindowControlArea, canvas, div, ease_out_quint, fill, linear_color_stop,
    linear_gradient, point, prelude::*, px, rgba, size,
};

use super::{AshFadeWorkspace, LoadedImage, ScanState, Toast, ViewMode};
use crate::desktop::DesktopBridge;
use crate::icons::{icon, paths as icon_paths};
use crate::motion::{SPRING_POP, SPRING_TAB, render_liquid_toggle, render_scanning_shimmer_pill};
use crate::theme::Palette;

#[derive(Clone, Copy)]
struct StyleSegmentSpec {
    style: RedactionStyle,
    icon_path: &'static str,
    label: &'static str,
    key_hint: &'static str,
    width: f32,
}

impl AshFadeWorkspace {
    /// Paints a calm Vercel Geist architectural hairline grid centered on the opening window,
    /// with smooth elliptical vignette falloff and precision `+` crosshair intersection marks.
    pub(super) fn render_atelier_backdrop(pal: &Palette) -> impl IntoElement {
        let line_color = pal.grid_line;
        let cross_color = pal.grid_cross;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let origin_x = f32::from(bounds.origin.x);
                let origin_y = f32::from(bounds.origin.y);
                let width = f32::from(bounds.size.width).max(1.0);
                let height = f32::from(bounds.size.height).max(1.0);
                let mid_horiz = origin_x + width * 0.5;
                let mid_vert = origin_y + height * 0.5;
                let step = 64.0_f32;
                let seg = 32.0_f32;
                let norm_horiz = 1.0 / (width * 0.52);
                let norm_vert = 1.0 / (height * 0.56);

                let start_col = -((width * 0.5 / step).ceil() as i32);
                let end_col = (width * 0.5 / step).ceil() as i32;
                let start_row = -((height * 0.5 / step).ceil() as i32);
                let end_row = (height * 0.5 / step).ceil() as i32;

                // Vertical architectural hairlines with smooth elliptical falloff.
                for col in start_col..=end_col {
                    let line_x = (mid_horiz + col as f32 * step).round();
                    if line_x < origin_x || line_x > origin_x + width {
                        continue;
                    }
                    let dx = (line_x - mid_horiz) * norm_horiz;
                    let mut pos_y = origin_y;
                    while pos_y < origin_y + height {
                        let dy = (pos_y + seg * 0.5 - mid_vert) * norm_vert;
                        let fade = (1.0 - (dx * dx + dy * dy) * 0.72).clamp(0.0, 1.0);
                        if fade > 0.04 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(line_x), px(pos_y)), size(px(1.0), px(seg))),
                                line_color.opacity(fade),
                            ));
                        }
                        pos_y += seg;
                    }
                }

                // Horizontal architectural hairlines with smooth elliptical falloff.
                for row in start_row..=end_row {
                    let line_y = (mid_vert + row as f32 * step).round();
                    if line_y < origin_y || line_y > origin_y + height {
                        continue;
                    }
                    let dy = (line_y - mid_vert) * norm_vert;
                    let mut pos_x = origin_x;
                    while pos_x < origin_x + width {
                        let dx = (pos_x + seg * 0.5 - mid_horiz) * norm_horiz;
                        let fade = (1.0 - (dx * dx + dy * dy) * 0.72).clamp(0.0, 1.0);
                        if fade > 0.04 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(pos_x), px(line_y)), size(px(seg), px(1.0))),
                                line_color.opacity(fade),
                            ));
                        }
                        pos_x += seg;
                    }
                }

                // Subtle `+` crosshair accents at every alternate intersection.
                for row in start_row..=end_row {
                    if row.rem_euclid(2) != 0 {
                        continue;
                    }
                    let cy = (mid_vert + row as f32 * step).round();
                    let dy = (cy - mid_vert) * norm_vert;
                    for col in start_col..=end_col {
                        if col.rem_euclid(2) != 0 {
                            continue;
                        }
                        let cx = (mid_horiz + col as f32 * step).round();
                        let dx = (cx - mid_horiz) * norm_horiz;
                        let fade = (1.0 - (dx * dx + dy * dy) * 0.72).clamp(0.0, 1.0);
                        if fade > 0.12 {
                            let tint = cross_color.opacity(fade);
                            window.paint_quad(fill(
                                Bounds::new(point(px(cx - 3.0), px(cy)), size(px(7.0), px(1.0))),
                                tint,
                            ));
                            window.paint_quad(fill(
                                Bounds::new(point(px(cx), px(cy - 3.0)), size(px(1.0), px(7.0))),
                                tint,
                            ));
                        }
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Geist-style monochrome `<kbd>` keycap badge.
    pub(super) fn render_kbd(label: impl Into<SharedString>, pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(18.0))
            .px(px(5.0))
            .rounded(px(4.0))
            .bg(pal.kbd_bg)
            .border_1()
            .border_color(pal.kbd_border)
            .font_family(Self::monospace_font())
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(pal.kbd_text)
            .child(label.into())
    }

    /// Keycap badge tailored for the inverted monochrome primary CTA.
    pub(super) fn render_kbd_on_cta(
        label: impl Into<SharedString>,
        pal: &Palette,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(18.0))
            .px(px(5.0))
            .rounded(px(4.0))
            .bg(pal.kbd_on_cta_bg)
            .border_1()
            .border_color(pal.kbd_on_cta_border)
            .font_family(Self::monospace_font())
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(pal.kbd_on_cta_text)
            .child(label.into())
    }

    /// Original "Veiled Prism" emblem (theme-aware revealed facet + Ember Orange redaction louvers)
    /// rendered directly on the header chrome alongside the clean AshFade wordmark.
    fn render_brand_mark(pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .relative()
                    .w(px(21.0))
                    .h(px(21.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(icon_paths::LOGO_FACET, 21.0, pal.text_primary))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(icon_paths::LOGO_LOUVERS, 21.0, pal.accent)),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child("AshFade"),
            )
    }

    /// Elastic spring-animated 3-segment View Mode switcher (`Redacted | Split | Original`).
    fn render_mode_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const SEG_W: f32 = 74.0;
        const PAD: f32 = 2.0;
        let active_idx = self.view_mode.index();
        let target_x = PAD + (active_idx as f32) * SEG_W;
        let total_w = PAD * 2.0 + SEG_W * 3.0 + 2.0;

        let items = [
            (ViewMode::Redacted, "Redacted"),
            (ViewMode::Split, "Split"),
            (ViewMode::Original, "Original"),
        ];

        div()
            .relative()
            .flex()
            .items_center()
            .w(px(total_w))
            .h(px(30.0))
            .p(px(PAD))
            .rounded(px(8.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .h(px(24.0))
                    .w(px(SEG_W))
                    .rounded(px(6.0))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.thumb_border)
                    .shadow(pal.thumb_shadows())
                    .with_spring(
                        "view-mode-thumb",
                        SpringAnimation::new(SPRING_TAB).to(target_x),
                        |el, x| el.left(px(x)),
                    ),
            )
            .children(items.into_iter().map(|(mode, label)| {
                let is_active = self.view_mode == mode;
                div()
                    .id(("view-mode-seg", mode.index()))
                    .cursor_pointer()
                    .relative()
                    .w(px(SEG_W))
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .font_weight(if is_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if is_active {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    })
                    .hover(|s| s.text_color(pal.text_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.handle_set_view_mode(mode, window, cx);
                    }))
                    .child(label)
            }))
    }

    /// Tactile Auto-Watch control featuring a Geist Green Bencho liquid-droplet switch.
    fn render_auto_watch_switch(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let active = self.config.auto_watch;

        div()
            .id("auto-watch-switch")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.handle_toggle_auto_watch(window, cx);
            }))
            .flex()
            .items_center()
            .gap_2()
            .px_2p5()
            .h(px(30.0))
            .rounded(px(7.0))
            .bg(if active { pal.green_bg } else { pal.bg_surface })
            .hover(move |s| {
                if active {
                    s.bg(pal.green_bg).border_color(pal.green)
                } else {
                    s.bg(pal.bg_hover).border_color(pal.border_strong)
                }
            })
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(if active {
                pal.green_border
            } else {
                pal.border_default
            })
            .shadow(pal.control_shadows())
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        pal.green_text
                    } else {
                        pal.text_secondary
                    })
                    .child("Auto-Watch"),
            )
            .child(render_liquid_toggle(
                "header-autowatch",
                active,
                pal.green,
                pal,
            ))
    }

    pub(super) fn render_header(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.session.as_ref().is_some_and(|s| s.history.can_undo());
        let can_redo = self.session.as_ref().is_some_and(|s| s.history.can_redo());
        let left_pad = if cfg!(target_os = "macos") {
            px(84.0)
        } else {
            px(18.0)
        };

        div()
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .items_center()
            .justify_between()
            .h(px(50.0))
            .pl(left_pad)
            .pr(px(16.0))
            .bg(pal.bg_chrome)
            .border_b_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Self::render_brand_mark(pal))
                    .when(self.show_scan_spinner, |this| {
                        this.child(render_scanning_shimmer_pill(
                            "header-ocr",
                            "Scanning locally…",
                            pal,
                        ))
                    }),
            )
            .when(self.session.is_some(), |this| {
                this.child(self.render_mode_switcher(pal, cx))
            })
            .child(self.render_header_controls(pal, can_undo, can_redo, cx))
    }

    fn render_undo_redo_pair(
        pal: &Palette,
        can_undo: bool,
        can_redo: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .h(px(30.0))
            .rounded(px(7.0))
            .bg(pal.bg_surface)
            .border_1()
            .border_color(pal.border_default)
            .shadow(pal.control_shadows())
            .overflow_hidden()
            .child(
                div()
                    .id("undo-btn")
                    .when(can_undo, gpui::Styled::cursor_pointer)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_undo(window, cx);
                    }))
                    .w(px(29.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(can_undo, |el| {
                        el.hover(|s| s.bg(pal.bg_hover))
                            .active(|s| s.bg(pal.bg_active))
                    })
                    .opacity(if can_undo { 1.0 } else { 0.36 })
                    .child(icon(icon_paths::UNDO, 13.5, pal.text_primary)),
            )
            .child(div().w(px(1.0)).h(px(14.0)).bg(pal.border_subtle))
            .child(
                div()
                    .id("redo-btn")
                    .when(can_redo, gpui::Styled::cursor_pointer)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_redo(window, cx);
                    }))
                    .w(px(29.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(can_redo, |el| {
                        el.hover(|s| s.bg(pal.bg_hover))
                            .active(|s| s.bg(pal.bg_active))
                    })
                    .opacity(if can_redo { 1.0 } else { 0.36 })
                    .child(icon(icon_paths::REDO, 13.5, pal.text_primary)),
            )
    }

    fn render_theme_toggle_btn(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let theme_gen = self.theme_generation as usize;
        div()
            .id("theme-toggle-btn")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.handle_toggle_theme(cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .w(px(30.0))
            .h(px(30.0))
            .rounded(px(7.0))
            .bg(pal.bg_surface)
            .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(pal.border_default)
            .shadow(pal.control_shadows())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(
                        self.config.theme.switch_icon_path(),
                        14.0,
                        pal.text_secondary,
                    ))
                    .with_animation(
                        ("theme-icon-swap", theme_gen),
                        Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.35 + 0.65 * t).mt(px((1.0 - t) * 3.0)),
                    ),
            )
    }

    fn render_settings_toggle_btn(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let open = self.settings_open;
        div()
            .id("settings-toggle-btn")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.handle_toggle_settings(cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .w(px(30.0))
            .h(px(30.0))
            .rounded(px(7.0))
            .bg(if open { pal.accent_bg } else { pal.bg_surface })
            .hover(move |s| {
                if open {
                    s.bg(pal.accent_bg).border_color(pal.accent)
                } else {
                    s.bg(pal.bg_hover).border_color(pal.border_strong)
                }
            })
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(if open {
                pal.accent_border
            } else {
                pal.border_default
            })
            .shadow(pal.control_shadows())
            .child(icon(
                icon_paths::SLIDERS,
                14.0,
                if open {
                    pal.accent_text
                } else {
                    pal.text_secondary
                },
            ))
    }

    fn render_header_controls(
        &self,
        pal: &Palette,
        can_undo: bool,
        can_redo: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .when(self.session.is_some(), |this| {
                this.child(Self::render_undo_redo_pair(pal, can_undo, can_redo, cx))
            })
            .child(
                div()
                    .id("capture-screen-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|_, _, _, cx| {
                        Self::handle_capture_screen(cx);
                    }))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .bg(pal.bg_surface)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_default)
                    .shadow(pal.control_shadows())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(icon(icon_paths::CAPTURE, 13.5, pal.text_secondary))
                    .child("Capture")
                    .child(Self::render_kbd(DesktopBridge::capture_hotkey_label(), pal)),
            )
            .child(self.render_auto_watch_switch(pal, cx))
            .child(self.render_theme_toggle_btn(pal, cx))
            .child(self.render_settings_toggle_btn(pal, cx))
    }

    fn render_style_segment(
        idx: usize,
        spec: StyleSegmentSpec,
        is_active: bool,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(("style-seg", idx))
            .cursor_pointer()
            .relative()
            .w(px(spec.width))
            .h(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .text_size(px(12.0))
            .font_weight(if is_active {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .text_color(if is_active {
                pal.text_primary
            } else {
                pal.text_secondary
            })
            .hover(|s| s.text_color(pal.text_primary))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.handle_set_style(spec.style, window, cx);
            }))
            .child(icon(
                spec.icon_path,
                13.0,
                if is_active {
                    pal.accent
                } else {
                    pal.text_muted
                },
            ))
            .child(spec.label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(15.0))
                    .min_w(px(14.0))
                    .px(px(3.5))
                    .rounded(px(3.5))
                    .bg(if is_active { pal.soft_fill } else { pal.kbd_bg })
                    .border_1()
                    .border_color(if is_active {
                        pal.border_strong
                    } else {
                        pal.kbd_border
                    })
                    .font_family(Self::monospace_font())
                    .text_size(px(9.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if is_active {
                        pal.text_secondary
                    } else {
                        pal.text_muted
                    })
                    .child(spec.key_hint),
            )
    }

    /// Elastic spring-animated 4-segment Redaction Style switcher with bespoke Ember-accented
    /// icons, full style labels, and `1`–`4` keybind badges.
    fn render_style_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const PAD: f32 = 3.0;
        const SPECS: [StyleSegmentSpec; 4] = [
            StyleSegmentSpec {
                style: RedactionStyle::Blur,
                icon_path: icon_paths::STYLE_BLUR,
                label: "Blur",
                key_hint: "1",
                width: 76.0,
            },
            StyleSegmentSpec {
                style: RedactionStyle::Pixelate,
                icon_path: icon_paths::STYLE_PIXELATE,
                label: "Pixelate",
                key_hint: "2",
                width: 98.0,
            },
            StyleSegmentSpec {
                style: RedactionStyle::Solid,
                icon_path: icon_paths::STYLE_SOLID,
                label: "Solid",
                key_hint: "3",
                width: 80.0,
            },
            StyleSegmentSpec {
                style: RedactionStyle::Label,
                icon_path: icon_paths::STYLE_LABEL,
                label: "Label",
                key_hint: "4",
                width: 82.0,
            },
        ];

        let active_idx = Self::style_index(self.config.style);
        let target_x: f32 = PAD + SPECS[..active_idx].iter().map(|s| s.width).sum::<f32>();
        let target_w: f32 = SPECS[active_idx].width;
        let total_w: f32 = PAD * 2.0 + SPECS.iter().map(|s| s.width).sum::<f32>() + 2.0;

        div()
            .relative()
            .flex()
            .items_center()
            .w(px(total_w))
            .h(px(34.0))
            .p(px(PAD))
            .rounded(px(9.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .with_spring(
                        "style-seg-thumb-x",
                        SpringAnimation::new(SPRING_TAB).to(target_x),
                        |el, x| el.left(px(x)),
                    )
                    .child(
                        div()
                            .h(px(26.0))
                            .rounded(px(6.5))
                            .bg(pal.bg_elevated)
                            .border_1()
                            .border_color(pal.thumb_border)
                            .shadow(pal.thumb_shadows())
                            .with_spring(
                                "style-seg-thumb-w",
                                SpringAnimation::new(SPRING_TAB).to(target_w),
                                |el, w| el.w(px(w)),
                            ),
                    ),
            )
            .children(SPECS.into_iter().enumerate().map(|(idx, spec)| {
                Self::render_style_segment(idx, spec, self.config.style == spec.style, pal, cx)
            }))
    }

    /// Elastic spring-animated 3-segment Sensitivity Preset switcher (`Minimal | Balanced | Paranoid`).
    fn render_preset_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const SEG_W: f32 = 64.0;
        const PAD: f32 = 3.0;
        let active_idx = Self::preset_index(self.config.preset);
        let target_x = PAD + (active_idx as f32) * SEG_W;
        let total_w = PAD * 2.0 + SEG_W * 3.0 + 2.0;

        let presets = [
            (Preset::Minimal, "Minimal"),
            (Preset::Balanced, "Balanced"),
            (Preset::Paranoid, "Paranoid"),
        ];

        div()
            .relative()
            .flex()
            .items_center()
            .w(px(total_w))
            .h(px(34.0))
            .p(px(PAD))
            .rounded(px(9.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .h(px(26.0))
                    .w(px(SEG_W))
                    .rounded(px(6.5))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.thumb_border)
                    .shadow(pal.thumb_shadows())
                    .with_spring(
                        "preset-seg-thumb",
                        SpringAnimation::new(SPRING_TAB).to(target_x),
                        |el, x| el.left(px(x)),
                    ),
            )
            .children(presets.into_iter().map(|(preset, label)| {
                let is_active = self.config.preset == preset;
                div()
                    .id(("preset-seg", Self::preset_index(preset)))
                    .cursor_pointer()
                    .relative()
                    .w(px(SEG_W))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .font_weight(if is_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if is_active {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    })
                    .hover(|s| s.text_color(pal.text_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.handle_set_preset(preset, window, cx);
                    }))
                    .child(label)
            }))
    }

    fn render_empty_bottom_bar(pal: &Palette) -> AnyElement {
        let m = Self::shortcut_mod();
        let cap = DesktopBridge::capture_hotkey_label();
        let hints = [
            (format!("{m}V"), "Paste"),
            (format!("{m}O"), "Open"),
            (cap.to_string(), "Capture"),
            ("1–4".to_string(), "Style"),
            ("B".to_string(), "Split"),
            ("H".to_string(), "Overlays"),
            ("⇧⏎".to_string(), "Copy & Hide"),
        ];

        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(40.0))
            .px_6()
            .border_t_1()
            .border_color(pal.border_subtle)
            .bg(pal.bg_chrome)
            .text_size(px(11.5))
            .text_color(pal.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .children(hints.into_iter().map(|(key, label)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Self::render_kbd(key, pal))
                            .child(label)
                    })),
            )
            .into_any_element()
    }

    fn format_status_parts(&self, session: &LoadedImage) -> (String, Option<String>) {
        match self.scan {
            ScanState::Pending => return ("Scanning…".into(), None),
            ScanState::Failed => return ("Scan failed".into(), None),
            ScanState::Reviewed => return ("Manually reviewed".into(), None),
            ScanState::Ready | ScanState::Empty => {}
        }
        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        let total_count = session.detections.len();
        let primary = if total_count == 0 {
            "0 found".to_string()
        } else {
            format!("{enabled_count} hidden")
        };
        let meta = match (session.scan_ms, session.backend_name) {
            (Some(ms), Some(backend)) => Some(format!("{ms} ms · {backend}")),
            (Some(ms), None) => Some(format!("{ms} ms")),
            _ => None,
        };
        (primary, meta)
    }

    pub(super) fn render_bottom_bar(
        &self,
        pal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return Self::render_empty_bottom_bar(pal);
        };
        let (status_primary, status_meta) = self.format_status_parts(session);
        let status_dot = match self.scan {
            ScanState::Ready => pal.green,
            ScanState::Failed => pal.red,
            ScanState::Reviewed => pal.amber,
            ScanState::Pending | ScanState::Empty => pal.accent,
        };

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_2p5()
            .gap_y_2()
            .min_h(px(52.0))
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(pal.border_subtle)
            .bg(pal.bg_chrome)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(status_dot))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(status_primary),
                            )
                            .when_some(status_meta, |el, meta| {
                                el.child(
                                    div()
                                        .font_family(Self::monospace_font())
                                        .text_size(px(10.5))
                                        .text_color(pal.text_muted)
                                        .child(meta),
                                )
                            }),
                    )
                    .child(div().w(px(1.0)).h(px(18.0)).bg(pal.border_subtle))
                    .child(self.render_style_switcher(pal, cx))
                    .child(self.render_preset_switcher(pal, cx)),
            )
            .child(self.render_bottom_actions(pal, cx))
            .into_any_element()
    }

    fn render_failed_actions(pal: &Palette, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .id("manual-review")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .h(px(34.0))
                    .rounded(px(7.0))
                    .px_3()
                    .bg(pal.bg_surface)
                    .border_1()
                    .border_color(pal.border_default)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child("Confirm manual review")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_manual_review(window, cx);
                    })),
            )
            .child(
                div()
                    .id("retry-scan")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .h(px(34.0))
                    .rounded(px(7.0))
                    .px_3p5()
                    .bg(pal.cta_bg)
                    .hover(|s| s.bg(pal.cta_hover))
                    .active(|s| s.bg(pal.cta_active))
                    .shadow(pal.primary_shadows())
                    .text_color(pal.cta_text)
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Retry scan")
                    .on_click(cx.listener(|this, _, window, cx| this.retry_scan(window, cx))),
            )
            .into_any_element()
    }

    fn render_copy_confirm_sheen(confirm_gen: usize) -> impl IntoElement {
        let sheen_edge = rgba(0xffff_ff00);
        let sheen_core = rgba(0xffff_ff55);
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(52.0))
            .bg(linear_gradient(
                105.0,
                linear_color_stop(sheen_edge, 0.0),
                linear_color_stop(sheen_core, 0.5),
            ))
            .with_animation(
                ("copy-confirm-sheen", confirm_gen),
                Animation::new(Duration::from_millis(440)).with_easing(ease_out_quint()),
                |el, t| el.left(px(-56.0 + t * 190.0)),
            )
    }

    /// Vector checkmark whose two strokes draw smoothly via `PathBuilder` when Copy succeeds.
    fn render_animated_checkmark(confirm_gen: usize, ink: gpui::Hsla) -> impl IntoElement {
        div()
            .relative()
            .w(px(13.0))
            .h(px(13.0))
            .flex()
            .items_center()
            .justify_center()
            .with_animation(
                ("copy-check-draw", confirm_gen),
                Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
                move |el, progress| {
                    el.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                if progress <= 0.005 {
                                    return;
                                }
                                let ox = f32::from(bounds.origin.x);
                                let oy = f32::from(bounds.origin.y);
                                let mut path = PathBuilder::stroke(px(1.85));
                                path.move_to(point(px(ox + 2.0), px(oy + 6.9)));
                                if progress <= 0.36 {
                                    let k = progress / 0.36;
                                    path.line_to(point(
                                        px(ox + 2.0 + 3.1 * k),
                                        px(oy + 6.9 + 3.0 * k),
                                    ));
                                } else {
                                    path.line_to(point(px(ox + 5.1), px(oy + 9.9)));
                                    let k = ((progress - 0.36) / 0.64).clamp(0.0, 1.0);
                                    path.line_to(point(
                                        px(ox + 5.1 + 5.9 * k),
                                        px(oy + 9.9 - 6.1 * k),
                                    ));
                                }
                                if let Ok(built) = path.build() {
                                    window.paint_path(built, ink);
                                }
                            },
                        )
                        .size_full(),
                    )
                },
            )
    }

    fn render_copy_clean_button(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let copied = self.copied_confirm;
        let confirm_gen = self.copy_confirm_generation as usize;
        let reviewed = self.scan == ScanState::Reviewed;
        let base_width = if reviewed { 172.0_f32 } else { 156.0_f32 };
        let copied_width = 86.0_f32;
        let bg = pal.cta_bg;
        let bg_hover = pal.cta_hover;
        let bg_active = pal.cta_active;
        let ink = pal.cta_text;

        div()
            .id("copy-clean-btn")
            .relative()
            .overflow_hidden()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.handle_copy_clean(window, cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .h(px(28.0))
            .bg(bg)
            .hover(move |s| s.bg(if copied { bg } else { bg_hover }))
            .active(move |s| s.bg(if copied { bg } else { bg_active }))
            .border_1()
            .border_color(bg)
            .shadow(pal.primary_shadows())
            .text_size(px(11.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(ink)
            .when(copied, |btn| {
                btn.child(Self::render_copy_confirm_sheen(confirm_gen))
            })
            .with_spring(
                "copy-btn-morph",
                SpringAnimation::new(SPRING_TAB).to(if copied { 1.0_f32 } else { 0.0_f32 }),
                move |btn, t| {
                    let clamped = t.clamp(0.0, 1.0);
                    let w = base_width + (copied_width - base_width) * clamped;
                    let radius = 6.0 + 8.0 * clamped;
                    btn.w(px(w)).rounded(px(radius))
                },
            )
            .child(if copied {
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(Self::render_animated_checkmark(confirm_gen, ink))
                    .child(div().whitespace_nowrap().child("Copied").with_spring(
                        ("copy-label-pop", confirm_gen),
                        SpringAnimation::new(SPRING_POP).to(1.0_f32).from(0.0_f32),
                        |el, t| el.opacity(t.clamp(0.0, 1.0)).mt(px((1.0 - t) * 4.0)),
                    ))
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .whitespace_nowrap()
                    .child(icon(icon_paths::COPY, 12.0, ink))
                    .child(if reviewed {
                        "Copy reviewed image"
                    } else {
                        "Copy clean image"
                    })
                    .child(Self::render_kbd_on_cta("⏎", pal))
                    .into_any_element()
            })
    }

    fn render_bottom_actions(&self, pal: &Palette, cx: &Context<Self>) -> AnyElement {
        if self.scan == ScanState::Failed {
            return Self::render_failed_actions(pal, cx);
        }

        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .id("save-png-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_save_png(window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .h(px(28.0))
                    .rounded(px(6.0))
                    .bg(pal.bg_surface)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_default)
                    .shadow(pal.control_shadows())
                    .text_size(px(11.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(icon(icon_paths::DOWNLOAD, 12.0, pal.text_secondary))
                    .child("Save PNG")
                    .child(Self::render_kbd(format!("{}S", Self::shortcut_mod()), pal)),
            )
            .child(self.render_copy_clean_button(pal, cx))
            .into_any_element()
    }

    pub(super) fn render_floating_toast(toast: &Toast, pal: &Palette) -> impl IntoElement {
        let (bg, border, fg, icon_path) = if toast.is_error {
            (pal.red_bg, pal.red_border, pal.red_text, icon_paths::ALERT)
        } else {
            (
                pal.green_bg,
                pal.green_border,
                pal.green_text,
                icon_paths::CHECK,
            )
        };

        div()
            .absolute()
            .right_5()
            .bottom(px(66.0))
            .flex()
            .items_center()
            .gap_2()
            .px_3p5()
            .h(px(36.0))
            .rounded(px(8.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow(pal.hud_shadows())
            .text_size(px(12.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(fg)
            .child(icon(icon_path, 13.5, fg))
            .child(toast.message.clone())
            .with_spring(
                ("floating-toast", toast.generation as usize),
                SpringAnimation::new(SPRING_POP).to(1.0_f32).from(0.0_f32),
                |el, delta| {
                    el.opacity(delta.clamp(0.0, 1.0))
                        .mb(px((delta - 1.0) * 10.0))
                },
            )
    }
}
