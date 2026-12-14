//! Main GPUI view implementing the Kakusu M2 MVP workflow:
//! `Paste (Cmd/Ctrl+V)` -> background OCR & detection overlay -> `Enter` -> clean PNG on clipboard.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Context, FocusHandle, RenderImage, SharedString, Task, Window, actions, div, img, prelude::*,
    px,
};
use image::RgbImage;
use kakusu_core::{
    Allowlist, Detection, OcrOutput, Preset, RedactionStyle, Region, SecretKind, redact_in_place,
};

use crate::clipboard;
use crate::theme::Theme;
use crate::worker::{
    OcrEngineHandle, render_redacted_output, rgb_to_render_image, run_detectors_on_ocr,
};

#[allow(missing_docs)]
pub(crate) mod app_actions {
    use super::actions;
    actions!(
        kakusu,
        [
            PasteImage,
            CopyCleanImage,
            TogglePreview,
            EscapeAction,
            Quit
        ]
    );
}

use app_actions::{CopyCleanImage, EscapeAction, PasteImage, Quit, TogglePreview};

/// Active screenshot session kept strictly in memory (zero disk writes unless saved).
struct LoadedImage {
    original: Arc<RgbImage>,
    original_render: Arc<RenderImage>,
    redacted_render: Option<Arc<RenderImage>>,
    ocr: Option<OcrOutput>,
    detections: Vec<Detection>,
    scan_ms: Option<u128>,
}

/// Ephemeral feedback banner (e.g. `"Copied ✓"` or clipboard errors).
struct Toast {
    message: SharedString,
    is_error: bool,
}

/// Top-level Kakusu GPUI view entity.
pub(crate) struct KakusuWorkspace {
    focus_handle: FocusHandle,
    engine: OcrEngineHandle,
    style: RedactionStyle,
    preset: Preset,
    regions: Vec<Region>,
    allowlist: Allowlist,
    padding_px: u32,
    session: Option<LoadedImage>,
    show_original: bool,
    is_scanning: bool,
    show_scan_spinner: bool,
    scan_generation: u64,
    toast: Option<Toast>,
    scan_task: Option<Task<()>>,
    spinner_task: Option<Task<()>>,
    toast_task: Option<Task<()>>,
}

impl KakusuWorkspace {
    /// Creates a new workspace and begins warming the embedded OCR engine on a background thread.
    pub(crate) fn new(
        focus_handle: FocusHandle,
        auto_paste: bool,
        initial_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = OcrEngineHandle::default();

        // Warm the neural OCR engine immediately off the UI thread so the first paste feels instant.
        let warm_engine = engine.clone();
        cx.background_executor()
            .spawn(async move {
                warm_engine.warm();
            })
            .detach();

        let mut workspace = Self {
            focus_handle,
            engine,
            style: RedactionStyle::Blur,
            preset: Preset::Balanced,
            regions: Vec::new(),
            allowlist: Allowlist::default(),
            padding_px: 4,
            session: None,
            show_original: false,
            is_scanning: false,
            show_scan_spinner: false,
            scan_generation: 0,
            toast: None,
            scan_task: None,
            spinner_task: None,
            toast_task: None,
        };

        if let Some(path) = initial_file {
            match clipboard::load_image_file(&path) {
                Ok(rgb) => workspace.load_image(rgb, window, cx),
                Err(err) => workspace.show_toast(format!("Open failed: {err}"), true, window, cx),
            }
        } else if auto_paste {
            workspace.handle_paste(window, cx);
        }

        workspace
    }

