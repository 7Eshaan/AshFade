//! Workspace chrome: header, switchers, bottom action bar, backdrop grid, and toast.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Context, Pixels, SharedString, SpringAnimation,
    WindowControlArea, canvas, div, ease_out_quint, fill, point, prelude::*, pulsating_between, px,
    rgba, size,
};
use kakusu_core::{Preset, RedactionStyle};

use super::{CRISP_SPRING, KakusuWorkspace, LoadedImage, ScanState, Toast, ViewMode};
use crate::desktop::DesktopBridge;
use crate::icons::{icon, paths as icon_paths};
use crate::theme::Palette;

impl KakusuWorkspace {
    /// Paints a whisper-subtle architectural dot grid on the workspace canvas background,
    /// skipping dots occluded by `occluder` to cut GPU quad count during active editing.
    pub(super) fn render_dot_grid_backdrop(
        pal: &Palette,
        occluder: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    ) -> impl IntoElement {
        let dot_color = pal.grid_dot;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let step = 28.0_f32;
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                let skip = occluder.as_ref().and_then(|c| c.get()).map(|b| {
                    (
                        f32::from(b.left()),
                        f32::from(b.right()),
                        f32::from(b.top()),
                        f32::from(b.bottom()),
                    )
                });

                let mut y = oy + 14.0;
                while y < oy + h {
                    let row_occluded = skip.is_some_and(|(_, _, t, b)| y >= t && y <= b);
                    let mut x = ox + 14.0;
                    while x < ox + w {
                        if !(row_occluded && skip.is_some_and(|(l, r, _, _)| x >= l && x <= r)) {
                            window.paint_quad(fill(
                                Bounds::new(point(px(x), px(y)), size(px(1.5), px(1.5))),
                                dot_color,
                            ));
                        }
                        x += step;
                    }
                    y += step;
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Tactile `<kbd>` keycap badge with subtle bottom bevel.
    pub(super) fn render_kbd(label: impl Into<SharedString>, pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(17.0))
            .px(px(4.5))
            .rounded(px(3.5))
            .bg(pal.kbd_bg)
            .border_1()
            .border_color(pal.kbd_border)
            .shadow(pal.kbd_shadows())
            .font_family(Self::monospace_font())
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(pal.text_muted)
            .child(label.into())
    }

    /// Translucent keycap badge tailored for the Hanko Vermilion primary CTA.
    pub(super) fn render_kbd_on_accent(label: impl Into<SharedString>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(17.0))
            .px(px(4.5))
            .rounded(px(3.5))
            .bg(rgba(0x0000_0036))
            .border_1()
            .border_color(rgba(0xffff_ff24))
            .font_family(Self::monospace_font())
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(gpui::rgb(0x00fa_f9f5))
            .child(label.into())
    }

