//! Slide-over monochrome Settings sheet for workflow toggles, OCR engine, regional packs, padding, and allowlist.

use std::time::Duration;

use ashfade_core::Region;
use gpui::{
    Animation, AnimationExt, Context, MouseButton, SpringAnimation, Window, div, ease_out_quint,
    prelude::*, px,
};

use super::{AshFadeWorkspace, UpdateUiState};
use crate::config::AppConfig;
#[cfg(target_os = "macos")]
use crate::config::OcrEngineKind;
use crate::icons::{icon, paths as icon_paths};
use crate::motion::{
    SPRING_SHEET, render_liquid_toggle, render_rolling_readout, render_scanning_shimmer_pill,
};
use crate::theme::Palette;

impl AshFadeWorkspace {
    fn render_settings_section_label(label: &'static str, pal: &Palette) -> impl IntoElement {
        div()
            .text_size(px(10.5))
            .font_family(Self::monospace_font())
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(pal.text_muted)
            .child(label)
    }

    fn render_settings_toggle_row(
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        active: bool,
        pal: &Palette,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .flex()
            .items_center()
            .gap_3()
            .px_3p5()
            .py_3()
            .hover(|s| s.bg(pal.bg_hover))
            .active(|s| s.bg(pal.bg_active))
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
            .child(render_liquid_toggle(id, active, pal.accent, pal))
    }

