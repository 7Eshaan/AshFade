//! Main GPUI view implementing the full Kakusu workspace:
//! Paste / Drag-and-Drop / Open / Screen Capture / Auto-Watch -> background OCR ->
//! scanline sweep, draggable Before/After split slider, hover explanations, click toggle,
//! drag-to-add manual boxes, undo/redo -> Enter copy / Cmd+S save.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, ExternalPaths, FocusHandle, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point, RenderImage, SharedString,
    Task, Window, actions, canvas, div, img, prelude::*, px,
};
use image::RgbImage;
use kakusu_core::{
    BBox, Confidence, Detection, OcrOutput, Preset, RedactionStyle, SecretKind, redact_in_place,
};

use crate::capture;
use crate::clipboard;
use crate::config::AppConfig;
use crate::desktop::{DesktopBridge, DesktopEvent};
use crate::history::History;
use crate::theme::Palette;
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
            SavePng,
            OpenFile,
            Undo,
            Redo,
            TogglePreview,
            ToggleSplit,
            CaptureScreen,
            EscapeAction,
            Quit,
        ]
    );
}

use app_actions::{
    CaptureScreen, CopyCleanImage, EscapeAction, OpenFile, PasteImage, Quit, Redo, SavePng,
    TogglePreview, ToggleSplit, Undo,
};

/// Active display mode for the screenshot canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    /// Irreversibly redacted preview with interactive detection overlays (default).
    Redacted,
    /// Draggable Before/After split-screen comparison slider.
    Split,
    /// Unredacted original screenshot (Space toggle).
    Original,
}

/// Active screenshot session kept strictly in memory (zero disk writes unless user saves).
struct LoadedImage {
    original: Arc<RgbImage>,
    original_render: Arc<RenderImage>,
    redacted_render: Option<Arc<RenderImage>>,
    ocr: Option<OcrOutput>,
    detections: Vec<Detection>,
    history: History<Vec<Detection>>,
    scan_ms: Option<u128>,
}

/// Ephemeral feedback banner (e.g. `"Copied ✓"` or `"Auto-cleaned ✓"`).
struct Toast {
    message: SharedString,
    is_error: bool,
}

/// Active left-drag manual selection in window pixel coordinates.
#[derive(Debug, Clone, Copy)]
struct DragSelection {
    start: Point<Pixels>,
    current: Point<Pixels>,
}

/// Top-level Kakusu GPUI view entity.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct KakusuWorkspace {
    focus_handle: FocusHandle,
    desktop: Rc<DesktopBridge>,
    engine: OcrEngineHandle,
    config: AppConfig,
    session: Option<LoadedImage>,
    image_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag_selection: Option<DragSelection>,
    dragging_split: bool,
    split_ratio: f32,
    view_mode: ViewMode,
    hovered_detection: Option<usize>,
    is_scanning: bool,
    show_scan_spinner: bool,
    scan_anim_progress: Option<f32>,
    scan_generation: u64,
    last_watch_seen_hash: Option<u64>,
    last_watch_written_hash: Option<u64>,
    toast: Option<Toast>,
    scan_task: Option<Task<()>>,
    spinner_task: Option<Task<()>>,
    anim_task: Option<Task<()>>,
    toast_task: Option<Task<()>>,
    tray_flash_task: Option<Task<()>>,
    _desktop_poll_task: Task<()>,
    _watch_task: Task<()>,
}

impl KakusuWorkspace {
    /// Creates the workspace, loads TOML config, warms OCR in background, and starts
    /// non-blocking tray/hotkey + opt-in Auto-Watch loops.
    pub(crate) fn new(
        focus_handle: FocusHandle,
        desktop: Rc<DesktopBridge>,
        auto_paste: bool,
        initial_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = OcrEngineHandle::default();
        let config = AppConfig::load();

        // Warm the neural OCR engine off the UI thread so the first paste feels instant.
        let warm_engine = engine.clone();
        cx.background_executor()
            .spawn(async move {
                warm_engine.warm();
            })
            .detach();

        let desktop_poll_task = Self::spawn_desktop_event_loop(window, cx);
        let watch_task = Self::spawn_auto_watch_loop(window, cx);

        let mut workspace = Self {
            focus_handle,
            desktop,
            engine,
            config,
            session: None,
            image_bounds: Rc::new(Cell::new(None)),
            drag_selection: None,
            dragging_split: false,
            split_ratio: 0.5,
            view_mode: ViewMode::Redacted,
            hovered_detection: None,
            is_scanning: false,
            show_scan_spinner: false,
            scan_anim_progress: None,
            scan_generation: 0,
            last_watch_seen_hash: None,
            last_watch_written_hash: None,
            toast: None,
            scan_task: None,
            spinner_task: None,
            anim_task: None,
            toast_task: None,
            tray_flash_task: None,
            _desktop_poll_task: desktop_poll_task,
            _watch_task: watch_task,
        };

        if let Some(path) = initial_file {
            match clipboard::load_image_file(&path) {
                Ok(rgb) => workspace.load_image(rgb, false, window, cx),
                Err(err) => workspace.show_toast(format!("Open failed: {err}"), true, window, cx),
            }
        } else if auto_paste {
            workspace.handle_paste(window, cx);
        }

        workspace
    }