    /// Signature "Viewfinder Seal" emblem + clean Kakusu wordmark.
    fn render_brand_mark(pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .relative()
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(6.0))
                    .bg(gpui::rgb(0x001a_1a17))
                    .border_1()
                    .border_color(pal.border_strong)
                    .shadow(pal.thumb_shadows())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(
                        icon_paths::LOGO_FRAME,
                        18.0,
                        gpui::rgb(0x00f3_f1ec).into(),
                    ))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(icon_paths::LOGO_SEAL, 18.0, pal.accent)),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child("Kakusu"),
            )
    }

    /// Spring-animated 3-segment View Mode switcher (`Redacted | Split | Original`).
    fn render_mode_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const SEG_W: f32 = 76.0;
        const PAD: f32 = 3.0;
        let active_idx = self.view_mode.index();
        let target_x = PAD + (active_idx as f32) * SEG_W;
        let total_w = PAD * 2.0 + SEG_W * 3.0;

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
            .rounded(px(6.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .h(px(22.0))
                    .w(px(SEG_W))
                    .rounded(px(4.0))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.thumb_border)
                    .shadow(pal.thumb_shadows())
                    .with_spring(
                        "view-mode-thumb",
                        SpringAnimation::new(CRISP_SPRING).to(target_x),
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
                    .h(px(22.0))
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

    /// Tactile spring-animated Auto-Watch toggle switch.
    fn render_auto_watch_switch(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let active = self.config.auto_watch;
        let knob_x = if active { 14.0_f32 } else { 2.0_f32 };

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
            .rounded(px(6.0))
            .bg(if active { pal.jade_bg } else { pal.bg_elevated })
            .hover(|s| s.bg(if active { pal.jade_bg } else { pal.bg_hover }))
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(if active {
                pal.jade_border
            } else {
                pal.border_subtle
            })
            .shadow(pal.control_shadows())
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if active {
                        pal.jade_text
                    } else {
                        pal.text_secondary
                    })
                    .child("Auto-Watch"),
            )
            .child(
                div()
                    .relative()
                    .w(px(28.0))
                    .h(px(16.0))
                    .rounded_full()
                    .bg(if active { pal.jade } else { pal.border_strong })
                    .child(
                        div()
                            .absolute()
                            .top(px(2.0))
                            .w(px(12.0))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(pal.accent_text)
                            .shadow(pal.thumb_shadows())
                            .with_spring(
                                "autowatch-knob-spring",
                                SpringAnimation::new(CRISP_SPRING).to(knob_x),
                                |el, x| el.left(px(x)),
                            ),
                    ),
            )
    }

    pub(super) fn render_header(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.session.as_ref().is_some_and(|s| s.history.can_undo());
        let can_redo = self.session.as_ref().is_some_and(|s| s.history.can_redo());
        let left_pad = if cfg!(target_os = "macos") {
            px(86.0)
        } else {
            px(20.0)
        };

        div()
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .items_center()
            .justify_between()
            .h(px(52.0))
            .pl(left_pad)
            .pr(px(18.0))
            .bg(pal.bg_chrome)
            .border_b_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(Self::render_brand_mark(pal))
                    .when(self.show_scan_spinner, |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py_0p5()
                                .rounded(px(4.0))
                                .bg(pal.accent_fill)
                                .border_1()
                                .border_color(pal.accent_border)
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(pal.accent)
                                .child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(pal.accent)
                                        .with_animation(
                                            "scan-dot-pulse",
                                            Animation::new(Duration::from_millis(900))
                                                .repeat()
                                                .with_easing(pulsating_between(0.35, 1.0)),
                                            gpui::Styled::opacity,
                                        ),
                                )
                                .child("Scanning locally…"),
                        )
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
            .rounded(px(6.0))
            .bg(pal.bg_elevated)
            .border_1()
            .border_color(pal.border_subtle)
            .shadow(pal.control_shadows())
            .overflow_hidden()
            .child(
                div()
                    .id("undo-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_undo(window, cx);
                    }))
                    .w(px(29.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .active(|s| s.bg(pal.bg_active))
                    .child(icon(
                        icon_paths::UNDO,
                        13.5,
                        if can_undo {
                            pal.text_primary
                        } else {
                            pal.text_muted
                        },
                    )),
            )
            .child(div().w(px(1.0)).h(px(14.0)).bg(pal.border_subtle))
            .child(
                div()
                    .id("redo-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_redo(window, cx);
                    }))
                    .w(px(29.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .active(|s| s.bg(pal.bg_active))
                    .child(icon(
                        icon_paths::REDO,
                        13.5,
                        if can_redo {
                            pal.text_primary
                        } else {
                            pal.text_muted
                        },
                    )),
            )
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
                    .rounded(px(6.0))
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .shadow(pal.control_shadows())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(icon(icon_paths::CAPTURE, 13.5, pal.text_secondary))
                    .child("Capture")
                    .child(Self::render_kbd(DesktopBridge::capture_hotkey_label(), pal)),
            )
            .child(self.render_auto_watch_switch(pal, cx))
            .child(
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
                    .rounded(px(6.0))
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .shadow(pal.control_shadows())
                    .child(icon(
                        self.config.theme.switch_icon_path(),
                        14.0,
                        pal.text_secondary,
                    )),
            )
            .child(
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
                    .rounded(px(6.0))
                    .bg(if self.settings_open {
                        pal.accent_fill
                    } else {
                        pal.bg_elevated
                    })
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(if self.settings_open {
                        pal.accent_border
                    } else {
                        pal.border_subtle
                    })
                    .shadow(pal.control_shadows())
                    .child(icon(
                        icon_paths::SLIDERS,
                        14.0,
                        if self.settings_open {
                            pal.accent
                        } else {
                            pal.text_secondary
                        },
                    )),
            )
    }

    /// Spring-animated 4-segment Redaction Style switcher (`1 Blur | 2 Pixel | 3 Solid | 4 Label`).
    fn render_style_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const SEG_W: f32 = 72.0;
        const PAD: f32 = 3.0;
        let active_idx = Self::style_index(self.config.style);
        let target_x = PAD + (active_idx as f32) * SEG_W;
        let total_w = PAD * 2.0 + SEG_W * 4.0;

        let styles = [
            (RedactionStyle::Blur, "1", "Blur"),
            (RedactionStyle::Pixelate, "2", "Pixel"),
            (RedactionStyle::Solid, "3", "Solid"),
            (RedactionStyle::Label, "4", "Label"),
        ];

        div()
            .relative()
            .flex()
            .items_center()
            .w(px(total_w))
            .h(px(32.0))
            .p(px(PAD))
            .rounded(px(7.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .h(px(24.0))
                    .w(px(SEG_W))
                    .rounded(px(4.5))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.thumb_border)
                    .shadow(pal.thumb_shadows())
                    .with_spring(
                        "style-seg-thumb",
                        SpringAnimation::new(CRISP_SPRING).to(target_x),
                        |el, x| el.left(px(x)),
                    ),
            )
            .children(styles.into_iter().map(|(style, key_hint, label)| {
                let is_active = self.config.style == style;
                div()
                    .id(("style-seg", Self::style_index(style)))
                    .cursor_pointer()
                    .relative()
                    .w(px(SEG_W))
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_size(px(11.5))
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
                        this.handle_set_style(style, window, cx);
                    }))
                    .child(
                        div()
                            .font_family(Self::monospace_font())
                            .text_size(px(9.5))
                            .text_color(pal.text_muted)
                            .child(key_hint),
                    )
                    .child(label)
            }))
    }

    /// Spring-animated 3-segment Sensitivity Preset switcher (`Minimal | Balanced | Paranoid`).
    fn render_preset_switcher(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const SEG_W: f32 = 68.0;
        const PAD: f32 = 3.0;
        let active_idx = Self::preset_index(self.config.preset);
        let target_x = PAD + (active_idx as f32) * SEG_W;
        let total_w = PAD * 2.0 + SEG_W * 3.0;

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
            .h(px(32.0))
            .p(px(PAD))
            .rounded(px(6.0))
            .bg(pal.bg_track)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .absolute()
                    .top(px(PAD))
                    .h(px(24.0))
                    .w(px(SEG_W))
                    .rounded(px(4.0))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.thumb_border)
                    .shadow(pal.thumb_shadows())
                    .with_spring(
                        "preset-seg-thumb",
                        SpringAnimation::new(CRISP_SPRING).to(target_x),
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
            ("1-4".to_string(), "Style"),
            ("B".to_string(), "Split"),
            ("H".to_string(), "Overlays"),
            ("⇧⏎".to_string(), "Copy & Hide"),
        ];

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(44.0))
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
                    .gap_3()
                    .children(hints.into_iter().map(|(key, label)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(Self::render_kbd(key, pal))
                            .child(label)
                    })),
            )
            .child("Zero telemetry · Zero disk writes")
            .into_any_element()
    }

    fn format_status_summary(&self, session: &LoadedImage) -> String {
        match self.scan {
            ScanState::Pending => return "Scanning…".into(),
            ScanState::Failed => return "Scan failed".into(),
            ScanState::Reviewed => return "Manually reviewed".into(),
            ScanState::Ready | ScanState::Empty => {}
        }
        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        let total_count = session.detections.len();
        let base = if total_count == 0 {
            "0 found".to_string()
        } else {
            format!("{enabled_count} hidden")
        };
        match (session.scan_ms, session.backend_name) {
            (Some(ms), Some(backend)) => format!("{base} · {ms} ms · {backend}"),
            (Some(ms), None) => format!("{base} · {ms} ms"),
            _ => base,
        }
    }

    pub(super) fn render_bottom_bar(
        &self,
        pal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return Self::render_empty_bottom_bar(pal);
        };
        let status_summary = self.format_status_summary(session);

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_3()
            .gap_y_2()
            .min_h(px(56.0))
            .px_5()
            .py_2()
            .border_t_1()
            .border_color(pal.border_subtle)
            .bg(pal.bg_chrome)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(
                                if self.scan == ScanState::Ready {
                                    pal.jade
                                } else {
                                    pal.accent
                                },
                            ))
                            .child(status_summary),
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
                    .rounded(px(6.0))
                    .px_3()
                    .py_2()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .text_size(px(12.0))
                    .child("Confirm manual review")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_manual_review(window, cx);
                    })),
            )
            .child(
                div()
                    .id("retry-scan")
                    .cursor_pointer()
                    .rounded(px(6.0))
                    .px_3()
                    .py_2()
                    .bg(pal.accent)
                    .hover(|s| s.bg(pal.accent_hover))
                    .text_color(pal.accent_text)
                    .text_size(px(12.0))
                    .child("Retry scan")
                    .on_click(cx.listener(|this, _, window, cx| this.retry_scan(window, cx))),
            )
            .into_any_element()
    }

    fn render_bottom_actions(&self, pal: &Palette, cx: &Context<Self>) -> AnyElement {
        if self.scan == ScanState::Failed {
            return Self::render_failed_actions(pal, cx);
        }
        let copied = self.copied_confirm;

        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("save-png-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_save_png(window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_3()
                    .h(px(34.0))
                    .rounded(px(6.0))
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .shadow(pal.control_shadows())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(icon(icon_paths::DOWNLOAD, 13.0, pal.text_secondary))
                    .child("Save PNG")
                    .child(Self::render_kbd(format!("{}S", Self::shortcut_mod()), pal)),
            )
            .child(
                div()
                    .id("copy-clean-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_copy_clean(window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .h(px(34.0))
                    .rounded(px(6.0))
                    .bg(if copied { pal.jade } else { pal.accent })
                    .hover(|s| s.bg(if copied { pal.jade } else { pal.accent_hover }))
                    .active(|s| s.bg(if copied { pal.jade } else { pal.accent_active }))
                    .shadow(pal.primary_shadows())
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent_text)
                    .child(icon(
                        if copied {
                            icon_paths::CHECK
                        } else {
                            icon_paths::COPY
                        },
                        13.5,
                        pal.accent_text,
                    ))
                    .child(if copied {
                        "Copied clean PNG"
                    } else if self.scan == ScanState::Reviewed {
                        "Copy reviewed image"
                    } else {
                        "Copy clean image"
                    })
                    .when(!copied, |this| this.child(Self::render_kbd_on_accent("⏎"))),
            )
            .into_any_element()
    }

    pub(super) fn render_floating_toast(toast: &Toast, pal: &Palette) -> impl IntoElement {
        let (bg, border, fg, dot) = if toast.is_error {
            (pal.warn_bg, pal.warn_border, pal.warn_text, pal.accent)
        } else {
            (pal.jade_bg, pal.jade_border, pal.jade_text, pal.jade)
        };

        div()
            .absolute()
            .right_5()
            .bottom(px(68.0))
            .flex()
            .items_center()
            .gap_2()
            .px_3p5()
            .py_2()
            .rounded(px(6.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow(pal.stage_shadows())
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(fg)
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot))
            .child(toast.message.clone())
            .with_animation(
                ("floating-toast", toast.generation as usize),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                |el, delta| el.opacity(delta).mb(px((delta - 1.0) * 8.0)),
            )
    }
}
