//! Main GPUI view implementing the Kakusu workspace.
//!
//! Visual direction (Sumi Dark & Washi Light):
//! - Integrated transparent macOS titlebar with draggable chrome and custom Hanko vermilion mark.
//! - Critically-damped GPUI `SpringAnimation` indicators on Mode, Style, Preset, and Auto-Watch.
//! - Atelier drafting-table dot grid on the canvas with an authentic live redaction specimen.
//! - Smooth cubic ease-out laser scanline with staggered detection reveal and Retina menu bar
//!   scanning / checkmark draw-in animations.

mod edits;
mod review;

use edits::Edits;
use review::{EditDrag, Review};

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Context, ExternalPaths, FocusHandle, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point, RenderImage,
    ScrollDelta, ScrollEvent, SharedString, SpringAnimation, SpringConfig, Task, Window,
    WindowControlArea, actions, canvas, div, ease_out_quint, fill, img, linear_color_stop,
    linear_gradient, point, prelude::*, pulsating_between, px, rgba, size,
};
use image::RgbImage;
use kakusu_core::{
    Allowlist, BBox, Confidence, Detection, OcrOutput, Preset, RedactionStyle, Region, SecretKind,
};

use crate::KakusuRuntime;
use crate::clipboard::{self, Job, Origin};
use crate::compare::Compare;
use crate::config::AppConfig;
#[cfg(target_os = "macos")]
use crate::config::OcrEngineKind;
use crate::desktop::{DesktopBridge, TRAY_SUCCESS_FRAMES};
use crate::history::History;
use crate::icons::{icon, paths as icon_paths};
use crate::theme::Palette;
use crate::worker::{
    OcrEngineHandle, render_preview, render_redacted_output, rgb_to_render_image,
    run_detectors_on_ocr,
};

/// Initial action triggered right after opening a [`KakusuWorkspace`] window.
#[derive(Debug, Clone)]
pub(crate) enum LaunchAction {
    /// Start on the empty Atelier Light Table.
    None,
    /// Immediately paste and scan the current clipboard image.
    Paste,
    /// Open and scan a specific image path from disk.
    OpenFile(PathBuf),
    /// Load an already-captured RGB frame directly (used by interactive region capture).
    LoadedImage(RgbImage),
    /// Surface an actionable error toast (e.g., screen recording permission denied).
    ShowError(String),
}

/// Critically-damped spring (`zeta ≈ 1.0`, zero bounce/overshoot, settles in ~220 ms)
/// matching Taste Skill motion physics for segmented thumbs and switches.
const CRISP_SPRING: SpringConfig = SpringConfig::new(420.0, 41.0, 1.0);

/// Built-in synthetic `.env` terminal sample screenshot (62 KB, 100% fake secrets)
/// embedded for 1-click "Try sample" first-launch experience with zero disk/network I/O.
const SAMPLE_DEMO_PNG: &[u8] = include_bytes!("../../../assets/demo/before.png");

#[allow(missing_docs)]
pub(crate) mod app_actions {
    use super::actions;
    actions!(
        kakusu,
        [
            PasteImage,
            CopyCleanImage,
            CopyAndHide,
            SavePng,
            OpenFile,
            Undo,
            Redo,
            StyleBlur,
            StylePixelate,
            StyleSolid,
            StyleLabel,
            TogglePreview,
            ToggleSplit,
            ToggleOverlays,
            CaptureScreen,
            ZoomIn,
            ZoomOut,
            ZoomReset,
            ToggleSettings,
            EscapeAction,
            Quit,
        ]
    );
}

use app_actions::{
    CaptureScreen, CopyAndHide, CopyCleanImage, EscapeAction, OpenFile, PasteImage, Quit, Redo,
    SavePng, StyleBlur, StyleLabel, StylePixelate, StyleSolid, ToggleOverlays, TogglePreview,
    ToggleSettings, ToggleSplit, Undo, ZoomIn, ZoomOut, ZoomReset,
};

/// Active display mode for the screenshot canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    /// Irreversibly redacted preview with interactive detection overlays (default).
    Redacted,
    /// Draggable Before/After split-screen comparison slider.
    Split,
    /// Unredacted original screenshot (`Space` toggle).
    Original,
}

impl ViewMode {
    const fn index(self) -> usize {
        match self {
            Self::Redacted => 0,
            Self::Split => 1,
            Self::Original => 2,
        }
    }
}

/// Only a completed scan or a deliberate manual review enables export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Empty,
    Pending,
    Ready,
    Failed,
    Reviewed,
}

impl ScanState {
    fn finish(&mut self, current: u64, result: u64, success: bool) -> bool {
        if *self != Self::Pending || result != current {
            return false;
        }
        *self = if success { Self::Ready } else { Self::Failed };
        true
    }

    fn confirm_review(&mut self, current: u64, prompted: u64) {
        if current == prompted && *self == Self::Failed {
            *self = Self::Reviewed;
        }
    }

    fn edited(&mut self) {
        if *self == Self::Reviewed {
            *self = Self::Failed;
        }
    }

    const fn export_error(self, automatic: bool) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Reviewed if !automatic => None,
            Self::Failed | Self::Reviewed => {
                Some("Scan failed. Retry or confirm manual review before exporting.")
            }
            Self::Pending => Some("Still scanning — one moment"),
            Self::Empty => Some("Paste or open a screenshot first"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Exception {
    Cancel,
    SkipOnce,
    Always,
}

impl Exception {
    const fn from_answer(answer: Option<usize>) -> Self {
        match answer {
            Some(1) => Self::SkipOnce,
            Some(2) => Self::Always,
            _ => Self::Cancel,
        }
    }
}

/// Active screenshot session kept strictly in memory (zero disk writes unless user saves).
struct LoadedImage {
    original: Arc<RgbImage>,
    original_render: Arc<RenderImage>,
    redacted_render: Option<Arc<RenderImage>>,
    // Reuse the full RGB working buffer across edits. Never export from it.
    preview_scratch: RgbImage,
    ocr: Option<OcrOutput>,
    detections: Vec<Detection>,
    automatic_len: usize,
    matched_texts: HashMap<BBox, String>,
    history: History<Edits>,
    edits: Edits,
    ocr_generation: u64,
    backend_name: Option<&'static str>,
    scan_ms: Option<u128>,
}

/// Ephemeral feedback toast banner.
struct Toast {
    message: SharedString,
    is_error: bool,
    generation: u64,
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
    review: Review,
    edit_drag: Option<EditDrag>,
    image_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag_selection: Option<DragSelection>,
    pan_drag: Option<(Point<Pixels>, (f32, f32))>,
    zoom: f32,
    pan: (f32, f32),
    settings_open: bool,
    settings_generation: u64,
    show_overlays: bool,
    compare: Compare,
    view_mode: ViewMode,
    hovered_detection: Option<usize>,
    scan: ScanState,
    show_scan_spinner: bool,
    scan_anim_progress: Option<f32>,
    scan_generation: u64,
    copied_confirm: bool,
    toast_generation: u64,
    toast: Option<Toast>,
    scan_task: Option<Task<()>>,
    spinner_task: Option<Task<()>>,
    anim_task: Option<Task<()>>,
    toast_task: Option<Task<()>>,
    copy_confirm_task: Option<Task<()>>,
    tray_anim_task: Option<Task<()>>,
    _watch_task: Task<()>,
}

impl KakusuWorkspace {
    /// Creates the workspace using the app-wide shared OCR engine and desktop bridge,
    /// loads TOML config, and starts the windowed Auto-Watch listener.
    pub(crate) fn new(
        focus_handle: FocusHandle,
        desktop: Rc<DesktopBridge>,
        engine: OcrEngineHandle,
        launch_action: LaunchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = cx.global::<KakusuRuntime>().config.clone();
        desktop.set_resting_icon(config.auto_watch);

        let watch_task = Self::spawn_auto_watch_loop(window, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.edit_drag = None;
                this.drag_selection = None;
                this.pan_drag = None;
                this.compare.cancel();
                cx.notify();
            }
        })
        .detach();

        let mut workspace = Self {
            focus_handle,
            desktop,
            engine,
            config,
            session: None,
            review: Review::default(),
            edit_drag: None,
            image_bounds: Rc::new(Cell::new(None)),
            drag_selection: None,
            pan_drag: None,
            zoom: 1.0,
            pan: (0.0, 0.0),
            settings_open: false,
            settings_generation: 0,
            show_overlays: true,
            compare: Compare::default(),
            view_mode: ViewMode::Redacted,
            hovered_detection: None,
            scan: ScanState::Empty,
            show_scan_spinner: false,
            scan_anim_progress: None,
            scan_generation: 0,
            copied_confirm: false,
            toast_generation: 0,
            toast: None,
            scan_task: None,
            spinner_task: None,
            anim_task: None,
            toast_task: None,
            copy_confirm_task: None,
            tray_anim_task: None,
            _watch_task: watch_task,
        };

        match launch_action {
            LaunchAction::None => {}
            LaunchAction::Paste => workspace.handle_paste(window, cx),
            LaunchAction::OpenFile(path) => workspace.handle_open_path(&path, window, cx),
            LaunchAction::LoadedImage(rgb) => workspace.load_captured_image(rgb, window, cx),
            LaunchAction::ShowError(msg) => workspace.show_toast(msg, true, window, cx),
        }

        workspace
    }

