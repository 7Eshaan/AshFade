//! Empty Atelier state and monochrome `.env` redaction specimen.

use std::time::Duration;

use ashfade_core::SecretKind;
use gpui::{
    Animation, AnimationExt, Context, MouseButton, Window, div, ease_out_quint, linear_color_stop,
    linear_gradient, prelude::*, px,
};

use super::AshFadeWorkspace;
use crate::desktop::DesktopBridge;
use crate::icons::{icon, paths as icon_paths};
use crate::theme::Palette;

impl AshFadeWorkspace {
    fn render_specimen_pill(
        id: &'static str,
        pal: &Palette,
        kind: SecretKind,
        label: &'static str,
        bar_width: f32,
        sheen_delay_offset: f32,
    ) -> impl IntoElement {
        let (stroke, fill_tint, _chip_bg, chip_border, chip_text) = pal.kind_colors(kind);
        let sheen_edge = gpui::hsla(stroke.h, stroke.s, stroke.l, 0.0);
        let sheen_core = gpui::hsla(
            stroke.h,
            stroke.s,
            stroke.l,
            if pal.is_dark() { 0.24 } else { 0.16 },
        );

        div()
            .relative()
            .overflow_hidden()
            .px_2()
            .py_0p5()
            .rounded(px(4.5))
            .bg(fill_tint)
            .border_1()
            .border_color(chip_border)
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(9.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(chip_text)
                    .child(label),
            )
            .child(
                div()
                    .relative()
                    .overflow_hidden()
                    .w(px(bar_width))
                    .h(px(9.0))
                    .rounded(px(2.5))
                    .bg(pal.border_default)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w(px(44.0))
                            .bg(linear_gradient(
                                90.0,
                                linear_color_stop(sheen_edge, 0.0),
                                linear_color_stop(sheen_core, 0.5),
                            ))
                            .with_animation(
                                id,
                                Animation::new(Duration::from_millis(820))
                                    .with_easing(ease_out_quint()),
                                move |el, t| {
                                    let shifted = ((t - sheen_delay_offset)
                                        / (1.0 - sheen_delay_offset))
                                        .clamp(0.0, 1.0);
                                    el.left(px(-44.0 + shifted * (bar_width + 52.0)))
                                },
                            ),
                    ),
            )
    }

    fn render_specimen_header(pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .pb_1()
            .text_size(px(11.0))
            .text_color(pal.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .children((0..3).map(|_| {
                                div()
                                    .w(px(6.5))
                                    .h(px(6.5))
                                    .rounded_full()
                                    .bg(pal.border_default)
                            })),
                    )
                    .child(
                        div()
                            .font_family(Self::monospace_font())
                            .text_color(pal.text_secondary)
                            .child(".env.production"),
                    ),
            )
            .child("Border-synthesized · 0 interior pixels sampled")
    }

    /// Miniature monochrome `.env` redaction specimen rendered inside the empty state
    /// so visitors immediately see AshFade's craft on the first frame.
    fn render_live_specimen(pal: &Palette) -> impl IntoElement {
        div()
            .w_full()
            .px_7()
            .py(px(18.0))
            .bg(pal.bg_track)
            .border_t_1()
            .border_color(pal.border_subtle)
            .flex()
            .flex_col()
            .gap_2p5()
            .child(Self::render_specimen_header(pal))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(12.0))
                    .font_family(Self::monospace_font())
                    .child(
                        div()
                            .text_color(pal.text_secondary)
                            .child("AWS_ACCESS_KEY_ID="),
                    )
                    .child(Self::render_specimen_pill(
                        "spec-sheen-1",
                        pal,
                        SecretKind::ApiKey,
                        "API KEY",
                        124.0,
                        0.10,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.0))
                    .font_family(Self::monospace_font())
                    .child(
                        div()
                            .text_color(pal.text_secondary)
                            .child("DATABASE_URL=postgres://"),
                    )
                    .child(Self::render_specimen_pill(
                        "spec-sheen-2",
                        pal,
                        SecretKind::EnvSecret,
                        "SECRET",
                        72.0,
                        0.26,
                    ))
                    .child(
                        div()
                            .text_color(pal.text_secondary)
                            .child("@db.internal:5432"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.0))
                    .font_family(Self::monospace_font())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().text_color(pal.text_secondary).child("LOCAL_BIND="))
                            .child(div().text_color(pal.text_primary).child("127.0.0.1")),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.green_text)
                            .child("Allowlisted"),
                    ),
            )
    }

    fn render_secondary_empty_btn(
        id: &'static str,
        icon_path: &'static str,
        label: &'static str,
        shortcut: String,
        pal: &Palette,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
            }))
            .flex()
            .items_center()
            .gap_1p5()
            .px_3()
            .h(px(36.0))
            .rounded(px(7.0))
            .bg(pal.bg_surface)
            .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(pal.border_default)
            .shadow(pal.control_shadows())
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(pal.text_primary)
            .child(icon(icon_path, 13.5, pal.text_secondary))
            .child(label)
            .child(Self::render_kbd(shortcut, pal))
    }

    fn render_empty_actions(pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let shortcut = Self::shortcut_mod();
        div()
            .flex()
            .items_center()
            .gap_2()
            .pt_1()
            .child(
                div()
                    .id("hero-paste-btn")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_paste(window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .h(px(36.0))
                    .rounded(px(7.0))
                    .bg(pal.cta_bg)
                    .hover(|s| s.bg(pal.cta_hover))
                    .active(|s| s.bg(pal.cta_active))
                    .shadow(pal.primary_shadows())
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.cta_text)
                    .child(icon(icon_paths::CLIPBOARD, 14.0, pal.cta_text))
                    .child("Paste screenshot")
                    .child(Self::render_kbd_on_cta(format!("{shortcut}V"), pal)),
            )
            .child(Self::render_secondary_empty_btn(
                "open-file-empty-btn",
                icon_paths::FOLDER,
                "Open",
                format!("{shortcut}O"),
                pal,
                |_, window, cx| Self::handle_open_file(window, cx),
                cx,
            ))
            .child(Self::render_secondary_empty_btn(
                "capture-empty-btn",
                icon_paths::CAPTURE,
                "Capture",
                DesktopBridge::capture_hotkey_label().to_string(),
                pal,
                |_, _, cx| Self::handle_capture_screen(cx),
                cx,
            ))
            .child(
                div()
                    .id("try-sample-btn")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_load_sample(window, cx);
                    }))
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_3()
                    .h(px(36.0))
                    .rounded(px(7.0))
                    .bg(pal.soft_fill)
                    .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.border_default)
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child("Try sample")
                    .child(icon(icon_paths::ARROW_RIGHT, 13.0, pal.text_secondary)),
            )
    }

    pub(super) fn render_empty_state(pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_8()
            .child(Self::render_atelier_backdrop(pal))
            .child(
                div()
                    .relative()
                    .w(px(648.0))
                    .rounded(px(12.0))
                    .bg(pal.bg_surface)
                    .border_1()
                    .border_color(pal.border_default)
                    .shadow(pal.stage_shadows())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("paste-drop-target")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_paste(window, cx);
                            }))
                            .px_7()
                            .pt_7()
                            .pb_6()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(26.0))
                                            .line_height(px(32.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(pal.text_primary)
                                            .child("Paste a screenshot. Hide every secret."),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .line_height(px(20.5))
                                            .text_color(pal.text_secondary)
                                            .child(
                                                "Detects API keys, .env values, tokens, emails, IPs, cards, and QR codes locally — then destroys their pixels before copying back to your clipboard.",
                                            ),
                                    ),
                            )
                            .child(Self::render_empty_actions(pal, cx)),
                    )
                    .child(Self::render_live_specimen(pal))
                    .with_animation(
                        "empty-hero-entrance",
                        Animation::new(Duration::from_millis(460)).with_easing(ease_out_quint()),
                        |el, delta| el.opacity(delta).mt(px((1.0 - delta) * 12.0)),
                    ),
            )
    }
}