    #[cfg(target_os = "macos")]
    fn render_ocr_engine_card(
        idx: usize,
        kind: OcrEngineKind,
        title: &'static str,
        desc: &'static str,
        active: bool,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(("ocr-engine-opt", idx))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.handle_set_ocr_engine(kind, window, cx);
            }))
            .flex_1()
            .px_2p5()
            .py_2()
            .rounded(px(8.0))
            .bg(if active {
                pal.accent_bg
            } else {
                pal.bg_surface
            })
            .hover(move |s| {
                if active {
                    s.bg(pal.accent_bg).border_color(pal.accent)
                } else {
                    s.bg(pal.bg_hover).border_color(pal.border_strong)
                }
            })
            .border_1()
            .border_color(if active {
                pal.accent_border
            } else {
                pal.border_default
            })
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if active {
                        pal.accent_text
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
    }

    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn render_settings_ocr_engine(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        {
            let options = [
                (OcrEngineKind::Auto, "Auto", "Vision first"),
                (OcrEngineKind::AppleVision, "Vision", "Native ANE"),
                (OcrEngineKind::Ocrs, "ocrs", "Pure Rust"),
            ];
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::render_settings_section_label(
                    "OFFLINE OCR ENGINE",
                    pal,
                ))
                .child(
                    div().flex().items_center().gap_2().children(
                        options
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (kind, title, desc))| {
                                let active = self.config.ocr_engine == kind;
                                Self::render_ocr_engine_card(
                                    idx, kind, title, desc, active, pal, cx,
                                )
                            }),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .child("Auto falls back to offline ocrs if Apple Vision is unavailable."),
                )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (self, cx);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::render_settings_section_label(
                    "OFFLINE OCR ENGINE",
                    pal,
                ))
                .child(
                    div()
                        .p_3()
                        .rounded(px(8.0))
                        .bg(pal.bg_surface)
                        .border_1()
                        .border_color(pal.border_default)
                        .text_size(px(11.5))
                        .text_color(pal.text_secondary)
                        .child("Pure-Rust ocrs (embedded ONNX models)"),
                )
        }
    }

    fn render_settings_regions(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let packs = [
            (Region::India, "India", "Aadhaar · PAN"),
            (Region::Us, "US", "SSN"),
            (Region::Eu, "EU", "VAT IDs"),
        ];

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::render_settings_section_label(
                "REGIONAL PII PACKS",
                pal,
            ))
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
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(8.0))
                                    .bg(if active {
                                        pal.accent_bg
                                    } else {
                                        pal.bg_surface
                                    })
                                    .hover(move |s| {
                                        if active {
                                            s.bg(pal.accent_bg).border_color(pal.accent)
                                        } else {
                                            s.bg(pal.bg_hover).border_color(pal.border_strong)
                                        }
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        pal.accent_border
                                    } else {
                                        pal.border_default
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if active {
                                                        pal.accent_text
                                                    } else {
                                                        pal.text_primary
                                                    })
                                                    .child(name),
                                            )
                                            .when(active, |el| {
                                                el.child(icon(
                                                    icon_paths::CHECK,
                                                    11.0,
                                                    pal.accent_text,
                                                ))
                                            }),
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
        let pad_gen = self.padding_generation as usize;
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_3p5()
            .py_3()
            .rounded(px(8.0))
            .bg(pal.bg_surface)
            .border_1()
            .border_color(pal.border_default)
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
                    .rounded(px(6.0))
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.border_default)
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
                            .active(|s| s.bg(pal.bg_active))
                            .child(icon(icon_paths::MINUS, 11.5, pal.text_primary)),
                    )
                    .child(
                        div()
                            .min_w(px(46.0))
                            .px_2()
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_l_1()
                            .border_r_1()
                            .border_color(pal.border_subtle)
                            .child(render_rolling_readout(
                                "padding-px",
                                pad_gen,
                                format!("{} px", self.config.padding_px),
                                Self::monospace_font(),
                                pal.text_primary,
                                11.5,
                            )),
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
                            .active(|s| s.bg(pal.bg_active))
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
                    .child(Self::render_settings_section_label(
                        "ALLOWLIST (NEVER REDACT)",
                        pal,
                    ))
                    .child(
                        div()
                            .id("reset-allowlist-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_reset_allowlist(window, cx);
                            }))
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.accent_text)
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
                            .gap_1p5()
                            .max_w(px(290.0))
                            .px_2()
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .bg(pal.bg_surface)
                            .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
                            .border_1()
                            .border_color(pal.border_default)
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
                            .gap_1p5()
                            .px_2()
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .bg(pal.teal_bg)
                            .hover(|s| s.border_color(pal.red_border))
                            .border_1()
                            .border_color(pal.teal_border)
                            .text_size(px(11.0))
                            .font_family(Self::monospace_font())
                            .text_color(pal.teal_text)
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
            .h(px(52.0))
            .border_b_1()
            .border_color(pal.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(14.0))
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
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .active(|s| s.bg(pal.bg_active))
                    .child(icon(icon_paths::CLOSE, 14.0, pal.text_secondary)),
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
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .rounded(px(8.0))
                        .bg(pal.red_bg)
                        .border_1()
                        .border_color(pal.red_border)
                        .text_size(px(11.5))
                        .text_color(pal.red_text)
                        .child(icon(icon_paths::ALERT, 14.0, pal.red_text))
                        .child(
                            "Could not parse config.toml — changes are temporary until repaired.",
                        ),
                )
            })
            .child(Self::render_settings_section_label("WORKFLOW", pal))
            .child(
                // Geist "Draw each border once" grouped settings card
                div()
                    .rounded(px(8.0))
                    .bg(pal.bg_surface)
                    .border_1()
                    .border_color(pal.border_default)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(Self::render_settings_toggle_row(
                        "set-auto-copy",
                        "Auto-Copy on paste",
                        "Copy clean PNG automatically after scanning",
                        self.config.auto_copy,
                        pal,
                        |this, _, cx| this.handle_toggle_auto_copy(cx),
                        cx,
                    ))
                    .child(div().h(px(1.0)).w_full().bg(pal.border_subtle))
                    .child(Self::render_settings_toggle_row(
                        "set-detect-qr",
                        "Detect QR codes",
                        "Hide 2FA TOTP, Wi-Fi, and auth QR codes",
                        self.config.detect_qr_codes,
                        pal,
                        Self::handle_toggle_detect_qr,
                        cx,
                    ))
                    .child(div().h(px(1.0)).w_full().bg(pal.border_subtle))
                    .child(Self::render_settings_toggle_row(
                        "set-scan-anim",
                        "Scanline animation",
                        "Optical sweep when detections appear",
                        self.config.scan_animation,
                        pal,
                        |this, _, cx| this.handle_toggle_scan_animation(cx),
                        cx,
                    )),
            )
    }

    pub(super) fn handle_menu_check_for_updates(&mut self, cx: &mut Context<Self>) {
        if !self.settings_open {
            self.settings_open = true;
            self.settings_generation = self.settings_generation.wrapping_add(1);
        }
        self.handle_check_for_updates(cx);
    }

    pub(super) fn handle_check_for_updates(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            UpdateUiState::Checking | UpdateUiState::Installing { .. }
        ) {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        let update_gen = self.update_generation;
        self.update_state = UpdateUiState::Checking;
        cx.notify();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let exe = std::env::current_exe()
                        .map_err(|err| anyhow::anyhow!("locating executable: {err}"))?;
                    ashfade_update::check_for_updates(
                        env!("CARGO_PKG_VERSION"),
                        &exe,
                        ashfade_update::BinaryRole::App,
                    )
                })
                .await;

            let _ = this.update(cx, |view, cx| {
                if view.update_generation != update_gen {
                    return;
                }
                view.update_state = match result {
                    Ok(check) if check.status == ashfade_update::UpdateStatus::UpToDate => {
                        UpdateUiState::UpToDate {
                            latest_tag: check.latest_tag,
                        }
                    }
                    Ok(check) => UpdateUiState::Available(check),
                    Err(err) => UpdateUiState::Failed {
                        message: format!("{err:#}"),
                        release_url: ashfade_update::release_page_url(None),
                    },
                };
                cx.notify();
            });
        });
        self.update_task = Some(task);
    }

    fn handle_install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let UpdateUiState::Available(check) = &self.update_state else {
            return;
        };
        let ashfade_update::InstallCapability::CanInstall(target) = &check.install_capability
        else {
            return;
        };
        let tag = check.latest_tag.clone();
        let release_url = check.release_url.clone();
        let target = target.clone();

        self.update_generation = self.update_generation.wrapping_add(1);
        let update_gen = self.update_generation;
        self.update_state = UpdateUiState::Installing { tag: tag.clone() };
        cx.notify();

        let task = cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    ashfade_update::download_and_install(env!("CARGO_PKG_VERSION"), &tag, &target)
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                if view.update_generation != update_gen {
                    return;
                }
                match result {
                    Ok(installed) => {
                        let msg = format!(
                            "Installed {} · Click Restart AshFade to apply",
                            installed.tag
                        );
                        view.update_state = UpdateUiState::Installed(installed);
                        view.show_toast(msg, false, window, cx);
                    }
                    Err(err) => {
                        view.update_state = UpdateUiState::Failed {
                            message: format!("{err:#}"),
                            release_url,
                        };
                    }
                }
                cx.notify();
            });
        });
        self.update_task = Some(task);
    }

    fn handle_restart_after_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let UpdateUiState::Installed(installed) = &self.update_state else {
            return;
        };
        match ashfade_update::spawn_relaunch_after_exit(&installed.target) {
            Ok(()) => cx.quit(),
            Err(err) => self.show_toast(format!("Could not relaunch: {err:#}"), true, window, cx),
        }
    }

    fn render_update_open_releases_btn(
        id: &'static str,
        label: &'static str,
        url: String,
        primary: bool,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .cursor_pointer()
            .flex_shrink_0()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.open_url(&url);
            }))
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(28.0))
            .px_2p5()
            .rounded(px(6.0))
            .bg(if primary { pal.cta_bg } else { pal.bg_elevated })
            .hover(move |s| {
                if primary {
                    s.bg(pal.cta_hover)
                } else {
                    s.bg(pal.bg_hover).border_color(pal.border_strong)
                }
            })
            .active(move |s| {
                if primary {
                    s.bg(pal.cta_active)
                } else {
                    s.bg(pal.bg_active)
                }
            })
            .border_1()
            .border_color(if primary {
                pal.cta_bg
            } else {
                pal.border_default
            })
            .shadow(if primary {
                pal.primary_shadows()
            } else {
                pal.control_shadows()
            })
            .text_size(px(11.5))
            .font_weight(if primary {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .text_color(if primary {
                pal.cta_text
            } else {
                pal.text_primary
            })
            .whitespace_nowrap()
            .child(label)
            .child(icon(
                icon_paths::ARROW_RIGHT,
                11.5,
                if primary {
                    pal.cta_text
                } else {
                    pal.text_secondary
                },
            ))
    }

    fn render_update_available_body(
        check: &ashfade_update::UpdateCheck,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let can_install = check.can_auto_install();
        let reason = check.install_unavailable_reason().map(str::to_owned);
        let url = check.release_url.clone();
        div()
            .pt_2p5()
            .border_t_1()
            .border_color(pal.border_subtle)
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
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.accent_text)
                            .child(format!("Update available: {}", check.latest_tag)),
                    )
                    .child(
                        div()
                            .font_family(Self::monospace_font())
                            .text_size(px(10.5))
                            .text_color(pal.text_muted)
                            .child(format!("v{} → {}", check.current, check.latest_tag)),
                    ),
            )
            .when_some(reason, |el, note| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .whitespace_normal()
                        .child(note),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(can_install, |el| {
                        el.child(
                            div()
                                .id("update-install-btn")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.handle_install_update(window, cx);
                                }))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .h(px(28.0))
                                .px_2p5()
                                .rounded(px(6.0))
                                .bg(pal.cta_bg)
                                .hover(|s| s.bg(pal.cta_hover))
                                .active(|s| s.bg(pal.cta_active))
                                .shadow(pal.primary_shadows())
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.cta_text)
                                .child(icon(icon_paths::DOWNLOAD, 12.0, pal.cta_text))
                                .child("Download & install"),
                        )
                    })
                    .child(Self::render_update_open_releases_btn(
                        "update-open-release",
                        if can_install {
                            "Release notes"
                        } else {
                            "Open release page"
                        },
                        url,
                        !can_install,
                        pal,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_update_installed_body(
        info: &ashfade_update::InstalledUpdate,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .pt_2p5()
            .border_t_1()
            .border_color(pal.border_subtle)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.green_text)
                    .child(icon(icon_paths::CHECK, 12.5, pal.green_text))
                    .child(format!("{} installed and verified", info.tag)),
            )
            .child(
                div()
                    .id("update-restart-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_restart_after_update(window, cx);
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(30.0))
                    .px_3()
                    .rounded(px(6.0))
                    .bg(pal.cta_bg)
                    .hover(|s| s.bg(pal.cta_hover))
                    .active(|s| s.bg(pal.cta_active))
                    .shadow(pal.primary_shadows())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.cta_text)
                    .child(format!("Restart AshFade to use {}", info.tag)),
            )
            .into_any_element()
    }

    fn render_update_failed_body(
        message: &str,
        release_url: &str,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .pt_2()
            .border_t_1()
            .border_color(pal.border_subtle)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_1p5()
                    .text_size(px(11.0))
                    .text_color(pal.red_text)
                    .child(icon(icon_paths::ALERT, 13.0, pal.red_text))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(message.to_owned()),
                    ),
            )
            .child(div().flex().items_center().gap_2().child(
                Self::render_update_open_releases_btn(
                    "update-open-failed",
                    "Open Releases",
                    release_url.to_owned(),
                    false,
                    pal,
                    cx,
                ),
            ))
            .into_any_element()
    }

    fn render_update_status_body(
        &self,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        match &self.update_state {
            UpdateUiState::Idle => None,
            UpdateUiState::Checking => Some(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .child(render_scanning_shimmer_pill(
                        "settings-update-check",
                        "Checking GitHub Releases…",
                        pal,
                    ))
                    .into_any_element(),
            ),
            UpdateUiState::UpToDate { latest_tag } => Some(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.green_text)
                            .child(icon(icon_paths::CHECK, 12.5, pal.green_text))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("Up to date ({latest_tag})")),
                            ),
                    )
                    .child(Self::render_update_open_releases_btn(
                        "update-releases-up-to-date",
                        "Releases",
                        ashfade_update::release_page_url(Some(latest_tag)),
                        false,
                        pal,
                        cx,
                    ))
                    .into_any_element(),
            ),
            UpdateUiState::Available(check) => {
                Some(Self::render_update_available_body(check, pal, cx))
            }
            UpdateUiState::Installing { tag } => Some(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(render_scanning_shimmer_pill(
                        "settings-update-install",
                        "Downloading & verifying signature…",
                        pal,
                    ))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_family(Self::monospace_font())
                            .text_color(pal.text_muted)
                            .child(format!("Verifying Ed25519 + SHA-256 for {tag}")),
                    )
                    .into_any_element(),
            ),
            UpdateUiState::Installed(info) => {
                Some(Self::render_update_installed_body(info, pal, cx))
            }
            UpdateUiState::Failed {
                message,
                release_url,
            } => Some(Self::render_update_failed_body(
                message,
                release_url,
                pal,
                cx,
            )),
        }
    }

    fn render_settings_updates(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let busy = matches!(
            self.update_state,
            UpdateUiState::Checking | UpdateUiState::Installing { .. }
        );
        let btn_label = match &self.update_state {
            UpdateUiState::Checking => "Checking…",
            UpdateUiState::Installing { .. } => "Installing…",
            UpdateUiState::Idle => "Check now",
            _ => "Recheck",
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::render_settings_section_label("UPDATES", pal))
            .child(
                div()
                    .px_3p5()
                    .py_3()
                    .rounded(px(8.0))
                    .bg(pal.bg_surface)
                    .border_1()
                    .border_color(pal.border_default)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(pal.text_primary)
                                            .child(format!(
                                                "AshFade v{}",
                                                env!("CARGO_PKG_VERSION")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(pal.text_muted)
                                            .whitespace_normal()
                                            .child("Manual check · offline at rest"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("check-updates-btn")
                                    .flex_shrink_0()
                                    .when(!busy, gpui::Styled::cursor_pointer)
                                    .when(!busy, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.handle_check_for_updates(cx);
                                        }))
                                        .hover(|s| {
                                            s.bg(pal.bg_hover).border_color(pal.border_strong)
                                        })
                                        .active(|s| s.bg(pal.bg_active))
                                    })
                                    .opacity(if busy { 0.55 } else { 1.0 })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(28.0))
                                    .px_3()
                                    .rounded(px(6.0))
                                    .bg(pal.bg_elevated)
                                    .border_1()
                                    .border_color(pal.border_default)
                                    .shadow(pal.control_shadows())
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .whitespace_nowrap()
                                    .child(btn_label),
                            ),
                    )
                    .when_some(
                        self.render_update_status_body(pal, cx),
                        gpui::ParentElement::child,
                    ),
            )
    }

    pub(super) fn render_settings_drawer(
        &self,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let cfg_path = AppConfig::config_path().map_or_else(
            || "~/.config/ashfade/config.toml".into(),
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
            .top(px(50.0))
            .left_0()
            .right_0()
            .bottom_0()
            .bg(pal.backdrop_scrim)
            .flex()
            .justify_end()
            .overflow_hidden()
            .child(
                div()
                    .id("settings-panel")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .w(px(372.0))
                    .h_full()
                    .bg(pal.bg_chrome)
                    .border_l_1()
                    .border_color(pal.border_default)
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
                            .gap_5()
                            .child(self.render_settings_workflow(pal, cx))
                            .child(self.render_settings_ocr_engine(pal, cx))
                            .child(self.render_settings_regions(pal, cx))
                            .child(self.render_settings_padding(pal, cx))
                            .child(self.render_settings_allowlist(pal, cx))
                            .child(self.render_settings_updates(pal, cx)),
                    )
                    .child(
                        div()
                            .px_5()
                            .py_3p5()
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
                    .with_spring(
                        ("settings-slide", drawer_gen),
                        SpringAnimation::new(SPRING_SHEET).to(1.0_f32).from(0.0_f32),
                        |el, delta| {
                            el.mr(px((delta - 1.0) * 40.0))
                                .opacity(delta.clamp(0.0, 1.0))
                        },
                    ),
            )
            .with_animation(
                ("settings-fade", drawer_gen),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                gpui::Styled::opacity,
            )
    }
}