    fn spawn_auto_watch_loop(window: &Window, cx: &Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let ok = this.update_in(cx, |view, window, cx| {
                    if !view.config.auto_watch || view.scan == ScanState::Pending {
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
        if let Some((rgb, job)) = clipboard::read_for_scan(cx, Origin::Watch) {
            self.load_image(rgb, Some(job), window, cx);
        }
    }

    const fn shortcut_mod() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        }
    }

    const fn monospace_font() -> &'static str {
        if cfg!(target_os = "macos") {
            "Menlo"
        } else if cfg!(target_os = "windows") {
            "Consolas"
        } else {
            "monospace"
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn sync_live(&mut self, prefs: crate::live::Preferences) {
        self.config.live = prefs;
    }

    fn persist_config(&self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        crate::live::check_scan_preferences(&self.config, cx);
        self.config.save();
        self.sync_config(cx);
    }

    fn sync_config(&self, cx: &mut Context<Self>) {
        let runtime = cx.global_mut::<KakusuRuntime>();
        runtime.watch.invalidate();
        runtime.config = self.config.clone();
    }

    const fn style_index(style: RedactionStyle) -> usize {
        match style {
            RedactionStyle::Blur => 0,
            RedactionStyle::Pixelate => 1,
            RedactionStyle::Solid => 2,
            RedactionStyle::Label => 3,
        }
    }

    const fn preset_index(preset: Preset) -> usize {
        match preset {
            Preset::Minimal => 0,
            Preset::Balanced => 1,
            Preset::Paranoid => 2,
        }
    }

    const fn confidence_label(confidence: Confidence) -> &'static str {
        match confidence {
            Confidence::High => "High",
            Confidence::Medium => "Medium",
            Confidence::Low => "Low",
        }
    }

    pub(crate) fn handle_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match clipboard::read_for_scan(cx, Origin::Paste) {
            Some((rgb, job)) => {
                self.load_image(rgb, self.config.auto_copy.then_some(job), window, cx);
            }
            None => {
                self.show_toast(
                    "Clipboard does not contain an image — take a screenshot first",
                    true,
                    window,
                    cx,
                );
            }
        }
    }

    pub(crate) fn handle_open_path(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match clipboard::load_image_file(path) {
            Ok(rgb) => self.load_image(rgb, None, window, cx),
            Err(err) => self.show_toast(format!("Open failed: {err}"), true, window, cx),
        }
    }

    pub(crate) fn load_captured_image(
        &mut self,
        rgb: RgbImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_image(rgb, None, window, cx);
    }

    pub(crate) fn show_error_toast(
        &mut self,
        msg: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_toast(msg, true, window, cx);
    }