    fn spawn_desktop_event_loop(window: &Window, cx: &Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let ok = this.update_in(cx, |view, window, cx| {
                    let events = view.desktop.poll_events();
                    for ev in events {
                        match ev {
                            DesktopEvent::ShowWindow => {
                                cx.activate(true);
                                window.activate_window();
                            }
                            DesktopEvent::CaptureScreen => {
                                cx.activate(true);
                                window.activate_window();
                                view.handle_capture_screen(window, cx);
                            }
                            DesktopEvent::ToggleAutoWatch => {
                                view.handle_toggle_auto_watch(window, cx);
                            }
                            DesktopEvent::Quit => cx.quit(),
                        }
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
    }

    fn spawn_auto_watch_loop(window: &Window, cx: &Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let ok = this.update_in(cx, |view, window, cx| {
                    if !view.config.auto_watch || view.is_scanning {
                        return;
                    }
                    view.check_clipboard_for_auto_watch(window, cx);
                });
                if ok.is_err() {
                    break;
                }
            }
        })
    }

    fn check_clipboard_for_auto_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(rgb) = clipboard::read_image(cx) else {
            return;
        };
        let fp = clipboard::image_fingerprint(&rgb);
        if self.last_watch_seen_hash == Some(fp) || self.last_watch_written_hash == Some(fp) {
            return;
        }
        self.last_watch_seen_hash = Some(fp);
        tracing::info!(
            width = rgb.width(),
            height = rgb.height(),
            "auto-watch detected new screenshot on clipboard"
        );
        self.load_image(rgb, true, window, cx);
    }

    const fn shortcut_mod() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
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

    const fn confidence_label(confidence: Confidence) -> &'static str {
        match confidence {
            Confidence::High => "HIGH",
            Confidence::Medium => "MEDIUM",
            Confidence::Low => "LOW",
        }
    }

    fn handle_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match clipboard::read_image(cx) {
            Ok(rgb) => {
                self.last_watch_seen_hash = Some(clipboard::image_fingerprint(&rgb));
                self.load_image(rgb, false, window, cx);
            }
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

    fn handle_capture_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast("Capturing display…", false, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let captured = cx
                .background_executor()
                .spawn(async { capture::capture_primary_screen() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match captured {
                Ok(rgb) => view.load_image(rgb, false, window, cx),
                Err(err) => view.show_toast(format!("{err}"), true, window, cx),
            });
        })
        .detach();
    }

    fn handle_external_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths.paths() {
            match clipboard::load_image_file(path) {
                Ok(rgb) => {
                    self.load_image(rgb, false, window, cx);
                    return;
                }
                Err(err) => {
                    tracing::debug!(?path, ?err, "skipped non-image dropped path");
                }
            }
        }
        self.show_toast(
            "Dropped file is not a supported image (PNG / JPEG / WebP)",
            true,
            window,
            cx,
        );
    }

    fn handle_open_file(window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open screenshot".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |view, window, cx| {
                match clipboard::load_image_file(&path) {
                    Ok(rgb) => view.load_image(rgb, false, window, cx),
                    Err(err) => view.show_toast(format!("Open failed: {err}"), true, window, cx),
                }
            });
        })
        .detach();
    }

    fn handle_save_png(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste or open a screenshot first", true, window, cx);
            return;
        };
        if self.is_scanning {
            self.show_toast("Still scanning — one moment", false, window, cx);
            return;
        }

        let png_bytes =
            match render_redacted_output(&session.original, &session.detections, self.config.style)
            {
                Ok((_rgb, bytes)) => bytes,
                Err(err) => {
                    self.show_toast(format!("PNG encode failed: {err}"), true, window, cx);
                    return;
                }
            };

        let dir = AppConfig::default_dialog_dir();
        let rx = cx.prompt_for_new_path(&dir, Some("kakusu-redacted.png"));

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = rx.await else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("png");
            }
            let write_res = fs::write(&path, &png_bytes);
            let _ = this.update_in(cx, |view, window, cx| match write_res {
                Ok(()) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("image.png");
                    view.show_toast(
                        format!("Saved ✓ ({name}, metadata stripped)"),
                        false,
                        window,
                        cx,
                    );
                }
                Err(err) => view.show_toast(format!("Save failed: {err}"), true, window, cx),
            });
        })
        .detach();
    }

    fn load_image(
        &mut self,
        rgb: RgbImage,
        from_auto_watch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            history: History::default(),
            scan_ms: None,
        });
        self.image_bounds.set(None);
        self.drag_selection = None;
        self.dragging_split = false;
        self.hovered_detection = None;
        self.view_mode = ViewMode::Redacted;
        self.is_scanning = true;
        self.show_scan_spinner = false;
        self.scan_anim_progress = None;
        self.toast = None;
        cx.notify();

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
        let preset = self.config.preset;
        let style = self.config.style;
        let regions = self.config.regions.clone();
        let custom_rules = self.config.custom_rules.clone();
        let allowlist = self.config.allowlist.clone();
        let padding_px = self.config.padding_px;

        let scan_task = cx.spawn_in(window, async move |this, cx| {
            let scan_outcome = cx
                .background_executor()
                .spawn(async move {
                    let scan = engine.scan(
                        &original,
                        preset,
                        &regions,
                        &custom_rules,
                        &allowlist,
                        padding_px,
                    )?;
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
                        let found_any = !scan.detections.is_empty();
                        if let Some(session) = view.session.as_mut() {
                            if let Some(old) = session.redacted_render.replace(redacted_render) {
                                cx.drop_image(old, Some(window));
                            }
                            session.ocr = Some(scan.ocr);
                            session.detections = scan.detections;
                            session.history.clear();
                            session.scan_ms = Some(scan.elapsed_ms);
                        }
                        if view.config.scan_animation {
                            view.trigger_scanline_sweep(window, cx);
                        }
                        if from_auto_watch {
                            if found_any {
                                view.copy_clean_with_prefix("Auto-cleaned ✓", true, window, cx);
                            }
                        } else if view.config.auto_copy {
                            view.copy_clean_with_prefix("Auto-copied ✓", false, window, cx);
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

    /// Plays a crisp 360 ms horizontal scanline sweep when detections appear, then stops cleanly.
    fn trigger_scanline_sweep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scan_anim_progress = Some(0.0);
        let started = Instant::now();
        let duration = Duration::from_millis(360);

        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
                let done = progress >= 1.0;
                let updated = this.update(cx, |view, cx| {
                    view.scan_anim_progress = if done { None } else { Some(progress) };
                    cx.notify();
                });
                if done || updated.is_err() {
                    break;
                }
            }
        });
        self.anim_task = Some(task);
    }

    fn flash_tray_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.desktop.set_check_badge(true);
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |view, _| {
                view.desktop.set_check_badge(false);
            });
        });
        self.tray_flash_task = Some(task);
    }

    fn rebuild_redacted_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let mut preview = (*session.original).clone();
        redact_in_place(&mut preview, &session.detections, self.config.style);
        let new_render = rgb_to_render_image(&preview);
        if let Some(old) = session.redacted_render.replace(new_render) {
            cx.drop_image(old, Some(window));
        }
        cx.notify();
    }

    fn handle_copy_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_clean_with_prefix("Copied ✓", false, window, cx);
    }

    fn copy_clean_with_prefix(
        &mut self,
        prefix: &'static str,
        flash_tray: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste a screenshot first", true, window, cx);
            return;
        };
        if self.is_scanning {
            self.show_toast("Still scanning — one moment", false, window, cx);
            return;
        }

        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        match render_redacted_output(&session.original, &session.detections, self.config.style) {
            Ok((clean_rgb, clean_png)) => {
                // Record the clean image fingerprint so Auto-Watch never re-scans its own output.
                self.last_watch_written_hash = Some(clipboard::image_fingerprint(&clean_rgb));
                match clipboard::write_image(cx, &clean_rgb, &clean_png) {
                    Ok(()) => {
                        if flash_tray {
                            self.flash_tray_check(window, cx);
                        }
                        let msg = if enabled_count == 0 {
                            format!("{prefix} (no secrets found)")
                        } else {
                            format!("{prefix} ({enabled_count} hidden, metadata stripped)")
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
            && index < session.detections.len()
        {
            session.history.push(session.detections.clone());
            session.detections[index].enabled = !session.detections[index].enabled;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_remove_manual_detection(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.session.as_mut()
            && session
                .detections
                .get(index)
                .is_some_and(|d| d.kind == SecretKind::Manual)
        {
            session.history.push(session.detections.clone());
            session.detections.remove(index);
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_mut()
            && let Some(previous) = session.history.undo(session.detections.clone())
        {
            session.detections = previous;
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_mut()
            && let Some(next) = session.history.redo(session.detections.clone())
        {
            session.detections = next;
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_cycle_style(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.style = Self::next_style(self.config.style);
        self.config.save();
        self.rebuild_redacted_preview(window, cx);
    }

    fn handle_cycle_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.preset = Self::next_preset(self.config.preset);
        self.config.save();
        if let Some(session) = self.session.as_mut()
            && let Some(ocr) = session.ocr.as_ref()
        {
            session.history.push(session.detections.clone());
            let preserved_boxes: Vec<Detection> = session
                .detections
                .iter()
                .filter(|d| matches!(d.kind, SecretKind::Manual | SecretKind::QrCode))
                .cloned()
                .collect();
            let mut next = run_detectors_on_ocr(
                ocr,
                session.original.width(),
                session.original.height(),
                self.config.preset,
                &self.config.regions,
                &self.config.custom_rules,
                &self.config.allowlist,
                self.config.padding_px,
            );
            next.extend(preserved_boxes);
            next.sort_by_key(|d| (d.rect.y, d.rect.x));
            session.detections = next;
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = self.config.theme.toggle();
        self.config.save();
        cx.notify();
    }

    fn handle_toggle_auto_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.auto_watch = !self.config.auto_watch;
        self.config.save();
        if self.config.auto_watch {
            // Snapshot current clipboard so enabling Auto-Watch only acts on *new* screenshots.
            if let Ok(rgb) = clipboard::read_image(cx) {
                self.last_watch_seen_hash = Some(clipboard::image_fingerprint(&rgb));
            }
            self.show_toast(
                "Auto-Watch On — new clipboard screenshots will be cleaned automatically",
                false,
                window,
                cx,
            );
        } else {
            self.show_toast("Auto-Watch Off", false, window, cx);
        }
    }

    fn handle_toggle_split(&mut self, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        self.view_mode = match self.view_mode {
            ViewMode::Split => ViewMode::Redacted,
            ViewMode::Redacted | ViewMode::Original => ViewMode::Split,
        };
        cx.notify();
    }

    fn handle_canvas_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.session.is_none() || self.is_scanning {
            return;
        }
        if self.view_mode == ViewMode::Split {
            self.dragging_split = true;
            self.update_split_from_x(event.position.x);
            cx.notify();
            return;
        }
        self.drag_selection = Some(DragSelection {
            start: event.position,
            current: event.position,
        });
        cx.notify();
    }

    fn handle_root_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.dragging_split {
            if event.pressed_button == Some(MouseButton::Left) {
                self.update_split_from_x(event.position.x);
            } else {
                self.dragging_split = false;
            }
            cx.notify();
            return;
        }

        if let Some(drag) = self.drag_selection.as_mut() {
            if event.pressed_button == Some(MouseButton::Left) {
                drag.current = event.position;
                cx.notify();
            } else {
                self.drag_selection = None;
                cx.notify();
            }
        }
    }

    fn handle_root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging_split {
            self.dragging_split = false;
            self.update_split_from_x(event.position.x);
            cx.notify();
            return;
        }

        let Some(mut drag) = self.drag_selection.take() else {
            return;
        };
        drag.current = event.position;

        if let Some(rect) = self.drag_to_image_bbox(drag)
            && let Some(session) = self.session.as_mut()
        {
            session.history.push(session.detections.clone());
            session.detections.push(Detection {
                kind: SecretKind::Manual,
                confidence: Confidence::High,
                rect,
                reason: "Manual region added by user (right-click to remove)".into(),
                enabled: true,
            });
            self.rebuild_redacted_preview(window, cx);
            return;
        }
        cx.notify();
    }

    fn update_split_from_x(&mut self, mouse_x: Pixels) {
        if let Some(bounds) = self.image_bounds.get() {
            let bw = f32::from(bounds.size.width);
            if bw > 1.0 {
                let rel = (f32::from(mouse_x) - f32::from(bounds.origin.x)) / bw;
                self.split_ratio = rel.clamp(0.04, 0.96);
            }
        }
    }

    fn drag_to_image_bbox(&self, drag: DragSelection) -> Option<BBox> {
        let session = self.session.as_ref()?;
        let bounds = self.image_bounds.get()?;
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);
        if bw <= 1.0 || bh <= 1.0 {
            return None;
        }

        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        let x1 = (f32::from(drag.start.x) - ox).clamp(0.0, bw);
        let y1 = (f32::from(drag.start.y) - oy).clamp(0.0, bh);
        let x2 = (f32::from(drag.current.x) - ox).clamp(0.0, bw);
        let y2 = (f32::from(drag.current.y) - oy).clamp(0.0, bh);

        let left = x1.min(x2);
        let right = x1.max(x2);
        let top = y1.min(y2);
        let bottom = y1.max(y2);

        let img_w = session.original.width();
        let img_h = session.original.height();
        let sx = img_w as f32 / bw;
        let sy = img_h as f32 / bh;

        let ix = (left * sx).floor().clamp(0.0, img_w as f32) as u32;
        let iy = (top * sy).floor().clamp(0.0, img_h as f32) as u32;
        let ix2 = (right * sx).ceil().clamp(0.0, img_w as f32) as u32;
        let iy2 = (bottom * sy).ceil().clamp(0.0, img_h as f32) as u32;
        let iw = ix2.saturating_sub(ix);
        let ih = iy2.saturating_sub(iy);

        if iw < 6 || ih < 6 {
            return None;
        }
        Some(BBox::new(ix, iy, iw, ih))
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag_selection.is_some() || self.dragging_split {
            self.drag_selection = None;
            self.dragging_split = false;
            cx.notify();
            return;
        }
        if self.session.is_some() {
            self.scan_generation = self.scan_generation.wrapping_add(1);
            self.scan_task = None;
            self.spinner_task = None;
            self.anim_task = None;
            self.is_scanning = false;
            self.show_scan_spinner = false;
            self.scan_anim_progress = None;
            self.view_mode = ViewMode::Redacted;
            self.hovered_detection = None;
            self.image_bounds.set(None);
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
        let avail_w = (f32::from(vp.width) - 64.0).max(240.0);
        let avail_h = (f32::from(vp.height) - 216.0).max(160.0);
        let iw = (img_w as f32).max(1.0);
        let ih = (img_h as f32).max(1.0);
        let scale = (avail_w / iw).min(avail_h / ih).min(2.0);
        (iw * scale, ih * scale, scale)
    }

    fn render_header(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_pill = self.session.as_ref().map(|_| {
            let (label, bg, border, fg) = match self.view_mode {
                ViewMode::Original => (
                    "ORIGINAL · Space to redact",
                    pal.warn_bg,
                    pal.warn_border,
                    pal.warn_text,
                ),
                ViewMode::Split => (
                    "BEFORE / AFTER SPLIT · Drag divider",
                    pal.bg_elevated,
                    pal.accent,
                    pal.accent,
                ),
                ViewMode::Redacted => (
                    "REDACTED · Space before/after · B split",
                    pal.bg_elevated,
                    pal.border_subtle,
                    pal.text_secondary,
                ),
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

        let can_undo = self.session.as_ref().is_some_and(|s| s.history.can_undo());
        let can_redo = self.session.as_ref().is_some_and(|s| s.history.can_redo());

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(pal.border_subtle)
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
            .child(self.render_header_controls(pal, can_undo, can_redo, cx))
    }

    fn render_session_header_buttons(
        &self,
        pal: &Palette,
        can_undo: bool,
        can_redo: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let split_active = self.view_mode == ViewMode::Split;
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("split-toggle-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.handle_toggle_split(cx);
                    }))
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .bg(if split_active {
                        pal.accent_fill
                    } else {
                        pal.bg_elevated
                    })
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(if split_active {
                        pal.accent
                    } else {
                        pal.border_subtle
                    })
                    .text_xs()
                    .text_color(if split_active {
                        pal.accent
                    } else {
                        pal.text_secondary
                    })
                    .child("◧ Split (B)"),
            )
            .child(
                div()
                    .id("undo-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_undo(window, cx);
                    }))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .text_color(if can_undo {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    })
                    .child("↶"),
            )
            .child(
                div()
                    .id("redo-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_redo(window, cx);
                    }))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .text_color(if can_redo {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    })
                    .child("↷"),
            )
    }

    fn render_auto_watch_button(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("auto-watch-btn")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.handle_toggle_auto_watch(window, cx);
            }))
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(if self.config.auto_watch {
                pal.offline_badge_bg
            } else {
                pal.bg_elevated
            })
            .hover(|s| s.bg(pal.bg_hover))
            .border_1()
            .border_color(if self.config.auto_watch {
                pal.offline_badge_border
            } else {
                pal.border_subtle
            })
            .text_xs()
            .text_color(if self.config.auto_watch {
                pal.offline_badge_text
            } else {
                pal.text_secondary
            })
            .child(if self.config.auto_watch {
                "Auto-Watch: On"
            } else {
                "Auto-Watch: Off"
            })
    }

    fn render_header_controls(
        &self,
        pal: &Palette,
        can_undo: bool,
        can_redo: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                        .bg(pal.bg_elevated)
                        .border_1()
                        .border_color(pal.accent)
                        .text_xs()
                        .text_color(pal.accent)
                        .child("Scanning locally…"),
                )
            })
            .when(self.session.is_some(), |this| {
                this.child(self.render_session_header_buttons(pal, can_undo, can_redo, cx))
            })
            .child(
                div()
                    .id("capture-screen-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_capture_screen(window, cx);
                    }))
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .text_color(pal.text_secondary)
                    .child(format!(
                        "Capture ({})",
                        DesktopBridge::capture_hotkey_label()
                    )),
            )
            .child(self.render_auto_watch_button(pal, cx))
            .child(
                div()
                    .id("theme-toggle-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.handle_toggle_theme(cx);
                    }))
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .text_color(pal.text_secondary)
                    .child(self.config.theme.button_label()),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(pal.offline_badge_bg)
                    .border_1()
                    .border_color(pal.offline_badge_border)
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.offline_badge_text)
                    .child("● OFFLINE"),
            )
    }

    fn render_sample_chips(pal: &Palette) -> impl IntoElement {
        let sample_chips = [
            SecretKind::ApiKey,
            SecretKind::Token,
            SecretKind::Email,
            SecretKind::NetworkAddress,
            SecretKind::EnvSecret,
        ];
        div()
            .flex()
            .items_center()
            .gap_2()
            .pt_2()
            .children(sample_chips.into_iter().map(|kind| {
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(pal.bg_elevated)
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .text_color(pal.text_muted)
                    .child(kind.chip_label())
            }))
    }

    fn render_empty_actions(pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .id("open-file-empty-btn")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|_, _, window, cx| {
                        Self::handle_open_file(window, cx);
                    }))
                    .px_3p5()
                    .py_1p5()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(format!("Open file… ({}O)", Self::shortcut_mod())),
            )
            .child(
                div()
                    .id("capture-empty-btn")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_capture_screen(window, cx);
                    }))
                    .px_3p5()
                    .py_1p5()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(format!(
                        "Capture screen ({})",
                        DesktopBridge::capture_hotkey_label()
                    )),
            )
    }

    fn render_empty_state(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .w(px(620.0))
                    .h(px(340.0))
                    .rounded_xl()
                    .bg(pal.bg_surface)
                    .hover(|s| s.bg(pal.bg_elevated))
                    .border_2()
                    .border_dashed()
                    .border_color(pal.border_dashed)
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
                                    .bg(pal.bg_elevated)
                                    .border_1()
                                    .border_color(pal.accent)
                                    .text_color(pal.accent)
                                    .child(format!("{}V", Self::shortcut_mod())),
                            )
                            .child("to paste a screenshot"),
                    )
                    .child(
                        div().text_sm().text_color(pal.text_secondary).child(
                            "Drop an image here, capture your screen, or turn on Auto-Watch.",
                        ),
                    )
                    .child(Self::render_empty_actions(pal, cx))
                    .child(Self::render_sample_chips(pal)),
            )
            .when_some(self.toast.as_ref(), |this, toast| {
                this.child(Self::render_toast_pill(toast, pal))
            })
    }

    fn render_split_overlay(
        &self,
        session: &LoadedImage,
        display_w: f32,
        display_h: f32,
        pal: &Palette,
    ) -> AnyElement {
        let split_x = (display_w * self.split_ratio).clamp(8.0, display_w - 8.0);
        let original = Arc::clone(&session.original_render);

        div()
            .absolute()
            .inset_0()
            // Left clipped BEFORE (original) pane
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(split_x))
                    .h(px(display_h))
                    .overflow_hidden()
                    .child(img(original).w(px(display_w)).h(px(display_h))),
            )
            // Vertical glowing divider line + grab handle
            .child(
                div()
                    .absolute()
                    .left(px(split_x - 1.0))
                    .top_0()
                    .w(px(2.0))
                    .h(px(display_h))
                    .bg(pal.accent),
            )
            .child(
                div()
                    .absolute()
                    .left(px(split_x - 16.0))
                    .top(px((display_h * 0.5) - 14.0))
                    .w(px(32.0))
                    .h(px(28.0))
                    .rounded_full()
                    .bg(pal.bg_surface)
                    .border_2()
                    .border_color(pal.accent)
                    .shadow_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(pal.accent)
                    .child("◂▸"),
            )
            // Corner labels
            .child(
                div()
                    .absolute()
                    .left_3()
                    .top_3()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(pal.warn_bg)
                    .border_1()
                    .border_color(pal.warn_border)
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.warn_text)
                    .child("BEFORE"),
            )
            .child(
                div()
                    .absolute()
                    .right_3()
                    .top_3()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(pal.offline_badge_bg)
                    .border_1()
                    .border_color(pal.offline_badge_border)
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.offline_badge_text)
                    .child("AFTER"),
            )
            .into_any_element()
    }

    fn render_scanline_overlay(&self, display_h: f32, pal: &Palette) -> Option<AnyElement> {
        let progress = self.scan_anim_progress?;
        let y = (display_h * progress).clamp(0.0, display_h);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px((y - 24.0).max(0.0)))
                .h(px(26.0))
                .bg(pal.accent_fill)
                .border_b_2()
                .border_color(pal.accent)
                .into_any_element(),
        )
    }

    fn render_working_canvas(
        &self,
        session: &LoadedImage,
        pal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (display_w, display_h, scale) =
            Self::compute_fit_rect(session.original.width(), session.original.height(), window);

        let base_image = match self.view_mode {
            ViewMode::Original => Arc::clone(&session.original_render),
            ViewMode::Redacted | ViewMode::Split => session
                .redacted_render
                .as_ref()
                .map_or_else(|| Arc::clone(&session.original_render), Arc::clone),
        };

        let bounds_cell = Rc::clone(&self.image_bounds);
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                bounds_cell.set(Some(bounds));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let overlays: Vec<_> = if self.view_mode == ViewMode::Split {
            Vec::new()
        } else {
            session
                .detections
                .iter()
                .enumerate()
                .map(|(idx, det)| self.render_detection_box(idx, det, scale, pal, cx))
                .collect()
        };

        let split_layer = (self.view_mode == ViewMode::Split)
            .then(|| self.render_split_overlay(session, display_w, display_h, pal));
        let scanline = self.render_scanline_overlay(display_h, pal);
        let drag_preview = self.render_drag_preview(pal);

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_6()
            .pt_4()
            .pb_2()
            .gap_3()
            .overflow_hidden()
            .child(
                div()
                    .id("screenshot-stage")
                    .when(
                        self.view_mode == ViewMode::Split,
                        gpui::Styled::cursor_col_resize,
                    )
                    .when(
                        self.view_mode != ViewMode::Split,
                        gpui::Styled::cursor_crosshair,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.handle_canvas_mouse_down(event, cx);
                        }),
                    )
                    .relative()
                    .w(px(display_w))
                    .h(px(display_h))
                    .rounded_lg()
                    .border_1()
                    .border_color(pal.border_subtle)
                    .shadow_lg()
                    .child(img(base_image).w(px(display_w)).h(px(display_h)))
                    .child(bounds_tracker)
                    .when_some(split_layer, gpui::ParentElement::child)
                    .children(overlays)
                    .when_some(scanline, gpui::ParentElement::child)
                    .when_some(drag_preview, gpui::ParentElement::child),
            )
            .child(self.render_explanation_strip(session, pal))
    }

    fn render_detection_box(
        &self,
        idx: usize,
        det: &Detection,
        scale: f32,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let left = det.rect.x as f32 * scale;
        let top = det.rect.y as f32 * scale;
        let width = (det.rect.width as f32 * scale).max(8.0);
        let height = (det.rect.height as f32 * scale).max(8.0);
        let is_hovered = self.hovered_detection == Some(idx);

        let (border, fill, chip_bg, chip_text) = if det.enabled {
            Palette::kind_colors(det.kind)
        } else {
            (
                pal.disabled_box_border,
                pal.disabled_box_fill,
                pal.bg_elevated,
                pal.text_muted,
            )
        };

        let chip_top = if top >= 18.0 { -17.0 } else { height + 2.0 };

        div()
            .id(("detection-box", idx))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.handle_remove_manual_detection(idx, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.handle_toggle_detection(idx, window, cx);
            }))
            .on_hover(cx.listener(move |this, &hovered, _, cx| {
                if hovered {
                    this.hovered_detection = Some(idx);
                    cx.notify();
                } else if this.hovered_detection == Some(idx) {
                    this.hovered_detection = None;
                    cx.notify();
                }
            }))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .rounded_sm()
            .bg(fill)
            .when(is_hovered, gpui::Styled::border_2)
            .when(!is_hovered, gpui::Styled::border_1)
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
    }

    fn render_drag_preview(&self, pal: &Palette) -> Option<AnyElement> {
        let drag = self.drag_selection?;
        let bounds = self.image_bounds.get()?;
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);

        let x1 = (f32::from(drag.start.x) - ox).clamp(0.0, bw);
        let y1 = (f32::from(drag.start.y) - oy).clamp(0.0, bh);
        let x2 = (f32::from(drag.current.x) - ox).clamp(0.0, bw);
        let y2 = (f32::from(drag.current.y) - oy).clamp(0.0, bh);

        let left = x1.min(x2);
        let top = y1.min(y2);
        let width = (x1 - x2).abs().max(2.0);
        let height = (y1 - y2).abs().max(2.0);

        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .rounded_sm()
                .bg(pal.accent_fill)
                .border_2()
                .border_dashed()
                .border_color(pal.accent)
                .into_any_element(),
        )
    }

    fn render_explanation_strip(&self, session: &LoadedImage, pal: &Palette) -> impl IntoElement {
        if self.view_mode == ViewMode::Split {
            return div()
                .flex()
                .items_center()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(pal.text_muted)
                .child("Drag left/right across the image to compare Before vs. After · Press B to return to boxes");
        }

        if let Some(idx) = self.hovered_detection
            && let Some(det) = session.detections.get(idx)
        {
            let (border, _fill, chip_bg, chip_text) = Palette::kind_colors(det.kind);
            let action_hint = if det.kind == SecretKind::Manual {
                if det.enabled {
                    "Click to skip · Right-click to delete"
                } else {
                    "Click to re-hide · Right-click to delete"
                }
            } else if det.enabled {
                "Click to keep visible"
            } else {
                "Skipped — click to re-hide"
            };

            return div()
                .flex()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(pal.bg_surface)
                .border_1()
                .border_color(pal.border_subtle)
                .text_xs()
                .child(
                    div()
                        .px_1p5()
                        .py_px()
                        .rounded_sm()
                        .bg(chip_bg)
                        .border_1()
                        .border_color(border)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(chip_text)
                        .child(det.kind.chip_label()),
                )
                .child(
                    div()
                        .px_1p5()
                        .py_px()
                        .rounded_sm()
                        .bg(pal.bg_elevated)
                        .text_color(pal.text_muted)
                        .child(Self::confidence_label(det.confidence)),
                )
                .child(div().text_color(pal.text_primary).child(det.reason.clone()))
                .child(
                    div()
                        .text_color(pal.text_muted)
                        .child(format!("· {action_hint}")),
                );
        }

        div()
            .flex()
            .items_center()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(pal.text_muted)
            .child(
                "Hover a box to inspect · Click to toggle · Drag to redact manually · B for Before/After slider",
            )
    }

    fn render_empty_bottom_bar(pal: &Palette) -> AnyElement {
        let m = Self::shortcut_mod();
        let cap = DesktopBridge::capture_hotkey_label();
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(pal.border_subtle)
            .bg(pal.bg_surface)
            .text_xs()
            .text_color(pal.text_muted)
            .child(format!(
                "{m}V Paste · {m}O Open · {cap} Capture · Enter Copy · {m}S Save · B Split · Esc Reset"
            ))
            .child("Zero telemetry · Zero network calls")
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

    fn render_bottom_bar(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return Self::render_empty_bottom_bar(pal);
        };
        let status_summary = self.format_status_summary(session);

        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(pal.border_subtle)
            .bg(pal.bg_surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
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
                            .bg(pal.bg_elevated)
                            .hover(|s| s.bg(pal.bg_hover))
                            .border_1()
                            .border_color(pal.border_subtle)
                            .text_xs()
                            .text_color(pal.text_secondary)
                            .child(format!("Style: {} ▾", Self::style_label(self.config.style))),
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
                            .bg(pal.bg_elevated)
                            .hover(|s| s.bg(pal.bg_hover))
                            .border_1()
                            .border_color(pal.border_subtle)
                            .text_xs()
                            .text_color(pal.text_secondary)
                            .child(format!(
                                "Preset: {} ▾",
                                Self::preset_label(self.config.preset)
                            )),
                    ),
            )
            .child(self.render_bottom_actions(pal, cx))
            .into_any_element()
    }

    fn render_bottom_actions(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2p5()
            .when_some(self.toast.as_ref(), |this, toast| {
                this.child(Self::render_toast_pill(toast, pal))
            })
            .child(
                div()
                    .id("save-png-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.handle_save_png(window, cx);
                    }))
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .bg(pal.bg_elevated)
                    .hover(|s| s.bg(pal.bg_hover))
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.text_primary)
                    .child(format!("Save PNG ({}S)", Self::shortcut_mod())),
            )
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
                    .bg(pal.primary_btn_bg)
                    .hover(|s| s.bg(pal.primary_btn_hover))
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.primary_btn_text)
                    .child("Copy clean image ⏎"),
            )
    }

    fn render_toast_pill(toast: &Toast, pal: &Palette) -> impl IntoElement {
        let (bg, border, fg) = if toast.is_error {
            (pal.warn_bg, pal.warn_border, pal.warn_text)
        } else {
            (
                pal.offline_badge_bg,
                pal.offline_badge_border,
                pal.offline_badge_text,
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
        let pal = Palette::for_mode(self.config.theme);
        let body = if let Some(session) = self.session.as_ref() {
            self.render_working_canvas(session, &pal, window, cx)
                .into_any_element()
        } else {
            self.render_empty_state(&pal, cx).into_any_element()
        };

        div()
            .key_context("KakusuWorkspace")
            .track_focus(&self.focus_handle)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_external_drop(paths, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.handle_root_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.handle_root_mouse_up(event, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &PasteImage, window, cx| {
                this.handle_paste(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyCleanImage, window, cx| {
                this.handle_copy_clean(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SavePng, window, cx| {
                this.handle_save_png(window, cx);
            }))
            .on_action(cx.listener(|_, _: &OpenFile, window, cx| {
                Self::handle_open_file(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                this.handle_undo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                this.handle_redo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePreview, _, cx| {
                if this.session.is_some() {
                    this.view_mode = match this.view_mode {
                        ViewMode::Original => ViewMode::Redacted,
                        ViewMode::Redacted | ViewMode::Split => ViewMode::Original,
                    };
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSplit, _, cx| {
                this.handle_toggle_split(cx);
            }))
            .on_action(cx.listener(|this, _: &CaptureScreen, window, cx| {
                this.handle_capture_screen(window, cx);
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
            .bg(pal.bg_canvas)
            .text_color(pal.text_primary)
            .child(self.render_header(&pal, cx))
            .child(body)
            .child(self.render_bottom_bar(&pal, cx))
    }
}