    const fn paste_shortcut_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘V"
        } else {
            "Ctrl+V"
        }
    }

    const fn style_label(style: RedactionStyle) -> &'static str {
        match style {
            RedactionStyle::Blur => "Blur",
            RedactionStyle::Pixelate => "Pixelate",
            RedactionStyle::Solid => "Solid",
            RedactionStyle::Label => "Label",
        }
    }

    const fn next_style(style: RedactionStyle) -> RedactionStyle {
        match style {
            RedactionStyle::Blur => RedactionStyle::Pixelate,
            RedactionStyle::Pixelate => RedactionStyle::Solid,
            RedactionStyle::Solid => RedactionStyle::Label,
            RedactionStyle::Label => RedactionStyle::Blur,
        }
    }

    const fn preset_label(preset: Preset) -> &'static str {
        match preset {
            Preset::Minimal => "Minimal",
            Preset::Balanced => "Balanced",
            Preset::Paranoid => "Paranoid",
        }
    }

    const fn next_preset(preset: Preset) -> Preset {
        match preset {
            Preset::Balanced => Preset::Paranoid,
            Preset::Paranoid => Preset::Minimal,
            Preset::Minimal => Preset::Balanced,
        }
    }

    fn handle_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match clipboard::read_image(cx) {
            Ok(rgb) => self.load_image(rgb, window, cx),
            Err(err) => {
                tracing::debug!(?err, "clipboard paste had no image");
                self.show_toast(
                    "Clipboard does not contain an image — take a screenshot first",
                    true,
                    window,
                    cx,
                );
            }
        }
    }

    fn load_image(&mut self, rgb: RgbImage, window: &mut Window, cx: &mut Context<Self>) {
        self.release_gpu_textures(window, cx);

        let original_render = rgb_to_render_image(&rgb);
        let original = Arc::new(rgb);
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;

        self.session = Some(LoadedImage {
            original: Arc::clone(&original),
            original_render,
            redacted_render: None,
            ocr: None,
            detections: Vec::new(),
            scan_ms: None,
        });
        self.show_original = false;
        self.is_scanning = true;
        self.show_scan_spinner = false;
        self.toast = None;
        cx.notify();

        // Only reveal the scanning pill if OCR takes longer than 300 ms (avoids UI flicker).
        let spinner_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.is_scanning && view.scan_generation == generation {
                    view.show_scan_spinner = true;
                    cx.notify();
                }
            });
        });
        self.spinner_task = Some(spinner_task);

        let engine = self.engine.clone();
        let preset = self.preset;
        let style = self.style;
        let regions = self.regions.clone();
        let allowlist = self.allowlist.clone();
        let padding_px = self.padding_px;

        let scan_task = cx.spawn_in(window, async move |this, cx| {
            let scan_outcome = cx
                .background_executor()
                .spawn(async move {
                    let scan = engine.scan(&original, preset, &regions, &allowlist, padding_px)?;
                    let mut preview = (*original).clone();
                    redact_in_place(&mut preview, &scan.detections, style);
                    let redacted_render = rgb_to_render_image(&preview);
                    Ok::<_, anyhow::Error>((scan, redacted_render))
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                if view.scan_generation != generation {
                    return;
                }
                view.is_scanning = false;
                view.show_scan_spinner = false;
                view.spinner_task = None;

                match scan_outcome {
                    Ok((scan, redacted_render)) => {
                        if let Some(session) = view.session.as_mut() {
                            if let Some(old) = session.redacted_render.replace(redacted_render) {
                                cx.drop_image(old, Some(window));
                            }
                            session.ocr = Some(scan.ocr);
                            session.detections = scan.detections;
                            session.scan_ms = Some(scan.elapsed_ms);
                        }
                    }
                    Err(err) => {
                        tracing::error!(?err, "background OCR scan failed");
                        view.show_toast(format!("Scan error: {err}"), true, window, cx);
                    }
                }
                cx.notify();
            });
        });
        self.scan_task = Some(scan_task);
    }

    fn rebuild_redacted_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let mut preview = (*session.original).clone();
        redact_in_place(&mut preview, &session.detections, self.style);
        let new_render = rgb_to_render_image(&preview);
        if let Some(old) = session.redacted_render.replace(new_render) {
            cx.drop_image(old, Some(window));
        }
        cx.notify();
    }

    fn handle_copy_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste a screenshot first", true, window, cx);
            return;
        };
        if self.is_scanning {
            self.show_toast("Still scanning — one moment", false, window, cx);
            return;
        }

        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        match render_redacted_output(&session.original, &session.detections, self.style) {
            Ok((clean_rgb, clean_png)) => {
                match clipboard::write_image(cx, &clean_rgb, &clean_png) {
                    Ok(()) => {
                        let msg = if enabled_count == 0 {
                            "Copied ✓ (no secrets found)".to_string()
                        } else {
                            format!("Copied ✓ ({enabled_count} hidden, metadata stripped)")
                        };
                        self.show_toast(msg, false, window, cx);
                    }
                    Err(err) => {
                        tracing::error!(?err, "failed to write image to clipboard");
                        self.show_toast(format!("Clipboard write failed: {err}"), true, window, cx);
                    }
                }
            }
            Err(err) => {
                tracing::error!(?err, "failed to encode clean PNG");
                self.show_toast(format!("PNG encode failed: {err}"), true, window, cx);
            }
        }
    }

    fn handle_toggle_detection(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.session.as_mut()
            && let Some(det) = session.detections.get_mut(index)
        {
            det.enabled = !det.enabled;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_cycle_style(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.style = Self::next_style(self.style);
        self.rebuild_redacted_preview(window, cx);
    }

    fn handle_cycle_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preset = Self::next_preset(self.preset);
        if let Some(session) = self.session.as_mut()
            && let Some(ocr) = session.ocr.as_ref()
        {
            session.detections = run_detectors_on_ocr(
                ocr,
                session.original.width(),
                session.original.height(),
                self.preset,
                &self.regions,
                &self.allowlist,
                self.padding_px,
            );
            self.rebuild_redacted_preview(window, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.scan_generation = self.scan_generation.wrapping_add(1);
            self.scan_task = None;
            self.spinner_task = None;
            self.is_scanning = false;
            self.show_scan_spinner = false;
            self.show_original = false;
            self.toast = None;
            self.release_gpu_textures(window, cx);
            self.session = None;
            cx.notify();
        } else {
            cx.quit();
        }
    }

    fn release_gpu_textures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.take() {
            cx.drop_image(session.original_render, Some(window));
            if let Some(redacted) = session.redacted_render {
                cx.drop_image(redacted, Some(window));
            }
        }
    }

    fn show_toast(
        &mut self,
        message: impl Into<SharedString>,
        is_error: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toast = Some(Toast {
            message: message.into(),
            is_error,
        });
        cx.notify();

        let toast_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2400))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.toast = None;
                cx.notify();
            });
        });
        self.toast_task = Some(toast_task);
    }

    fn compute_fit_rect(img_w: u32, img_h: u32, window: &Window) -> (f32, f32, f32) {
        let vp = window.viewport_size();
        // Reserve vertical chrome: top header (~56px), bottom bar (~64px), and canvas padding (48px).
        let avail_w = (f32::from(vp.width) - 64.0).max(240.0);
        let avail_h = (f32::from(vp.height) - 184.0).max(180.0);
        let iw = (img_w as f32).max(1.0);
        let ih = (img_h as f32).max(1.0);
        // Never upscale tiny screenshots beyond 2x so text stays sharp.
        let scale = (avail_w / iw).min(avail_h / ih).min(2.0);
        (iw * scale, ih * scale, scale)
    }

    fn render_header(&self) -> impl IntoElement {
        let mode_pill = self.session.as_ref().map(|_| {
            let (label, bg, border, fg) = if self.show_original {
                (
                    "ORIGINAL (BEFORE) · Space to redact",
                    Theme::warn_bg(),
                    Theme::warn_border(),
                    Theme::warn_text(),
                )
            } else {
                (
                    "REDACTED PREVIEW · Space for original",
                    Theme::bg_elevated(),
                    Theme::border_subtle(),
                    Theme::text_secondary(),
                )
            };
            div()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_xs()
                .text_color(fg)
                .child(label)
        });

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(Theme::border_subtle())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("隠す  Kakusu"),
                    )
                    .when_some(mode_pill, gpui::ParentElement::child),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(self.show_scan_spinner, |this| {
                        this.child(
                            div()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .bg(Theme::bg_elevated())
                                .border_1()
                                .border_color(Theme::accent())
                                .text_xs()
                                .text_color(Theme::accent())
                                .child("Scanning locally…"),
                        )
                    })
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(Theme::offline_badge_bg())
                            .border_1()
                            .border_color(Theme::offline_badge_border())
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(Theme::offline_badge_text())
                            .child("● 100% OFFLINE"),
                    ),
            )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sample_chips = [
            SecretKind::ApiKey,
            SecretKind::Token,
            SecretKind::Email,
            SecretKind::NetworkAddress,
            SecretKind::EnvSecret,
        ];

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_8()
            .gap_4()
            .child(
                div()
                    .id("paste-drop-target")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_paste(window, cx);
                    }))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .w(px(580.0))
                    .h(px(320.0))
                    .rounded_xl()
                    .bg(Theme::bg_surface())
                    .hover(|s| s.bg(Theme::bg_elevated()))
                    .border_2()
                    .border_dashed()
                    .border_color(Theme::border_dashed())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Press")
                            .child(
                                div()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(Theme::bg_elevated())
                                    .border_1()
                                    .border_color(Theme::accent())
                                    .text_color(Theme::accent())
                                    .child(Self::paste_shortcut_label()),
                            )
                            .child("to paste a screenshot"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(Theme::text_secondary())
                            .child(
                                "Secrets are detected locally and irreversibly destroyed before copying back.",
                            ),
                    )
                    .child(div().flex().items_center().gap_2().pt_2().children(
                        sample_chips.into_iter().map(|kind| {
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(Theme::bg_elevated())
                                .border_1()
                                .border_color(Theme::border_subtle())
                                .text_xs()
                                .text_color(Theme::text_muted())
                                .child(kind.chip_label())
                        }),
                    )),
            )
            .when_some(self.toast.as_ref(), |this, toast| {
                this.child(Self::render_toast_pill(toast))
            })
    }

    fn render_working_canvas(
        &self,
        session: &LoadedImage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (display_w, display_h, scale) =
            Self::compute_fit_rect(session.original.width(), session.original.height(), window);

        let image_source = if self.show_original {
            Arc::clone(&session.original_render)
        } else {
            session
                .redacted_render
                .as_ref()
                .map_or_else(|| Arc::clone(&session.original_render), Arc::clone)
        };

        let overlays = session.detections.iter().enumerate().map(|(idx, det)| {
            let left = det.rect.x as f32 * scale;
            let top = det.rect.y as f32 * scale;
            let width = (det.rect.width as f32 * scale).max(8.0);
            let height = (det.rect.height as f32 * scale).max(8.0);

            let (border, fill, chip_bg, chip_text) = if det.enabled {
                Theme::kind_colors(det.kind)
            } else {
                (
                    Theme::disabled_box_border(),
                    Theme::disabled_box_fill(),
                    Theme::bg_elevated(),
                    Theme::text_muted(),
                )
            };

            let chip_top = if top >= 18.0 { -17.0 } else { height + 2.0 };

            div()
                .id(("detection-box", idx))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.handle_toggle_detection(idx, window, cx);
                }))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .rounded_sm()
                .bg(fill)
                .border_1()
                .when(!det.enabled, gpui::Styled::border_dashed)
                .border_color(border)
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(chip_top))
                        .px_1p5()
                        .py_px()
                        .rounded_sm()
                        .bg(chip_bg)
                        .border_1()
                        .border_color(border)
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(chip_text)
                        .whitespace_nowrap()
                        .child(if det.enabled {
                            det.kind.chip_label()
                        } else {
                            "SKIPPED"
                        }),
                )
        });

        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .w(px(display_w))
                    .h(px(display_h))
                    .rounded_lg()
                    .border_1()
                    .border_color(Theme::border_subtle())
                    .shadow_lg()
                    .child(img(image_source).w(px(display_w)).h(px(display_h)))
                    .children(overlays),
            )
    }

    fn render_empty_bottom_bar() -> gpui::AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(Theme::border_subtle())
            .bg(Theme::bg_surface())
            .text_xs()
            .text_color(Theme::text_muted())
            .child(format!(
                "{} Paste · Enter Copy · Space Before/After · Esc Reset/Quit",
                Self::paste_shortcut_label()
            ))
            .child("Zero telemetry · Zero disk writes")
            .into_any_element()
    }

    fn format_status_summary(&self, session: &LoadedImage) -> String {
        if self.is_scanning {
            return "Detecting secrets…".to_string();
        }
        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        let total_count = session.detections.len();
        let base = if total_count == 0 {
            "0 secrets found".to_string()
        } else {
            let item_word = if enabled_count == 1 { "item" } else { "items" };
            format!("{enabled_count} {item_word} hidden")
        };
        match session.scan_ms {
            Some(ms) => format!("{base} · {ms} ms"),
            None => base,
        }
    }

    fn render_bottom_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return Self::render_empty_bottom_bar();
        };
        let status_summary = self.format_status_summary(session);

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(Theme::border_subtle())
            .bg(Theme::bg_surface())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(Theme::text_primary())
                            .child(status_summary),
                    )
                    .child(
                        div()
                            .id("style-cycle-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_cycle_style(window, cx);
                            }))
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .bg(Theme::bg_elevated())
                            .hover(|s| s.bg(Theme::bg_hover()))
                            .border_1()
                            .border_color(Theme::border_subtle())
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .child(format!("Style: {} ▾", Self::style_label(self.style))),
                    )
                    .child(
                        div()
                            .id("preset-cycle-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_cycle_preset(window, cx);
                            }))
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .bg(Theme::bg_elevated())
                            .hover(|s| s.bg(Theme::bg_hover()))
                            .border_1()
                            .border_color(Theme::border_subtle())
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .child(format!("Preset: {} ▾", Self::preset_label(self.preset))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when_some(self.toast.as_ref(), |this, toast| {
                        this.child(Self::render_toast_pill(toast))
                    })
                    .child(
                        div()
                            .id("copy-clean-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.handle_copy_clean(window, cx);
                            }))
                            .px_4()
                            .py_1p5()
                            .rounded_md()
                            .bg(Theme::primary_btn_bg())
                            .hover(|s| s.bg(Theme::primary_btn_hover()))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(Theme::primary_btn_text())
                            .child("Copy clean image ⏎"),
                    ),
            )
            .into_any_element()
    }

    fn render_toast_pill(toast: &Toast) -> impl IntoElement {
        let (bg, border, fg) = if toast.is_error {
            (Theme::warn_bg(), Theme::warn_border(), Theme::warn_text())
        } else {
            (
                Theme::offline_badge_bg(),
                Theme::offline_badge_border(),
                Theme::offline_badge_text(),
            )
        };

        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(fg)
            .child(toast.message.clone())
    }
}

impl Render for KakusuWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if let Some(session) = self.session.as_ref() {
            self.render_working_canvas(session, window, cx)
                .into_any_element()
        } else {
            self.render_empty_state(cx).into_any_element()
        };

        div()
            .key_context("KakusuWorkspace")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &PasteImage, window, cx| {
                this.handle_paste(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyCleanImage, window, cx| {
                this.handle_copy_clean(window, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePreview, _, cx| {
                if this.session.is_some() {
                    this.show_original = !this.show_original;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &EscapeAction, window, cx| {
                this.handle_escape(window, cx);
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| {
                cx.quit();
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_canvas())
            .text_color(Theme::text_primary())
            .child(self.render_header())
            .child(body)
            .child(self.render_bottom_bar(cx))
    }
}