    pub(crate) fn handle_capture_screen(cx: &mut Context<Self>) {
        crate::start_interactive_capture(cx);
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
                    self.load_image(rgb, None, window, cx);
                    return;
                }
                Err(_) => {
                    tracing::debug!("skipped non-image dropped path");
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
                    Ok(rgb) => view.load_image(rgb, None, window, cx),
                    Err(err) => view.show_toast(format!("Open failed: {err}"), true, window, cx),
                }
            });
        })
        .detach();
    }

    fn export_error(&self, automatic: bool) -> Option<&'static str> {
        if self.edit_drag.is_some() || self.drag_selection.is_some() {
            return Some("Finish or cancel the current edit before exporting.");
        }
        self.scan.export_error(automatic)
    }

    fn handle_save_png(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste or open a screenshot first", true, window, cx);
            return;
        };
        if let Some(message) = self.export_error(false) {
            self.show_toast(message, true, window, cx);
            return;
        }

        // Snapshot the approved edits before opening the dialog. A cancelled
        // save should never pay for rendering or encoding a full-size frame.
        let original = Arc::clone(&session.original);
        let detections = session.detections.clone();
        let style = self.config.style;
        let dir = AppConfig::default_dialog_dir();
        let rx = cx.prompt_for_new_path(&dir, Some("kakusu-redacted.png"));

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = rx.await else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("png");
            }
            let target = path.clone();
            let write_res = cx
                .background_executor()
                .spawn(async move {
                    let (_, bytes) = render_redacted_output(&original, &detections, style)?;
                    fs::write(target, bytes)?;
                    Ok::<_, anyhow::Error>(())
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match write_res {
                Ok(()) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("image.png");
                    view.play_tray_success_animation(window, cx);
                    view.show_toast(
                        format!("Saved {name} · metadata stripped"),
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
        job: Option<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        self.release_gpu_textures(window, cx);

        let original_render = rgb_to_render_image(&rgb);
        let original = Arc::new(rgb);
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;

        self.session = Some(LoadedImage {
            original: Arc::clone(&original),
            original_render,
            redacted_render: None,
            preview_scratch: RgbImage::default(),
            ocr: None,
            detections: Vec::new(),
            automatic_len: 0,
            matched_texts: HashMap::new(),
            history: History::default(),
            edits: Edits::default(),
            ocr_generation: generation,
            backend_name: None,
            scan_ms: None,
        });
        self.image_bounds.set(None);
        self.drag_selection = None;
        self.pan_drag = None;
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
        self.compare = Compare::default();
        self.hovered_detection = None;
        self.view_mode = ViewMode::Redacted;
        self.scan = ScanState::Pending;
        self.show_scan_spinner = false;
        self.scan_anim_progress = None;
        self.copied_confirm = false;
        self.toast = None;
        cx.notify();

        self.start_tray_scan_animation(generation, window, cx);
        self.spawn_scan_spinner(generation, window, cx);
        self.spawn_background_scan(original, generation, job, window, cx);
    }

    fn spawn_scan_spinner(&mut self, generation: u64, window: &mut Window, cx: &mut Context<Self>) {
        let spinner_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.scan == ScanState::Pending && view.scan_generation == generation {
                    view.show_scan_spinner = true;
                    cx.notify();
                }
            });
        });
        self.spinner_task = Some(spinner_task);
    }

    fn spawn_background_scan(
        &mut self,
        original: Arc<RgbImage>,
        generation: u64,
        job: Option<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine.clone();
        let config = self.config.clone();
        let style = config.style;
        let scan_task = cx.spawn_in(window, async move |this, cx| {
            let scan_outcome = cx
                .background_executor()
                .spawn(async move {
                    let scan = engine.scan(&original, &config)?;
                    let redacted_render = render_preview(
                        &original,
                        &scan.detections,
                        style,
                        &mut RgbImage::default(),
                    );
                    Ok::<_, anyhow::Error>((scan, redacted_render))
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                if !view
                    .scan
                    .finish(view.scan_generation, generation, scan_outcome.is_ok())
                {
                    return;
                }
                view.show_scan_spinner = false;
                view.spinner_task = None;
                view.tray_anim_task = None;
                view.desktop.set_resting_icon(view.config.auto_watch);

                if let Ok((scan, redacted_render)) = scan_outcome {
                    view.edit_drag = None;
                    view.hovered_detection = None;
                    let found_any = !scan.detections.is_empty();
                    if let Some(session) = view.session.as_mut() {
                        if let Some(old) = session.redacted_render.replace(redacted_render) {
                            cx.drop_image(old, Some(window));
                        }
                        session.ocr = Some(scan.ocr);
                        session.ocr_generation = generation;
                        session.replace_findings(scan.detections, scan.matched_texts);
                        session.backend_name = Some(scan.backend_name);
                        session.scan_ms = Some(scan.elapsed_ms);
                    }
                    if style != view.config.style
                        || view.session.as_ref().is_some_and(|s| {
                            s.detections
                                .iter()
                                .any(|d| d.kind == SecretKind::Manual || !d.enabled)
                        })
                    {
                        view.rebuild_redacted_preview(window, cx);
                    }
                    if view.config.scan_animation && !cx.reduce_motion() {
                        view.trigger_scanline_sweep(window, cx);
                    }
                    if let Some(job) = job
                        && (found_any || job.origin == Origin::Paste)
                    {
                        let prefix = if job.origin == Origin::Paste {
                            "Auto-copied"
                        } else {
                            "Auto-cleaned"
                        };
                        view.copy_clean_with_prefix(prefix, Some(job), window, cx);
                    }
                } else {
                    tracing::warn!("OCR scan failed, export blocked");
                    view.show_toast(
                        "Scan failed. Retry or review the image manually.",
                        true,
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        });
        self.scan_task = Some(scan_task);
    }

    /// Animates the Retina menu bar icon with a smooth vermilion laser sweep while OCR runs.
    fn start_tray_scan_animation(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut frame = 0usize;
            loop {
                let keep_going = this
                    .update(cx, |view, _| {
                        if view.scan != ScanState::Pending || view.scan_generation != generation {
                            return false;
                        }
                        view.desktop.set_scan_frame(frame);
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
                frame = frame.wrapping_add(1);
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
        });
        self.tray_anim_task = Some(task);
    }

    /// Plays the 8-frame Retina jade checkmark draw-in animation in the menu bar, holds briefly,
    /// then smoothly restores the resting idle / Auto-Watch armed icon.
    fn play_tray_success_animation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            for frame in 0..TRAY_SUCCESS_FRAMES {
                let ok = this.update(cx, |view, _| {
                    view.desktop.set_success_frame(frame);
                });
                if ok.is_err() {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(36))
                    .await;
            }

            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;

            let _ = this.update(cx, |view, _| {
                if view.scan != ScanState::Pending {
                    view.desktop.set_resting_icon(view.config.auto_watch);
                }
            });
        });
        self.tray_anim_task = Some(task);
    }

    /// Plays a 420 ms cubic ease-out vermilion scanline sweep that progressively reveals boxes.
    fn trigger_scanline_sweep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scan_anim_progress = Some(0.0);
        let started = Instant::now();
        let duration = Duration::from_millis(420);

        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
                let linear = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
                // Smooth ease-out cubic (`1 - (1 - t)^3`), zero overshoot
                let eased = 1.0 - (1.0 - linear).powi(3);
                let done = linear >= 1.0;
                let updated = this.update(cx, |view, cx| {
                    view.scan_anim_progress = if done { None } else { Some(eased) };
                    cx.notify();
                });
                if done || updated.is_err() {
                    break;
                }
            }
        });
        self.anim_task = Some(task);
    }

    fn rebuild_redacted_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.selected.is_none() || self.scan == ScanState::Reviewed {
            self.exit_active_review(cx);
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        self.review.invalidate();
        self.edit_drag = None;
        self.scan.edited();
        self.copied_confirm = false;
        let new_render = render_preview(
            &session.original,
            &session.detections,
            self.config.style,
            &mut session.preview_scratch,
        );
        if let Some(old) = session.redacted_render.replace(new_render) {
            cx.drop_image(old, Some(window));
        }
        cx.notify();
    }

    fn handle_copy_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.copy_clean_with_prefix("Copied clean PNG", None, window, cx);
    }

    fn handle_copy_and_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_clean_with_prefix("Copied clean PNG", None, window, cx) {
            #[cfg(target_os = "windows")]
            window.minimize_window();
            #[cfg(not(target_os = "windows"))]
            cx.hide();
        }
    }

    fn copy_clean_with_prefix(
        &mut self,
        prefix: &'static str,
        job: Option<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste a screenshot first", true, window, cx);
            return false;
        };
        if let Some(message) = self.export_error(job.is_some()) {
            self.show_toast(message, true, window, cx);
            return false;
        }

        let enabled_count = session.detections.iter().filter(|d| d.enabled).count();
        match render_redacted_output(&session.original, &session.detections, self.config.style) {
            Ok((clean_rgb, clean_png)) => {
                let automatic = job.map(|job| (job, session.original.as_ref()));
                match clipboard::publish(cx, &clean_rgb, clean_png, automatic) {
                    Ok(false) => {
                        self.show_toast(
                            "Clipboard or settings changed. Automatic copy skipped.",
                            false,
                            window,
                            cx,
                        );
                        false
                    }
                    Ok(true) => {
                        self.play_tray_success_animation(window, cx);
                        self.trigger_copy_confirm(window, cx);
                        let msg = if self.scan == ScanState::Reviewed {
                            format!("Copied after manual review · {enabled_count} hidden")
                        } else if enabled_count == 0 {
                            format!("{prefix} · 0 regions hidden")
                        } else {
                            format!("{prefix} · {enabled_count} hidden · metadata stripped")
                        };
                        self.show_toast(msg, false, window, cx);
                        true
                    }
                    Err(err) => {
                        tracing::error!(?err, "failed to write image to clipboard");
                        self.show_toast(format!("Clipboard write failed: {err}"), true, window, cx);
                        false
                    }
                }
            }
            Err(err) => {
                tracing::error!(?err, "failed to encode clean PNG");
                self.show_toast(format!("PNG encode failed: {err}"), true, window, cx);
                false
            }
        }
    }

    /// Morphs the primary Copy button into a jade `Copied ✓` confirmation for 1.8 s in place.
    fn trigger_copy_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copied_confirm = true;
        cx.notify();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.copied_confirm = false;
                cx.notify();
            });
        });
        self.copy_confirm_task = Some(task);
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
            session.checkpoint();
            session.set_enabled(index, !session.detections[index].enabled);
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_right_click_detection(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(det) = self
            .session
            .as_ref()
            .and_then(|s| s.detections.get(index))
            .cloned()
        else {
            return;
        };

        if self
            .session
            .as_ref()
            .is_some_and(|s| index >= s.automatic_len)
        {
            if let Some(session) = self.session.as_mut() {
                session.change_manual(index, None);
                self.exit_active_review(cx);
                self.hovered_detection = None;
                self.rebuild_redacted_preview(window, cx);
            }
            return;
        }

        if det.kind.is_visual_code() {
            self.show_toast(
                "Click to toggle this code or change detection in Settings",
                false,
                window,
                cx,
            );
            return;
        }

        if self.scan != ScanState::Ready {
            return;
        }
        let generation = self.scan_generation;
        // Do not pass OCR text into a platform dialog. Nothing is persisted
        // unless the user deliberately chooses the non-default permanent option.
        let can_persist = self
            .session
            .as_ref()
            .is_some_and(|s| s.matched_texts.contains_key(&det.rect));
        let mut buttons = vec![
            gpui::PromptButton::cancel("Cancel"),
            gpui::PromptButton::new("Skip once"),
        ];
        let detail = if can_persist {
            buttons.push(gpui::PromptButton::new("Always allow"));
            "Skip once changes only this box. Always allow saves the recognized value as plain text in config.toml and stops hiding it in future scans."
        } else {
            "This box cannot be linked to a single value. Skip once changes only this box."
        };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Leave this finding visible?",
            Some(detail),
            &buttons,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await.ok();
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(session) = &view.session else { return };
                if view.scan_generation != generation
                    || view.scan != ScanState::Ready
                    || session.detections.get(index) != Some(&det)
                {
                    return;
                }
                match Exception::from_answer(choice) {
                    Exception::SkipOnce if det.enabled => {
                        view.handle_toggle_detection(index, window, cx);
                    }
                    Exception::Always if can_persist => {
                        if let Some(token) = session.matched_texts.get(&det.rect) {
                            if !view.config.save_exception(token, AppConfig::save) {
                                view.show_toast(
                                    "Could not save exception. Allowlist unchanged.",
                                    true,
                                    window,
                                    cx,
                                );
                                return;
                            }
                            view.sync_config(cx);
                            view.rerun_detectors_on_cached_ocr(false, window, cx);
                            view.show_toast(
                                "Allowed for future scans · Manage in Settings",
                                false,
                                window,
                                cx,
                            );
                        }
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn handle_toggle_category(
        &mut self,
        kind: SecretKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let any_enabled = session
            .detections
            .iter()
            .any(|d| d.kind == kind && d.enabled);
        let next_state = !any_enabled;
        session.checkpoint();
        for i in 0..session.detections.len() {
            if session.detections[i].kind == kind {
                session.set_enabled(i, next_state);
            }
        }
        self.rebuild_redacted_preview(window, cx);
    }

    fn rerun_detectors_on_cached_ocr(
        &mut self,
        refresh_codes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scan == ScanState::Pending {
            self.retry_scan(window, cx);
            return;
        }
        if let Some(session) = self.session.as_mut()
            && let Some(ocr) = session.ocr.as_ref()
        {
            let (mut next, matched_texts) =
                run_detectors_on_ocr(ocr, &session.original, &self.config, refresh_codes);
            if !refresh_codes {
                next.extend(
                    session
                        .detections
                        .iter()
                        .take(session.automatic_len)
                        .filter(|d| match d.kind {
                            SecretKind::QrCode => self.config.detect_qr_codes,
                            SecretKind::Barcode => self.config.detect_barcodes,
                            _ => false,
                        })
                        .cloned(),
                );
            }
            next.sort_by_key(|d| (d.rect.y, d.rect.x));
            session.replace_findings(next, matched_texts);
            self.exit_active_review(cx);
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        } else {
            self.exit_active_review(cx);
            cx.notify();
        }
    }

    fn handle_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_mut()
            && let Some(previous) = session.history.undo(session.edits.clone())
        {
            session.edits = previous;
            session.apply_edits();
            self.exit_active_review(cx);
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_mut()
            && let Some(next) = session.history.redo(session.edits.clone())
        {
            session.edits = next;
            session.apply_edits();
            self.exit_active_review(cx);
            self.hovered_detection = None;
            self.rebuild_redacted_preview(window, cx);
        }
    }

    fn handle_set_style(
        &mut self,
        style: RedactionStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.style == style {
            return;
        }
        self.config.style = style;
        self.persist_config(cx);
        self.rebuild_redacted_preview(window, cx);
    }

    fn handle_set_preset(&mut self, preset: Preset, window: &mut Window, cx: &mut Context<Self>) {
        if self.config.preset == preset {
            return;
        }
        self.config.preset = preset;
        self.persist_config(cx);
        self.rerun_detectors_on_cached_ocr(false, window, cx);
    }

    fn handle_toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            self.compare.cancel();
            self.edit_drag = None;
            self.drag_selection = None;
            self.settings_generation = self.settings_generation.wrapping_add(1);
        }
        cx.notify();
    }

    fn handle_toggle_overlays(&mut self, cx: &mut Context<Self>) {
        self.show_overlays = !self.show_overlays;
        if !self.show_overlays {
            self.edit_drag = None;
            self.hovered_detection = None;
        }
        cx.notify();
    }

    fn handle_load_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match image::load_from_memory(SAMPLE_DEMO_PNG) {
            Ok(img) => self.load_image(img.to_rgb8(), None, window, cx),
            Err(err) => self.show_toast(format!("Sample decode failed: {err}"), true, window, cx),
        }
    }

    fn handle_toggle_auto_copy(&mut self, cx: &mut Context<Self>) {
        self.config.auto_copy = !self.config.auto_copy;
        self.persist_config(cx);
        cx.notify();
    }

    fn handle_toggle_scan_animation(&mut self, cx: &mut Context<Self>) {
        self.config.scan_animation = !self.config.scan_animation;
        self.persist_config(cx);
        cx.notify();
    }

    fn handle_toggle_detect_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.detect_qr_codes = !self.config.detect_qr_codes;
        self.persist_config(cx);
        self.rerun_detectors_on_cached_ocr(true, window, cx);
    }

    #[cfg(target_os = "macos")]
    fn handle_set_ocr_engine(
        &mut self,
        engine_kind: OcrEngineKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.ocr_engine == engine_kind {
            return;
        }
        self.config.ocr_engine = engine_kind;
        self.persist_config(cx);
        if engine_kind.prefers_apple_vision() {
            self.engine.unload_if_idle(Duration::ZERO);
        }
        self.retry_scan(window, cx);
    }

    fn retry_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_mut() {
            session.ocr = None;
            let original = Arc::clone(&session.original);
            self.scan_generation = self.scan_generation.wrapping_add(1);
            let generation = self.scan_generation;
            self.exit_active_review(cx);
            self.edit_drag = None;
            self.scan = ScanState::Pending;
            self.copied_confirm = false;
            self.show_scan_spinner = false;
            self.start_tray_scan_animation(generation, window, cx);
            self.spawn_scan_spinner(generation, window, cx);
            // Never auto-copy after a retry, preference change or manual review.
            self.spawn_background_scan(original, generation, None, window, cx);
        }
        cx.notify();
    }

    fn confirm_manual_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scan != ScanState::Failed {
            return;
        }
        let generation = self.scan_generation;
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Have you checked the entire screenshot?",
            Some("Automatic scanning failed. Only the visible redactions will be applied. Cancel to draw any missing boxes before exporting."),
            &[gpui::PromptButton::cancel("Cancel"), gpui::PromptButton::new("I reviewed the image")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(1) = answer.await {
                let _ = this.update(cx, |view, cx| {
                    view.scan.confirm_review(view.scan_generation, generation);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn handle_toggle_region(
        &mut self,
        region: Region,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pos) = self.config.regions.iter().position(|&r| r == region) {
            self.config.regions.remove(pos);
        } else {
            self.config.regions.push(region);
        }
        self.persist_config(cx);
        self.rerun_detectors_on_cached_ocr(false, window, cx);
    }

    fn handle_adjust_padding(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let current = i32::try_from(self.config.padding_px).unwrap_or(4);
        let next = current.saturating_add(delta).clamp(0, 16) as u32;
        if next == self.config.padding_px {
            return;
        }
        self.config.padding_px = next;
        self.persist_config(cx);
        self.rerun_detectors_on_cached_ocr(true, window, cx);
    }

    fn handle_remove_allowlist_exact(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx < self.config.allowlist.exact.len() {
            self.config.allowlist.exact.remove(idx);
            self.persist_config(cx);
            self.rerun_detectors_on_cached_ocr(false, window, cx);
        }
    }

    fn handle_remove_allowlist_domain(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx < self.config.allowlist.domains.len() {
            self.config.allowlist.domains.remove(idx);
            self.persist_config(cx);
            self.rerun_detectors_on_cached_ocr(false, window, cx);
        }
    }

    fn handle_reset_allowlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.allowlist = Allowlist::default();
        self.persist_config(cx);
        self.rerun_detectors_on_cached_ocr(false, window, cx);
        self.show_toast("Restored default allowlist", false, window, cx);
    }

    fn set_zoom(&mut self, next_zoom: f32, cx: &mut Context<Self>) {
        if self.drag_selection.is_some() || self.edit_drag.is_some() {
            return;
        }
        let clamped = next_zoom.clamp(0.5, 4.0);
        if (clamped - self.zoom).abs() < 0.005 {
            return;
        }
        self.zoom = clamped;
        if self.zoom <= 1.01 {
            self.pan = (0.0, 0.0);
        }
        cx.notify();
    }

    fn handle_zoom_in(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.set_zoom(self.zoom * 1.25, cx);
        }
    }

    fn handle_zoom_out(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.set_zoom(self.zoom / 1.25, cx);
        }
    }

    fn handle_zoom_reset(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.zoom = 1.0;
            self.pan = (0.0, 0.0);
            cx.notify();
        }
    }

    fn handle_canvas_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.session.is_none() || self.edit_drag.is_some() || self.drag_selection.is_some() {
            return;
        }
        let (dx, dy) = match event.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
            ScrollDelta::Lines(l) => (l.x * 24.0, l.y * 24.0),
        };
        if event.modifiers.platform || event.modifiers.control {
            let factor = if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
            self.set_zoom(self.zoom * factor, cx);
        } else if self.zoom > 1.01 {
            let limit = 480.0 * self.zoom;
            self.pan.0 = (self.pan.0 + dx).clamp(-limit, limit);
            self.pan.1 = (self.pan.1 + dy).clamp(-limit, limit);
            cx.notify();
        }
    }

    fn handle_set_view_mode(
        &mut self,
        mode: ViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_none() || self.view_mode == mode {
            return;
        }
        // The focusable slider disappears when leaving Split. Keep the workspace
        // in the dispatch tree for the next shortcut.
        self.focus_handle.focus(window, cx);
        self.edit_drag = None;
        if mode == ViewMode::Split || (mode == ViewMode::Original && self.review.selected.is_none())
        {
            self.exit_active_review(cx);
        }
        self.view_mode = mode;
        self.drag_selection = None;
        self.compare.cancel();
        self.hovered_detection = None;
        cx.notify();
    }

    fn handle_toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = self.config.theme.toggle();
        self.persist_config(cx);
        cx.notify();
    }

    pub(crate) fn handle_toggle_auto_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.auto_watch = !self.config.auto_watch;
        self.persist_config(cx);
        if self.scan == ScanState::Pending {
            self.desktop.set_auto_watch_checked(self.config.auto_watch);
        } else {
            self.desktop.set_resting_icon(self.config.auto_watch);
        }
        if self.config.auto_watch {
            clipboard::arm(cx);
            self.show_toast(
                "Auto-Watch armed — new screenshots will be cleaned automatically",
                false,
                window,
                cx,
            );
        } else {
            self.show_toast("Auto-Watch paused", false, window, cx);
        }
        cx.notify();
    }

    fn handle_toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        let next = if self.view_mode == ViewMode::Split {
            ViewMode::Redacted
        } else {
            ViewMode::Split
        };
        self.handle_set_view_mode(next, window, cx);
    }

    fn handle_canvas_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        if self.view_mode == ViewMode::Split {
            if let Some(at) = self.split_position(event.position) {
                self.compare.press(at, Instant::now());
            }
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
        if let Some(drag) = &mut self.edit_drag {
            drag.update(event.position);
            cx.notify();
            return;
        }
        if let Some((start_pos, start_pan)) = self.pan_drag {
            let limit = 480.0 * self.zoom.max(1.0);
            let dx = f32::from(event.position.x) - f32::from(start_pos.x);
            let dy = f32::from(event.position.y) - f32::from(start_pos.y);
            self.pan.0 = (start_pan.0 + dx).clamp(-limit, limit);
            self.pan.1 = (start_pan.1 + dy).clamp(-limit, limit);
            cx.notify();
            return;
        }
        if self.compare.held() {
            if !event.dragging() {
                self.compare.cancel();
            } else if let Some(at) = self.split_position(event.position) {
                self.compare.move_to(at, Instant::now());
            }
            cx.notify();
            return;
        }
        if let Some(drag) = self.drag_selection.as_mut() {
            drag.current = event.position;
            cx.notify();
        }
    }

    fn handle_root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut drag) = self.edit_drag.take() {
            drag.update(event.position);
            self.commit_drag(drag, window, cx);
            return;
        }
        if self.pan_drag.take().is_some() {
            cx.notify();
            return;
        }
        if self.compare.held() {
            self.compare.release(Instant::now());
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
            session.add_manual(rect);
            self.rebuild_redacted_preview(window, cx);
            return;
        }
        cx.notify();
    }

    fn split_position(&self, pos: Point<Pixels>) -> Option<f32> {
        let bounds = self.image_bounds.get()?;
        let width = f32::from(bounds.size.width);
        (width > 0.0).then(|| (f32::from(pos.x - bounds.left()) / width).clamp(0.0, 1.0))
    }

    fn nudge_split(&mut self, step: f32, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::Split && !self.settings_open {
            self.compare.nudge(step);
            cx.notify();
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
        let top = y1.min(y2);
        let right = x1.max(x2);
        let bottom = y1.max(y2);

        if (right - left) < 6.0 || (bottom - top) < 6.0 {
            return None;
        }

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
        if self.settings_open {
            self.settings_open = false;
            cx.notify();
            return;
        }
        if self.edit_drag.take().is_some() {
            cx.notify();
            return;
        }
        if self.drag_selection.is_some() || self.compare.held() || self.pan_drag.is_some() {
            self.drag_selection = None;
            self.compare.cancel();
            self.pan_drag = None;
            cx.notify();
            return;
        }
        if self.review.active() {
            self.finish_review(cx);
            return;
        }
        if self.session.is_some() {
            self.scan_generation = self.scan_generation.wrapping_add(1);
            self.scan_task = None;
            self.spinner_task = None;
            self.anim_task = None;
            self.tray_anim_task = None;
            self.scan = ScanState::Empty;
            self.show_scan_spinner = false;
            self.scan_anim_progress = None;
            self.copied_confirm = false;
            self.zoom = 1.0;
            self.pan = (0.0, 0.0);
            self.focus_handle.focus(window, cx);
            self.compare = Compare::default();
            self.view_mode = ViewMode::Redacted;
            self.hovered_detection = None;
            self.image_bounds.set(None);
            self.toast = None;
            self.desktop.set_resting_icon(self.config.auto_watch);
            self.release_gpu_textures(window, cx);
            self.session = None;
            cx.notify();
        } else {
            // Dismiss window to menu bar / Dock (Cmd+Q or tray Quit exits the app).
            window.remove_window();
        }
    }

    fn release_gpu_textures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review.reset();
        self.edit_drag = None;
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
        self.toast_generation = self.toast_generation.wrapping_add(1);
        let generation = self.toast_generation;
        self.toast = Some(Toast {
            message: message.into(),
            is_error,
            generation,
        });
        cx.notify();

        let toast_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2400))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .toast
                    .as_ref()
                    .is_some_and(|t| t.generation == generation)
                {
                    view.toast = None;
                    cx.notify();
                }
            });
        });
        self.toast_task = Some(toast_task);
    }

    fn compute_fit_rect(img_w: u32, img_h: u32, window: &Window) -> (f32, f32, f32) {
        let vp = window.viewport_size();
        let avail_w = (f32::from(vp.width) - 72.0).max(240.0);
        let avail_h = (f32::from(vp.height) - 250.0).max(160.0);
        let iw = (img_w as f32).max(1.0);
        let ih = (img_h as f32).max(1.0);
        let scale = (avail_w / iw).min(avail_h / ih).min(2.0);
        (iw * scale, ih * scale, scale)
    }

    /// Paints a whisper-subtle architectural dot grid on the workspace canvas background.
    fn render_dot_grid_backdrop(pal: &Palette) -> impl IntoElement {
        let dot_color = pal.grid_dot;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let step = 28.0_f32;
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);

                let mut y = oy + 14.0;
                while y < oy + h {
                    let mut x = ox + 14.0;
                    while x < ox + w {
                        window.paint_quad(fill(
                            Bounds::new(point(px(x), px(y)), size(px(1.5), px(1.5))),
                            dot_color,
                        ));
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
    fn render_kbd(label: impl Into<SharedString>, pal: &Palette) -> impl IntoElement {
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
    fn render_kbd_on_accent(label: impl Into<SharedString>) -> impl IntoElement {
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

    fn render_header(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn live_button(row: gpui::Div, pal: &Palette) -> gpui::Div {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = pal;
            row
        }
        #[cfg(target_os = "macos")]
        {
            row.child(
                div()
                    .id("live-shield")
                    .cursor_pointer()
                    .px_2()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(pal.accent)
                    .bg(pal.accent_fill)
                    .hover(|s| s.bg(pal.bg_hover))
                    .child("Live Shield")
                    .on_click(|_, _, cx| crate::live::handle(crate::live::Action::Show, cx))
                    .into_any_element(),
            )
        }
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
            .map(|row| Self::live_button(row, pal))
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

    fn render_specimen_pill(
        pal: &Palette,
        kind: SecretKind,
        label: &'static str,
        bar_width: f32,
    ) -> impl IntoElement {
        let (border, fill_color, badge_bg, badge_text) = pal.kind_colors(kind);
        div()
            .px_2()
            .py_0p5()
            .rounded(px(3.0))
            .bg(fill_color)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .px_1()
                    .rounded(px(2.0))
                    .bg(badge_bg)
                    .text_size(px(9.5))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(badge_text)
                    .child(label),
            )
            .child(
                div()
                    .w(px(bar_width))
                    .h(px(10.0))
                    .rounded(px(2.0))
                    .bg(pal.border_strong),
            )
    }

    fn render_specimen_header(pal: &Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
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
                            .gap_1()
                            .children((0..3).map(|_| {
                                div()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded_full()
                                    .bg(pal.border_strong)
                            })),
                    )
                    .child(
                        div()
                            .font_family(Self::monospace_font())
                            .child(".env.production"),
                    ),
            )
            .child("Border-synthesized · 0 interior pixels sampled")
    }

    /// Miniature authentic `.env` redaction specimen rendered inside the empty state
    /// so visitors immediately see Kakusu's craft on the first frame.
    fn render_live_specimen(pal: &Palette) -> impl IntoElement {
        div()
            .w_full()
            .px_6()
            .py_4()
            .bg(pal.bg_track)
            .border_t_1()
            .border_color(pal.border_subtle)
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::render_specimen_header(pal))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(12.5))
                    .font_family(Self::monospace_font())
                    .child(
                        div()
                            .text_color(pal.text_secondary)
                            .child("AWS_ACCESS_KEY_ID="),
                    )
                    .child(Self::render_specimen_pill(
                        pal,
                        SecretKind::ApiKey,
                        "API KEY",
                        126.0,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.5))
                    .font_family(Self::monospace_font())
                    .child(
                        div()
                            .text_color(pal.text_secondary)
                            .child("DATABASE_URL=postgres://"),
                    )
                    .child(Self::render_specimen_pill(
                        pal,
                        SecretKind::EnvSecret,
                        "SECRET",
                        74.0,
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
                    .text_size(px(12.5))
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
                            .px_1p5()
                            .py_px()
                            .rounded(px(3.0))
                            .bg(pal.jade_bg)
                            .border_1()
                            .border_color(pal.jade_border)
                            .text_size(px(10.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.jade_text)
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
            .h(px(38.0))
            .rounded(px(7.0))
            .bg(pal.bg_elevated)
            .hover(|s| s.bg(pal.bg_hover).border_color(pal.border_strong))
            .active(|s| s.bg(pal.bg_active))
            .border_1()
            .border_color(pal.border_subtle)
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
            .gap_2p5()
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
                    .h(px(38.0))
                    .rounded(px(7.0))
                    .bg(pal.accent)
                    .hover(|s| s.bg(pal.accent_hover))
                    .active(|s| s.bg(pal.accent_active))
                    .shadow(pal.primary_shadows())
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent_text)
                    .child(icon(icon_paths::CLIPBOARD, 14.0, pal.accent_text))
                    .child("Paste screenshot")
                    .child(Self::render_kbd_on_accent(format!("{shortcut}V"))),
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
                    .h(px(38.0))
                    .rounded(px(7.0))
                    .bg(pal.accent_fill)
                    .hover(|s| s.border_color(pal.accent))
                    .active(|s| s.bg(pal.bg_active))
                    .border_1()
                    .border_color(pal.accent_border)
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent)
                    .child(icon(icon_paths::PLAY, 11.5, pal.accent))
                    .child("Try sample"),
            )
    }

    fn render_empty_state(pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_8()
            .child(Self::render_dot_grid_backdrop(pal))
            .child(
                div()
                    .relative()
                    .w(px(660.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_surface)
                    .border_1()
                    .border_color(pal.border_subtle)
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
                            .px_8()
                            .pt_8()
                            .pb_7()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(pal.text_muted)
                                            .child("Offline OCR · QR codes · Zero network crates"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(pal.text_muted)
                                            .child("Drop PNG / JPEG / WebP anywhere"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(26.0))
                                            .line_height(px(32.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(pal.text_primary)
                                            .child("Paste a screenshot. Hide every secret."),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .line_height(px(21.0))
                                            .text_color(pal.text_secondary)
                                            .child(
                                                "Detects API keys, .env values, tokens, emails, IPs, cards, and QR codes locally — then destroys their pixels before copying back to your clipboard.",
                                            ),
                                    ),
                            )
                            .child(Self::render_empty_actions(pal, cx)),
                    )
                    .child(Self::render_live_specimen(pal))
                    // Taste Skill Layer 1: Hero enters once smoothly on load, then stands still.
                    .with_animation(
                        "empty-hero-entrance",
                        Animation::new(Duration::from_millis(520)).with_easing(ease_out_quint()),
                        |el, delta| el.opacity(delta).mt(px((1.0 - delta) * 14.0)),
                    ),
            )
    }

    /// Vermilion laser scanline with a translucent trailing veil.
    fn render_scanline_overlay(&self, display_h: f32, pal: &Palette) -> Option<AnyElement> {
        let progress = self.scan_anim_progress?;
        let y = (display_h * progress).clamp(0.0, display_h);
        let trail_h = 44.0_f32.min(y);
        let transparent = gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.0);
        let veil = gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.22);

        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px((y - trail_h).max(0.0)))
                .h(px(trail_h.max(2.0)))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(transparent, 0.0),
                    linear_color_stop(veil, 1.0),
                ))
                .border_b_2()
                .border_color(pal.accent)
                .into_any_element(),
        )
    }

    fn render_screenshot_stage(
        &self,
        session: &LoadedImage,
        display_w: f32,
        display_h: f32,
        scale: f32,
        pal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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

        let overlays: Vec<_> = if self.view_mode == ViewMode::Split || !self.show_overlays {
            Vec::new()
        } else {
            session
                .detections
                .iter()
                .enumerate()
                .map(|(idx, det)| self.render_detection_box(idx, det, scale, display_h, pal, cx))
                .collect()
        };

        let split = self.view_mode == ViewMode::Split && session.redacted_render.is_some();
        let scanline = self.render_scanline_overlay(display_h, pal);
        let drag_preview = self.render_drag_preview(pal);

        div()
            .id("screenshot-stage")
            .ml(px(self.pan.0))
            .mt(px(self.pan.1))
            .mr(px(-self.pan.0))
            .mb(px(-self.pan.1))
            .when(split, |stage| {
                let increment = cx.weak_entity();
                let decrement = cx.weak_entity();
                stage.cursor_col_resize()
                    .tab_index(0)
                    .focus_visible(|s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(px(0.0), px(0.0), pal.accent)
                                .spread_radius(px(2.0)),
                        ])
                    })
                    .role(gpui::Role::Slider)
                    .aria_label("Image comparison")
                    .aria_description("Before on the left, after on the right. Use the left and right arrow keys.")
                    .aria_orientation(gpui::Orientation::Horizontal)
                    .aria_numeric_value(self.compare.percent())
                    .aria_min_numeric_value(0.0)
                    .aria_max_numeric_value(100.0)
                    .aria_numeric_value_step(10.0)
                    .on_a11y_action(gpui::AccessibleAction::Increment, move |_, _, cx| {
                        let _ = increment.update(cx, |this, cx| this.nudge_split(0.1, cx));
                    })
                    .on_a11y_action(gpui::AccessibleAction::Decrement, move |_, _, cx| {
                        let _ = decrement.update(cx, |this, cx| this.nudge_split(-0.1, cx));
                    })
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        this.compare.hovered = *over;
                        cx.notify();
                    }))
            })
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
            .flex_shrink_0()
            .w(px(display_w))
            .h(px(display_h))
            .rounded(px(6.0))
            .when(!split, |stage| stage.border_1().border_color(pal.border_strong))
            .shadow(pal.stage_shadows())
            .map(|stage| {
                if split {
                    stage.child(self.compare.overlay(
                        Arc::clone(&session.original_render),
                        base_image,
                        display_w,
                        display_h,
                        pal,
                    ))
                } else {
                    stage.child(img(base_image).w(px(display_w)).h(px(display_h)))
                }
            })
            .child(bounds_tracker)
            .children(overlays)
            .when_some(self.check_overlay(scale, pal), gpui::ParentElement::child)
            .when_some(scanline, gpui::ParentElement::child)
            .when_some(drag_preview, gpui::ParentElement::child)
    }

    fn render_working_canvas(
        &self,
        session: &LoadedImage,
        pal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (fit_w, fit_h, base_scale) =
            Self::compute_fit_rect(session.original.width(), session.original.height(), window);
        let display_w = fit_w * self.zoom;
        let display_h = fit_h * self.zoom;
        let scale = base_scale * self.zoom;

        div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.handle_canvas_scroll(event, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if this.zoom > 1.01 {
                        this.pan_drag = Some((event.position, this.pan));
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .px_6()
                    .py_5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(Self::render_dot_grid_backdrop(pal))
                    .child(
                        self.render_screenshot_stage(session, display_w, display_h, scale, pal, cx),
                    )
                    .child(self.render_canvas_hud(pal, cx)),
            )
            .child(self.render_review(session, pal, cx))
            .child(self.render_unified_inspector_bar(session, pal, cx))
    }

    /// Compact floating studio HUD (bottom-right of canvas): Overlays Eye toggle (`H`) + Zoom controls.
    fn render_canvas_hud(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let overlays_on = self.show_overlays;

        div()
            .absolute()
            .right_5()
            .bottom_3p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .flex()
            .items_center()
            .gap_1p5()
            .when(self.view_mode != ViewMode::Split, |this| {
                this.child(
                    div()
                        .id("overlays-toggle-btn")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.handle_toggle_overlays(cx)))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .h(px(28.0))
                        .px_2p5()
                        .rounded(px(6.0))
                        .bg(if overlays_on {
                            pal.bg_hud
                        } else {
                            pal.accent_fill
                        })
                        .hover(|s| s.border_color(pal.border_strong))
                        .border_1()
                        .border_color(if overlays_on {
                            pal.border_subtle
                        } else {
                            pal.accent_border
                        })
                        .shadow(pal.thumb_shadows())
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if overlays_on {
                            pal.text_secondary
                        } else {
                            pal.accent
                        })
                        .child(icon(
                            if overlays_on {
                                icon_paths::EYE
                            } else {
                                icon_paths::EYE_OFF
                            },
                            13.0,
                            if overlays_on {
                                pal.text_secondary
                            } else {
                                pal.accent
                            },
                        ))
                        .child(if overlays_on { "Overlays" } else { "Hidden" })
                        .child(Self::render_kbd("H", pal)),
                )
            })
            .child(self.render_zoom_pill(pal, cx))
    }

    fn render_zoom_pill(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let pct = (self.zoom * 100.0).round() as u32;
        let is_zoomed = (self.zoom - 1.0).abs() > 0.01;

        div()
            .flex()
            .items_center()
            .h(px(28.0))
            .rounded(px(6.0))
            .bg(pal.bg_hud)
            .border_1()
            .border_color(pal.border_subtle)
            .shadow(pal.thumb_shadows())
            .overflow_hidden()
            .text_size(px(11.0))
            .child(
                div()
                    .id("zoom-out-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_out(cx)))
                    .w(px(26.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .child(icon(icon_paths::MINUS, 11.5, pal.text_secondary)),
            )
            .child(
                div()
                    .id("zoom-reset-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_reset(cx)))
                    .px_2()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_r_1()
                    .border_color(pal.border_subtle)
                    .hover(|s| s.bg(pal.bg_hover))
                    .font_family(Self::monospace_font())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if is_zoomed {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    })
                    .child(format!("{pct}%")),
            )
            .child(
                div()
                    .id("zoom-in-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_in(cx)))
                    .w(px(26.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .child(icon(icon_paths::PLUS, 11.5, pal.text_secondary)),
            )
            .when(is_zoomed, |this| {
                this.child(
                    div()
                        .id("zoom-fit-btn")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_reset(cx)))
                        .px_2()
                        .h_full()
                        .flex()
                        .items_center()
                        .border_l_1()
                        .border_color(pal.border_subtle)
                        .hover(|s| s.bg(pal.bg_hover))
                        .text_size(px(11.0))
                        .text_color(pal.accent)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child("Fit"),
                )
            })
    }

    /// Unified 36px Inspector + Category filter strip sitting cleanly above the bottom bar.
    fn render_unified_inspector_bar(
        &self,
        session: &LoadedImage,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let show_cats = self.view_mode != ViewMode::Split && !session.detections.is_empty();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .h(px(36.0))
            .px_5()
            .bg(pal.bg_chrome)
            .border_t_1()
            .border_color(pal.border_subtle)
            .child(self.render_explanation_strip(session, pal))
            .when(show_cats, |this| {
                this.child(Self::render_category_bar(session, pal, cx))
            })
    }

    fn render_category_bar(session: &LoadedImage, pal: &Palette, cx: &Context<Self>) -> AnyElement {
        const ORDER: &[SecretKind] = &[
            SecretKind::ApiKey,
            SecretKind::PrivateKey,
            SecretKind::Token,
            SecretKind::EnvSecret,
            SecretKind::Financial,
            SecretKind::GovernmentId,
            SecretKind::Email,
            SecretKind::Phone,
            SecretKind::NetworkAddress,
            SecretKind::QrCode,
            SecretKind::Barcode,
            SecretKind::HostPath,
            SecretKind::HighEntropy,
            SecretKind::Manual,
        ];

        let mut groups: Vec<(SecretKind, usize, usize)> = Vec::new();
        for &kind in ORDER {
            let total = session.detections.iter().filter(|d| d.kind == kind).count();
            if total > 0 {
                let enabled = session
                    .detections
                    .iter()
                    .filter(|d| d.kind == kind && d.enabled)
                    .count();
                groups.push((kind, enabled, total));
            }
        }

        div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .flex_wrap()
            .gap_1p5()
            .children(
                groups
                    .into_iter()
                    .enumerate()
                    .map(|(i, (kind, enabled, total))| {
                        let (border, _fill, chip_bg, chip_text) = pal.kind_colors(kind);
                        let active = enabled > 0;
                        div()
                            .id(("cat-pill", i))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_toggle_category(kind, window, cx);
                            }))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .h(px(24.0))
                            .rounded(px(4.0))
                            .bg(if active { chip_bg } else { pal.bg_surface })
                            .border_1()
                            .border_color(if active { border } else { pal.border_subtle })
                            .hover(|s| s.border_color(border))
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if active { chip_text } else { pal.text_muted })
                            .child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(if active {
                                border
                            } else {
                                pal.text_muted
                            }))
                            .child(kind.chip_label())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .opacity(0.8)
                                    .child(if enabled == total {
                                        format!("{total}")
                                    } else {
                                        format!("{enabled}/{total}")
                                    }),
                            )
                    }),
            )
            .into_any_element()
    }

    fn drag_rect(&self, idx: usize) -> Option<BBox> {
        self.edit_drag.filter(|d| d.index == idx).map(|d| d.rect)
    }

    fn detection_opacity(&self, top: f32, display_h: f32, is_hovered: bool) -> f32 {
        let any_hovered = self.hovered_detection.is_some() || self.review.selected.is_some();
        // Progressive scanline reveal: boxes light up smoothly as the vermilion beam sweeps past.
        let reveal_opacity = match self.scan_anim_progress {
            Some(progress) => {
                let norm_y = (top / display_h.max(1.0)).clamp(0.0, 1.0);
                ((progress - norm_y + 0.08) / 0.14).clamp(0.0, 1.0)
            }
            None => 1.0,
        };
        // Hover-Spotlight: dim sibling boxes gently so the inspected secret stands out cleanly.
        if any_hovered && !is_hovered {
            reveal_opacity * 0.32
        } else {
            reveal_opacity
        }
    }

    fn render_detection_box(
        &self,
        idx: usize,
        det: &Detection,
        scale: f32,
        display_h: f32,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let selected = self.review.selected == Some(idx);
        let manual = self
            .session
            .as_ref()
            .is_some_and(|s| idx >= s.automatic_len);
        let rect = self.drag_rect(idx).unwrap_or(det.rect);
        let left = rect.x as f32 * scale;
        let top = rect.y as f32 * scale;
        let width = (rect.width as f32 * scale).max(8.0);
        let height = (rect.height as f32 * scale).max(8.0);
        let is_hovered = self.hovered_detection == Some(idx) || selected;

        let box_opacity = self.detection_opacity(top, display_h, is_hovered);
        let (border, fill_color, chip_bg, chip_text) = if det.enabled {
            pal.kind_colors(det.kind)
        } else {
            (
                pal.disabled_box_border,
                pal.disabled_box_fill,
                pal.bg_elevated,
                pal.text_muted,
            )
        };

        let chip_top = if top >= 21.0 { -20.0 } else { height + 3.0 };

        div()
            .id(("detection-box", idx))
            .cursor(if manual {
                gpui::CursorStyle::OpenHand
            } else {
                gpui::CursorStyle::PointingHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if manual {
                        this.begin_edit(idx, None, event.position, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.handle_right_click_detection(idx, window, cx);
                }),
            )
            .when(!manual, |el| {
                el.on_click(cx.listener(move |this, _, window, cx| {
                    this.handle_toggle_detection(idx, window, cx);
                }))
            })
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
            .rounded(px(4.0))
            .opacity(box_opacity)
            // Quiet-at-rest: clean outline at rest, filled spotlight + badge on hover
            .when(is_hovered || !det.enabled, |this| this.bg(fill_color))
            .when(is_hovered, gpui::Styled::border_2)
            .when(!is_hovered, gpui::Styled::border_1)
            .when(!det.enabled, gpui::Styled::border_dashed)
            .border_color(if selected { pal.accent } else { border })
            .when(
                manual && (is_hovered || self.edit_drag.is_some_and(|d| d.index == idx)),
                |el| el.children(Self::resize_handles(idx, width, height, pal, cx)),
            )
            .when(is_hovered, |this| {
                this.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(chip_top))
                        .px_1p5()
                        .py_px()
                        .rounded(px(3.5))
                        .bg(chip_bg)
                        .border_1()
                        .border_color(border)
                        .shadow(pal.thumb_shadows())
                        .text_size(px(9.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(chip_text)
                        .whitespace_nowrap()
                        .child(if det.enabled {
                            det.kind.chip_label()
                        } else {
                            "SKIPPED"
                        }),
                )
            })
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
                .rounded(px(3.0))
                .bg(pal.accent_fill)
                .border_2()
                .border_dashed()
                .border_color(pal.accent)
                .into_any_element(),
        )
    }

    fn render_explanation_strip(&self, session: &LoadedImage, pal: &Palette) -> impl IntoElement {
        let base = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(px(11.5));

        if self.view_mode == ViewMode::Split {
            return base
                .text_color(pal.text_secondary)
                .child("Drag to compare · Flick to an edge · Arrow keys adjust 10% ·")
                .child(Self::render_kbd("B", pal))
                .child("Exit Split");
        }

        if let Some(item) = self.review.residual() {
            return base
                .text_color(pal.text_secondary)
                .child(if item.skipped.is_some() {
                    "Skipped on the source image · Check whether this area should stay visible."
                } else {
                    "PNG recheck · Inspect this area before adding a box. OCR can miss text."
                });
        }

        if let Some(idx) = self.review.selected.or(self.hovered_detection)
            && let Some(det) = session.detections.get(idx)
        {
            let (border, _fill, chip_bg, chip_text) = pal.kind_colors(det.kind);
            let action_hint = if idx >= session.automatic_len {
                if det.enabled {
                    "Drag to move · Drag a corner to resize · Right-click to remove"
                } else {
                    "Click to hide · Drag to move or resize"
                }
            } else if det.kind.is_visual_code() {
                if det.enabled {
                    "Click to keep visible"
                } else {
                    "Skipped · Click to re-hide"
                }
            } else if det.enabled {
                "Click to skip · Right-click for exceptions"
            } else {
                "Skipped · Click to re-hide · Right-click for exceptions"
            };

            return base
                .gap_2()
                .child(
                    div()
                        .px_1p5()
                        .py_px()
                        .rounded(px(3.0))
                        .bg(chip_bg)
                        .border_1()
                        .border_color(border)
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(chip_text)
                        .child(det.kind.chip_label()),
                )
                .child(
                    div()
                        .px_1p5()
                        .py_px()
                        .rounded(px(3.0))
                        .bg(pal.bg_track)
                        .text_size(px(10.5))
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

        base.text_color(pal.text_muted)
            .child("Hover to inspect · Click to toggle · Drag to redact ·")
            .child(Self::render_kbd("B", pal))
            .child("Split")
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

    fn render_bottom_bar(&self, pal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref() else {
            return Self::render_empty_bottom_bar(pal);
        };
        let status_summary = self.format_status_summary(session);

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(56.0))
            .px_5()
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

    fn render_floating_toast(toast: &Toast, pal: &Palette) -> impl IntoElement {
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
                            .child(token)
                            .child(div().text_color(pal.text_muted).child("×"))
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
                "set-barcodes",
                "Detect 1D barcodes",
                "Hide barcodes without decoding them",
                self.config.detect_barcodes,
                pal,
                |this, window, cx| {
                    this.config.detect_barcodes = !this.config.detect_barcodes;
                    this.persist_config(cx);
                    this.rerun_detectors_on_cached_ocr(true, window, cx);
                },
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

    fn render_settings_drawer(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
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
    fn attach_workspace_actions(el: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        el.on_action(cx.listener(|this, _: &PasteImage, window, cx| {
            this.handle_paste(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CopyCleanImage, window, cx| {
            this.handle_copy_clean(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CopyAndHide, window, cx| {
            this.handle_copy_and_hide(window, cx);
        }))
        .on_action(cx.listener(|this, _: &StyleBlur, window, cx| {
            this.handle_set_style(RedactionStyle::Blur, window, cx);
        }))
        .on_action(cx.listener(|this, _: &StylePixelate, window, cx| {
            this.handle_set_style(RedactionStyle::Pixelate, window, cx);
        }))
        .on_action(cx.listener(|this, _: &StyleSolid, window, cx| {
            this.handle_set_style(RedactionStyle::Solid, window, cx);
        }))
        .on_action(cx.listener(|this, _: &StyleLabel, window, cx| {
            this.handle_set_style(RedactionStyle::Label, window, cx);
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
        .on_action(cx.listener(|this, _: &TogglePreview, window, cx| {
            if this.session.is_some() {
                let next = match this.view_mode {
                    ViewMode::Original => ViewMode::Redacted,
                    ViewMode::Redacted | ViewMode::Split => ViewMode::Original,
                };
                this.handle_set_view_mode(next, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleSplit, window, cx| {
            this.handle_toggle_split(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleOverlays, _, cx| {
            this.handle_toggle_overlays(cx);
        }))
        .on_action(cx.listener(|_, _: &CaptureScreen, _, cx| {
            Self::handle_capture_screen(cx);
        }))
        .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
            this.handle_zoom_in(cx);
        }))
        .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
            this.handle_zoom_out(cx);
        }))
        .on_action(cx.listener(|this, _: &ZoomReset, _, cx| {
            this.handle_zoom_reset(cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| {
            this.handle_toggle_settings(cx);
        }))
        .on_action(cx.listener(|this, _: &EscapeAction, window, cx| {
            this.handle_escape(window, cx);
        }))
        .on_action(cx.listener(|_, _: &Quit, _, cx| {
            cx.quit();
        }))
    }
}

impl Render for KakusuWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Palette::for_mode(self.config.theme);
        if self.view_mode == ViewMode::Split
            && self.compare.advance(Instant::now(), cx.reduce_motion())
        {
            window.request_animation_frame();
        }
        let body = if let Some(session) = self.session.as_ref() {
            self.render_working_canvas(session, &pal, window, cx)
                .into_any_element()
        } else {
            Self::render_empty_state(&pal, cx).into_any_element()
        };

        let root = div()
            .key_context("KakusuWorkspace")
            .track_focus(&self.focus_handle)
            .tab_group()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if !this.settings_open
                    && !key.modifiers.modified()
                    && this.review_key(&key.key, window, cx)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if this.view_mode != ViewMode::Split
                    || this.settings_open
                    || key.modifiers.modified()
                {
                    return;
                }
                let step = match key.key.as_str() {
                    "tab" => {
                        window.focus_next(cx);
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    "left" => -0.1,
                    "right" => 0.1,
                    _ => return,
                };
                this.nudge_split(step, cx);
                window.prevent_default();
                cx.stop_propagation();
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.edit_drag.take().is_some() || this.drag_selection.take().is_some() {
                        cx.notify();
                    }
                    if this.compare.held() {
                        this.compare.release(Instant::now());
                        cx.notify();
                    }
                }),
            )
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
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    if this.pan_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            );

        Self::attach_workspace_actions(root, cx)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(pal.bg_canvas)
            .text_color(pal.text_primary)
            .child(self.render_header(&pal, cx))
            .child(body)
            .child(self.render_bottom_bar(&pal, cx))
            .when(self.settings_open, |this| {
                this.child(self.render_settings_drawer(&pal, cx))
            })
            .when_some(self.toast.as_ref(), |this, toast| {
                this.child(Self::render_floating_toast(toast, &pal))
            })
    }
}

#[cfg(test)]
mod privacy_tests {
    use super::{Exception, ScanState};

    #[test]
    fn pending_and_failed_scans_block_all_exports_until_reviewed() {
        let mut state = ScanState::Pending;
        for automatic in [false, true] {
            assert!(ScanState::Empty.export_error(automatic).is_some());
            assert!(state.export_error(automatic).is_some());
        }
        assert!(state.finish(7, 7, false));
        assert!(state.export_error(true).is_some());
        assert!(state.export_error(false).is_some());
        state.confirm_review(7, 6);
        assert_eq!(state, ScanState::Failed);
        state.confirm_review(7, 7);
        assert!(state.export_error(true).is_some());
        assert!(state.export_error(false).is_none());
        state.edited();
        assert!(state.export_error(false).is_some());
    }

    #[test]
    fn stale_results_cannot_unlock_new_scan_or_overwrite_retry() {
        let mut state = ScanState::Pending;
        assert!(!state.finish(5, 4, true));
        state.confirm_review(5, 5);
        assert_eq!(state, ScanState::Pending);
        assert!(state.finish(5, 5, true));
        assert!(!state.finish(5, 4, false));
        state.edited();
        assert!(state.export_error(false).is_none());
        assert!(state.export_error(true).is_none());
    }

    #[test]
    fn only_explicit_permanent_exception_can_persist() {
        for answer in [None, Some(0), Some(3), Some(usize::MAX)] {
            assert_eq!(Exception::from_answer(answer), Exception::Cancel);
        }
        assert_eq!(Exception::from_answer(Some(1)), Exception::SkipOnce);
        assert_eq!(Exception::from_answer(Some(2)), Exception::Always);
    }
}
