//! Slide-in Settings drawer for workflow toggles, OCR engine, regional packs, padding, and allowlist.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Context, MouseButton, SharedString, SpringAnimation, Window, div,
    ease_out_quint, prelude::*, px, rgba,
};
use kakusu_core::Region;

use super::{CRISP_SPRING, KakusuWorkspace};
use crate::config::AppConfig;
#[cfg(target_os = "macos")]
use crate::config::OcrEngineKind;
use crate::icons::{icon, paths as icon_paths};
use crate::theme::Palette;

impl KakusuWorkspace {
    fn render_settings_toggle_row(
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        active: bool,
        pal: &Palette,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let knob_x = if active { 15.5_f32 } else { 2.5_f32 };
        div()
            .id(id)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .flex()
            .items_center()
            .gap_3()
            .p_2p5()
            .rounded(px(7.0))
            .bg(pal.bg_surface)
            .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.text_muted)
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .w(px(30.0))
                    .h(px(17.0))
                    .rounded_full()
                    .bg(if active { pal.jade } else { pal.border_strong })
                    .child(
                        div()
                            .absolute()
                            .top(px(2.5))
                            .w(px(12.0))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(pal.accent_text)
                            .shadow(pal.thumb_shadows())
                            .with_spring(
                                SharedString::from(format!("settings-knob-{id}")),
                                SpringAnimation::new(CRISP_SPRING).to(knob_x),
                                |el, x| el.left(px(x)),
                            ),
                    ),
            )
    }

    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn render_settings_ocr_engine(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        {
            let options = [
                (OcrEngineKind::Auto, "Auto", "Vision first"),
                (OcrEngineKind::AppleVision, "Apple Vision", "Native only"),
                (OcrEngineKind::Ocrs, "ocrs", "Pure Rust"),
            ];
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_muted)
                        .child("OFFLINE OCR ENGINE"),
                )
                .child(
                    div().flex().items_center().gap_2().children(
                        options
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (kind, title, desc))| {
                                let active = self.config.ocr_engine == kind;
                                div()
                                    .id(("ocr-engine-opt", idx))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.handle_set_ocr_engine(kind, window, cx);
                                    }))
                                    .flex_1()
                                    .p_2()
                                    .rounded(px(6.0))
                                    .bg(if active {
                                        pal.accent_fill
                                    } else {
                                        pal.bg_surface
                                    })
                                    .hover(|s| s.border_color(pal.border_strong))
                                    .border_1()
                                    .border_color(if active {
                                        pal.accent_border
                                    } else {
                                        pal.border_subtle
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if active {
                                                pal.accent
                                            } else {
                                                pal.text_primary
                                            })
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(pal.text_muted)
                                            .child(desc),
                                    )
                            }),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_secondary)
                        .child("Auto uses offline ocrs if Vision is slow or unavailable."),
                )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (self, cx);
            div()
                .p_2p5()
                .rounded(px(6.0))
                .bg(pal.bg_surface)
                .border_1()
                .border_color(pal.border_subtle)
                .text_size(px(11.5))
                .text_color(pal.text_secondary)
                .child("Offline OCR: Pure-Rust ocrs (embedded ONNX)")
        }
    }

    fn render_settings_regions(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let packs = [
            (Region::India, "India", "Aadhaar · PAN · +91"),
            (Region::Us, "US", "SSN"),
            (Region::Eu, "EU", "VAT IDs"),
        ];

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_muted)
                    .child("REGIONAL PII PACKS"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(
                        packs
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (region, name, desc))| {
                                let active = self.config.regions.contains(&region);
                                div()
                                    .id(("region-pack", idx))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.handle_toggle_region(region, window, cx);
                                    }))
                                    .flex_1()
                                    .p_2()
                                    .rounded(px(6.0))
                                    .bg(if active {
                                        pal.accent_fill
                                    } else {
                                        pal.bg_surface
                                    })
                                    .hover(|s| s.border_color(pal.border_strong))
                                    .border_1()
                                    .border_color(if active {
                                        pal.accent_border
                                    } else {
                                        pal.border_subtle
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if active {
                                                pal.accent
                                            } else {
                                                pal.text_primary
                                            })
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(pal.text_muted)
                                            .child(desc),
                                    )
                            }),
                    ),
            )
    }

    fn render_settings_padding(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .p_2p5()
            .rounded(px(6.0))
            .bg(pal.bg_surface)
            .border_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child("Redaction padding"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.text_muted)
                            .child("Extra border margin around secrets"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(28.0))
                    .rounded(px(5.0))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.border_subtle)
                    .overflow_hidden()
                    .child(
                        div()
                            .id("pad-dec-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_adjust_padding(-1, window, cx);
                            }))
                            .w(px(26.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(pal.bg_hover))
                            .child(icon(icon_paths::MINUS, 11.5, pal.text_primary)),
                    )
                    .child(
                        div()
                            .px_2p5()
                            .h_full()
                            .flex()
                            .items_center()
                            .border_l_1()
                            .border_r_1()
                            .border_color(pal.border_subtle)
                            .font_family(Self::monospace_font())
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(format!("{} px", self.config.padding_px)),
                    )
                    .child(
                        div()
                            .id("pad-inc-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_adjust_padding(1, window, cx);
                            }))
                            .w(px(26.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(pal.bg_hover))
                            .child(icon(icon_paths::PLUS, 11.5, pal.text_primary)),
                    ),
            )
    }

    fn render_settings_allowlist(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let exact_items = self.config.allowlist.exact.clone();
        let domain_items = self.config.allowlist.domains.clone();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_muted)
                            .child("ALLOWLIST (NEVER REDACT)"),
                    )
                    .child(
                        div()
                            .id("reset-allowlist-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_reset_allowlist(window, cx);
                            }))
                            .text_size(px(11.0))
                            .text_color(pal.accent)
                            .hover(gpui::Styled::underline)
                            .child("Reset defaults"),
                    ),
            )
            .child(div().text_size(px(11.0)).text_color(pal.text_muted).child(
                "Right-click any detected box on the canvas to add it here. Click × to remove.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(exact_items.into_iter().enumerate().map(|(idx, token)| {
                        div()
                            .id(("al-exact", idx))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_remove_allowlist_exact(idx, window, cx);
                            }))
                            .flex()
                            .items_center()
                            .gap_1()
                            .max_w(px(280.0))
                            .px_2()
                            .py_0p5()
                            .rounded(px(4.0))
                            .bg(pal.bg_surface)
                            .hover(|s| s.border_color(pal.accent_border))
                            .border_1()
                            .border_color(pal.border_subtle)
                            .text_size(px(11.0))
                            .font_family(Self::monospace_font())
                            .text_color(pal.text_primary)
                            .child(div().min_w_0().overflow_hidden().truncate().child(token))
                            .child(div().flex_shrink_0().text_color(pal.text_muted).child("×"))
                    }))
                    .children(domain_items.into_iter().enumerate().map(|(idx, dom)| {
                        div()
                            .id(("al-dom", idx))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_remove_allowlist_domain(idx, window, cx);
                            }))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded(px(4.0))
                            .bg(pal.jade_bg)
                            .hover(|s| s.border_color(pal.accent_border))
                            .border_1()
                            .border_color(pal.jade_border)
                            .text_size(px(11.0))
                            .font_family(Self::monospace_font())
                            .text_color(pal.jade_text)
                            .child(format!("*.{dom}"))
                            .child(div().text_color(pal.text_muted).child("×"))
                    })),
            )
    }

    fn render_settings_header(pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_4()
            .border_b_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(14.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child("Settings")
                    .child(Self::render_kbd(format!("{},", Self::shortcut_mod()), pal)),
            )
            .child(
                div()
                    .id("settings-close-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_open = false;
                        cx.notify();
                    }))
                    .w(px(26.0))
                    .h(px(26.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .child(icon(icon_paths::CLOSE, 13.5, pal.text_secondary)),
            )
    }

    fn render_settings_workflow(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.config.invalid_file, |this| {
                this.child(
                    div()
                        .p_2p5()
                        .rounded(px(6.0))
                        .bg(pal.accent_fill)
                        .border_1()
                        .border_color(pal.accent_border)
                        .text_size(px(11.5))
                        .text_color(pal.accent)
                        .child(
                            "Could not parse config.toml — changes are temporary until repaired.",
                        ),
                )
            })
            .child(Self::render_settings_toggle_row(
                "set-auto-copy",
                "Auto-Copy on paste",
                "Copy clean PNG automatically after scanning",
                self.config.auto_copy,
                pal,
                |this, _, cx| this.handle_toggle_auto_copy(cx),
                cx,
            ))
            .child(Self::render_settings_toggle_row(
                "set-detect-qr",
                "Detect QR codes",
                "Hide 2FA TOTP, Wi-Fi, and auth QR codes",
                self.config.detect_qr_codes,
                pal,
                Self::handle_toggle_detect_qr,
                cx,
            ))
            .child(Self::render_settings_toggle_row(
                "set-scan-anim",
                "Scanline animation",
                "420 ms laser sweep when detections appear",
                self.config.scan_animation,
                pal,
                |this, _, cx| this.handle_toggle_scan_animation(cx),
                cx,
            ))
    }

    pub(super) fn render_settings_drawer(
        &self,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let cfg_path = AppConfig::config_path().map_or_else(
            || "~/.config/kakusu/config.toml".into(),
            |p| p.display().to_string(),
        );
        let custom_count = self.config.custom_rules.len();
        let drawer_gen = self.settings_generation as usize;

        div()
            .id("settings-backdrop")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.settings_open = false;
                    cx.notify();
                }),
            )
            .absolute()
            .top(px(52.0))
            .left_0()
            .right_0()
            .bottom_0()
            .bg(rgba(0x0000_0048))
            .flex()
            .justify_end()
            .overflow_hidden()
            .child(
                div()
                    .id("settings-panel")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .w(px(364.0))
                    .h_full()
                    .bg(pal.bg_chrome)
                    .border_l_1()
                    .border_color(pal.border_strong)
                    .shadow(pal.stage_shadows())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(Self::render_settings_header(pal, cx))
                    .child(
                        div()
                            .id("settings-scroll-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_5()
                            .py_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(self.render_settings_workflow(pal, cx))
                            .child(self.render_settings_ocr_engine(pal, cx))
                            .child(self.render_settings_regions(pal, cx))
                            .child(self.render_settings_padding(pal, cx))
                            .child(self.render_settings_allowlist(pal, cx)),
                    )
                    .child(
                        div()
                            .px_5()
                            .py_3()
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(pal.text_secondary)
                                    .child(format!(
                                        "{custom_count} custom regex rule(s) loaded from TOML"
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_family(Self::monospace_font())
                                    .text_color(pal.text_muted)
                                    .child(cfg_path),
                            ),
                    )
                    .with_animation(
                        ("settings-slide", drawer_gen),
                        Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
                        |el, delta| el.mr(px((delta - 1.0) * 32.0)).opacity(delta),
                    ),
            )
            .with_animation(
                ("settings-fade", drawer_gen),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                gpui::Styled::opacity,
            )
    }
}
