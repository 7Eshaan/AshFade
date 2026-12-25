//! Main GPUI view implementing the AshFade workspace.
//!
//! Visual direction (Obsidian Dark & Porcelain Light — pure monochrome):
//! - Integrated transparent macOS titlebar with draggable chrome and monochrome Viewfinder Seal.
//! - Analytic GPUI `SpringAnimation` physics on Mode, Style, Preset, Liquid Toggles, and Settings.
//! - Architectural dot grid on the canvas with an authentic monochrome `.env` redaction specimen.
//! - Smooth cubic ease-out optical scanline with staggered detection reveal and Retina menu bar
//!   scanning / checkmark draw-in animations.

mod canvas;
mod chrome;
mod edits;
mod empty;
mod review;
mod settings;

use edits::Edits;
use review::{EditDrag, Review};

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ashfade_core::{
    Allowlist, BBox, Confidence, Detection, OcrOutput, Preset, RedactionStyle, Region, SecretKind,
};
use gpui::{
    Bounds, Context, ExternalPaths, FocusHandle, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathPromptOptions, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent,
    SharedString, Task, Window, actions, div, prelude::*,
};
use image::RgbImage;

use crate::AshFadeRuntime;
use crate::clipboard::{self, Job, Origin};
use crate::compare::Compare;
use crate::config::AppConfig;
#[cfg(target_os = "macos")]
use crate::config::OcrEngineKind;
use crate::desktop::{DesktopBridge, TRAY_SUCCESS_FRAMES};
use crate::history::History;
use crate::theme::Palette;
use crate::worker::{
    OcrEngineHandle, render_preview, render_redacted_output, rgb_to_render_image,
    run_detectors_on_ocr,
};

/// Initial action triggered right after opening a [`AshFadeWorkspace`] window.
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

/// Built-in synthetic `.env` terminal sample screenshot (62 KB, 100% fake secrets)
/// embedded for 1-click "Try sample" first-launch experience with zero disk/network I/O.
const SAMPLE_DEMO_PNG: &[u8] = include_bytes!("../../../assets/demo/before.png");

#[allow(missing_docs)]
pub(crate) mod app_actions {
    use super::actions;
    actions!(
        ashfade,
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
            CheckForUpdates,
            EscapeAction,
            Quit,
        ]
    );
}

use app_actions::{
    CaptureScreen, CheckForUpdates, CopyAndHide, CopyCleanImage, EscapeAction, OpenFile,
    PasteImage, Quit, Redo, SavePng, StyleBlur, StyleLabel, StylePixelate, StyleSolid,
    ToggleOverlays, TogglePreview, ToggleSettings, ToggleSplit, Undo, ZoomIn, ZoomOut, ZoomReset,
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
    // Lazily populated when showing `Original` or `Split` (or while the first scan is pending);
    // dropped on large images while in `Redacted` mode to save ~36% steady-state RAM.
    original_render: Option<Arc<RenderImage>>,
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

/// Manual update check & verified install UI state (never triggers in background).
#[derive(Default)]
enum UpdateUiState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        latest_tag: String,
    },
    Available(ashfade_update::UpdateCheck),
    Installing {
        tag: String,
    },
    Installed(ashfade_update::InstalledUpdate),
    Failed {
        message: String,
        release_url: String,
    },
}

/// Top-level AshFade GPUI view entity.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct AshFadeWorkspace {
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
    theme_generation: u64,
    copy_confirm_generation: u64,
    padding_generation: u64,
    zoom_generation: u64,
    show_overlays: bool,
    compare: Compare,
    view_mode: ViewMode,
    hovered_detection: Option<usize>,
    scan: ScanState,
    show_scan_spinner: bool,
    scan_anim_progress: Option<f32>,
    scan_generation: u64,
    preview_generation: u64,
    copied_confirm: bool,
    toast_generation: u64,
    toast: Option<Toast>,
    update_state: UpdateUiState,
    update_generation: u64,
    update_task: Option<Task<()>>,
    scan_task: Option<Task<()>>,
    preview_task: Option<Task<()>>,
    copy_task: Option<Task<()>>,
    spinner_task: Option<Task<()>>,
    anim_task: Option<Task<()>>,
    toast_task: Option<Task<()>>,
    copy_confirm_task: Option<Task<()>>,
    tray_anim_task: Option<Task<()>>,
}

impl AshFadeWorkspace {
    /// Creates the workspace using the app-wide shared OCR engine and desktop bridge,
    /// loads TOML config, and registers window lifecycle hooks.
    pub(crate) fn new(
        focus_handle: FocusHandle,
        desktop: Rc<DesktopBridge>,
        engine: OcrEngineHandle,
        launch_action: LaunchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = cx.global::<AshFadeRuntime>().config.clone();
        desktop.set_resting_icon(config.auto_watch);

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

        let entity = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = entity.update(cx, |this, cx| {
                this.release_gpu_textures(window, cx);
            });
            true
        });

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
            theme_generation: 0,
            copy_confirm_generation: 0,
            padding_generation: 0,
            zoom_generation: 0,
            show_overlays: true,
            compare: Compare::default(),
            view_mode: ViewMode::Redacted,
            hovered_detection: None,
            scan: ScanState::Empty,
            show_scan_spinner: false,
            scan_anim_progress: None,
            scan_generation: 0,
            preview_generation: 0,
            copied_confirm: false,
            toast_generation: 0,
            toast: None,
            update_state: UpdateUiState::Idle,
            update_generation: 0,
            update_task: None,
            scan_task: None,
            preview_task: None,
            copy_task: None,
            spinner_task: None,
            anim_task: None,
            toast_task: None,
            copy_confirm_task: None,
            tray_anim_task: None,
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

    /// Defer polling until the current scan completes. Reading first would
    /// mark a new clipboard sequence as seen and silently lose the next job.
    pub(crate) fn poll_auto_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.config.auto_watch || self.scan == ScanState::Pending {
            return;
        }
        let Some((rgb, job)) = clipboard::read_for_scan(cx, Origin::Watch) else {
            return;
        };
        let has_active_work = self.drag_selection.is_some()
            || self.edit_drag.is_some()
            || self.review.active()
            || self.session.as_ref().is_some_and(|s| {
                s.history.can_undo()
                    || s.detections
                        .iter()
                        .any(|d| d.kind == SecretKind::Manual || !d.enabled)
            });
        if has_active_work {
            self.show_toast(
                "Auto-Watch skipped replacing edited screenshot",
                false,
                window,
                cx,
            );
            return;
        }
        self.load_image(rgb, Some(job), window, cx);
    }

    const fn shortcut_mod() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        }
    }

    const fn monospace_font() -> &'static str {
        crate::fonts::MONO
    }

    fn persist_config(&self, cx: &mut Context<Self>) {
        self.config.save();
        self.sync_config(cx);
    }

    fn sync_config(&self, cx: &mut Context<Self>) {
        let runtime = cx.global_mut::<AshFadeRuntime>();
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
        let rx = cx.prompt_for_new_path(&dir, Some("ashfade-redacted.png"));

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

        let original_render = Some(rgb_to_render_image(&rgb));
        let original = Arc::new(rgb);
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.preview_generation = self.preview_generation.wrapping_add(1);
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
                    let mut scratch = RgbImage::default();
                    let redacted_render =
                        render_preview(&original, &scan.detections, style, &mut scratch);
                    Ok::<_, anyhow::Error>((scan, redacted_render, scratch))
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
                cx.global_mut::<AshFadeRuntime>().next_tray_anim_gen();
                view.desktop.set_resting_icon(view.config.auto_watch);

                if let Ok((scan, redacted_render, scratch)) = scan_outcome {
                    // A preview requested during OCR still contains the old findings.
                    view.preview_task = None;
                    view.preview_generation = view.preview_generation.wrapping_add(1);
                    view.edit_drag = None;
                    view.hovered_detection = None;
                    let found_any = !scan.detections.is_empty();
                    let keep_original_render = view.view_mode != ViewMode::Redacted;
                    if let Some(session) = view.session.as_mut() {
                        if let Some(old) = session.redacted_render.replace(redacted_render) {
                            cx.drop_image(old, Some(window));
                        }
                        session.preview_scratch = scratch;
                        // Release the unredacted GPU texture while viewing `Redacted` on large
                        // screenshots to save ~66 MiB (4K) / ~118 MiB (5K) steady-state RAM.
                        if !keep_original_render
                            && u64::from(session.original.width())
                                * u64::from(session.original.height())
                                > 2_000_000
                            && let Some(orig_tex) = session.original_render.take()
                        {
                            cx.drop_image(orig_tex, Some(window));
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
                        view.copy_clean(Some(job), false, window, cx);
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
        let anim_gen = cx.global_mut::<AshFadeRuntime>().next_tray_anim_gen();
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut frame = 0usize;
            loop {
                let keep_going = this
                    .update(cx, |view, cx| {
                        if view.scan != ScanState::Pending
                            || view.scan_generation != generation
                            || cx.global::<AshFadeRuntime>().tray_anim_gen != anim_gen
                        {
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
        let anim_gen = cx.global_mut::<AshFadeRuntime>().next_tray_anim_gen();
        let task = cx.spawn_in(window, async move |this, cx| {
            for frame in 0..TRAY_SUCCESS_FRAMES {
                let keep = this
                    .update(cx, |view, cx| {
                        if cx.global::<AshFadeRuntime>().tray_anim_gen != anim_gen {
                            return false;
                        }
                        view.desktop.set_success_frame(frame);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(36))
                    .await;
            }

            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;

            let _ = this.update(cx, |view, cx| {
                if cx.global::<AshFadeRuntime>().tray_anim_gen == anim_gen
                    && view.scan != ScanState::Pending
                {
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
        self.review.invalidate();
        self.rebuild_redacted_preview_preserving_review(window, cx);
    }

    pub(super) fn rebuild_redacted_preview_preserving_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        self.edit_drag = None;
        self.scan.edited();
        self.copied_confirm = false;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let preview_gen = self.preview_generation;
        let scan_gen = self.scan_generation;
        let pixels = u64::from(session.original.width()) * u64::from(session.original.height());

        if pixels <= 1_500_000 {
            self.preview_task = None;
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
            return;
        }

        // Offload large (>1080p/4K/5K) preview re-renders off the UI thread so rapid box toggles
        // stay responsive at 120 fps and coalesce cleanly via `preview_generation`.
        let original = Arc::clone(&session.original);
        let detections = session.detections.clone();
        let style = self.config.style;
        let mut scratch = std::mem::take(&mut session.preview_scratch);
        cx.notify();
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let (new_render, scratch) = cx
                .background_executor()
                .spawn(async move {
                    let rendered = render_preview(&original, &detections, style, &mut scratch);
                    (rendered, scratch)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.scan_generation != scan_gen || view.preview_generation != preview_gen {
                    cx.drop_image(new_render, Some(window));
                    return;
                }
                if let Some(session) = view.session.as_mut() {
                    session.preview_scratch = scratch;
                    if let Some(old) = session.redacted_render.replace(new_render) {
                        cx.drop_image(old, Some(window));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn handle_copy_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_clean(None, false, window, cx);
    }

    fn handle_copy_and_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_clean(None, true, window, cx);
    }

    fn copy_clean(
        &mut self,
        job: Option<Job>,
        hide_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_ref() else {
            self.show_toast("Paste a screenshot first", true, window, cx);
            return;
        };
        if let Some(message) = self.export_error(job.is_some()) {
            self.show_toast(message, true, window, cx);
            return;
        }

        let original = Arc::clone(&session.original);
        let detections = session.detections.clone();
        let style = self.config.style;
        let revision = (self.scan_generation, self.preview_generation);

        // Offload full-frame redaction + clean PNG encoding off the UI thread (0 ms UI stall on 4K).
        self.copy_task = Some(cx.spawn_in(window, async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    let out = render_redacted_output(&original, &detections, style);
                    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                    let out = Ok::<_, anyhow::Error>((
                        crate::worker::render_redacted_rgb(&original, &detections, style),
                        Vec::new(),
                    ));
                    out.map(|(clean_rgb, clean_png)| (original, clean_rgb, clean_png))
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                if revision != (view.scan_generation, view.preview_generation)
                    || view.export_error(job.is_some()).is_some()
                {
                    if revision.0 == view.scan_generation {
                        view.show_toast("Image edited · Copy again when ready", false, window, cx);
                    }
                    return;
                }
                match rendered {
                    Ok((original, clean_rgb, clean_png)) => {
                        let automatic = job.map(|job| (job, original.as_ref()));
                        match clipboard::publish(cx, &clean_rgb, clean_png, automatic) {
                            Ok(false) => {
                                view.show_toast(
                                    "Clipboard or settings changed. Automatic copy skipped.",
                                    false,
                                    window,
                                    cx,
                                );
                            }
                            Ok(true) => {
                                view.play_tray_success_animation(window, cx);
                                view.trigger_copy_confirm(window, cx);
                                if hide_after {
                                    #[cfg(target_os = "windows")]
                                    window.minimize_window();
                                    #[cfg(not(target_os = "windows"))]
                                    cx.hide();
                                }
                            }
                            Err(err) => {
                                tracing::error!(?err, "failed to write image to clipboard");
                                view.show_toast(
                                    format!("Clipboard write failed: {err}"),
                                    true,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                    Err(err) => {
                        tracing::error!(?err, "failed to encode clean PNG");
                        view.show_toast(format!("PNG encode failed: {err}"), true, window, cx);
                    }
                }
            });
        }));
    }

    /// Morphs the primary Copy button into a monochrome confirmed state for 1.8 s in place.
    fn trigger_copy_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copied_confirm = true;
        self.copy_confirm_generation = self.copy_confirm_generation.wrapping_add(1);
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

    fn apply_exception_choice(
        &mut self,
        index: usize,
        det: &Detection,
        generation: u64,
        choice: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.session else { return };
        if self.scan_generation != generation
            || self.scan != ScanState::Ready
            || session.detections.get(index) != Some(det)
        {
            return;
        }
        match Exception::from_answer(choice) {
            Exception::SkipOnce => self.handle_toggle_detection(index, window, cx),
            Exception::Always => {
                let Some(token) = session.matched_texts.get(&det.rect).cloned() else {
                    return;
                };
                if !self.config.save_exception(&token, AppConfig::save) {
                    self.show_toast(
                        "Could not save exception. Allowlist unchanged.",
                        true,
                        window,
                        cx,
                    );
                    return;
                }
                self.sync_config(cx);
                self.rerun_detectors_on_cached_ocr(false, window, cx);
                self.show_toast(
                    "Allowed for future scans · Manage in Settings",
                    false,
                    window,
                    cx,
                );
            }
            Exception::Cancel => {}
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
        let toggle_label = if det.enabled {
            "Skip once"
        } else {
            "Hide again"
        };
        let mut buttons = vec![
            gpui::PromptButton::cancel("Cancel"),
            gpui::PromptButton::new(toggle_label),
        ];
        let title = if det.enabled {
            "Leave this finding visible?"
        } else {
            "Manage skipped finding"
        };
        let detail = if can_persist {
            buttons.push(gpui::PromptButton::new("Always allow"));
            if det.enabled {
                "Skip once changes only this box. Always allow saves the recognized value as plain text in config.toml and stops hiding it in future scans."
            } else {
                "Hide again restores redaction for this box. Always allow saves the recognized value as plain text in config.toml and stops hiding it in future scans."
            }
        } else if det.enabled {
            "This box cannot be linked to a single value. Skip once changes only this box."
        } else {
            "This box cannot be linked to a single value. Hide again restores redaction for this box."
        };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            title,
            Some(detail),
            &buttons,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await.ok();
            let _ = this.update_in(cx, |view, window, cx| {
                view.apply_exception_choice(index, &det, generation, choice, window, cx);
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
                        .filter(|d| d.kind == SecretKind::QrCode && self.config.detect_qr_codes)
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
        let preview = self.preview_generation;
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
                    if view.preview_generation == preview {
                        view.scan.confirm_review(view.scan_generation, generation);
                        cx.notify();
                    }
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
        self.padding_generation = self.padding_generation.wrapping_add(1);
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
        let prev_zoom = self.zoom;
        self.zoom = clamped;
        self.zoom_generation = self.zoom_generation.wrapping_add(1);
        if self.zoom <= 1.01 {
            self.pan = (0.0, 0.0);
        } else if prev_zoom > 0.0 {
            let ratio = self.zoom / prev_zoom;
            let (lx, ly) = self.pan_limits();
            self.pan.0 = (self.pan.0 * ratio).clamp(-lx, lx);
            self.pan.1 = (self.pan.1 * ratio).clamp(-ly, ly);
        }
        cx.notify();
    }

    fn pan_limits(&self) -> (f32, f32) {
        if let Some(b) = self.image_bounds.get() {
            let w = f32::from(b.size.width);
            let h = f32::from(b.size.height);
            ((w * 0.6).max(240.0), (h * 0.6).max(240.0))
        } else {
            let limit = 480.0 * self.zoom.max(1.0);
            (limit, limit)
        }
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
            if (self.zoom - 1.0).abs() > 0.005 {
                self.zoom_generation = self.zoom_generation.wrapping_add(1);
            }
            self.zoom = 1.0;
            self.pan = (0.0, 0.0);
            cx.notify();
        }
    }

    fn handle_canvas_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.session.is_none() || self.edit_drag.is_some() || self.drag_selection.is_some() {
            return;
        }
        let (dx, dy, is_pixels) = match event.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y), true),
            ScrollDelta::Lines(l) => (l.x * 24.0, l.y * 24.0, false),
        };
        if event.modifiers.platform || event.modifiers.control {
            if dy.abs() < f32::EPSILON {
                return;
            }
            let factor = if is_pixels {
                1.0 + (dy * 0.008).clamp(-0.25, 0.25)
            } else if dy > 0.0 {
                1.12
            } else {
                1.0 / 1.12
            };
            self.set_zoom(self.zoom * factor, cx);
        } else if self.zoom > 1.01 {
            let (lx, ly) = self.pan_limits();
            self.pan.0 = (self.pan.0 + dx).clamp(-lx, lx);
            self.pan.1 = (self.pan.1 + dy).clamp(-ly, ly);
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
        if let Some(session) = self.session.as_mut() {
            match mode {
                ViewMode::Original | ViewMode::Split => {
                    session
                        .original_render
                        .get_or_insert_with(|| rgb_to_render_image(&session.original));
                }
                ViewMode::Redacted => {
                    if session.redacted_render.is_some()
                        && u64::from(session.original.width())
                            * u64::from(session.original.height())
                            > 2_000_000
                        && let Some(orig_tex) = session.original_render.take()
                    {
                        cx.drop_image(orig_tex, Some(window));
                    }
                }
            }
        }
        self.view_mode = mode;
        self.drag_selection = None;
        self.compare.cancel();
        if mode == ViewMode::Split {
            self.compare
                .begin_hint_if_pending(Instant::now(), cx.reduce_motion());
        }
        self.hovered_detection = None;
        cx.notify();
    }

    fn handle_toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.config.theme = self.config.theme.toggle();
        self.theme_generation = self.theme_generation.wrapping_add(1);
        self.persist_config(cx);
        cx.notify();
    }

    pub(crate) fn handle_toggle_auto_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.auto_watch = !self.config.auto_watch;
        self.persist_config(cx);
        crate::sync_auto_watch_task(cx);
        if self.scan == ScanState::Pending {
            self.desktop.set_auto_watch_checked(self.config.auto_watch);
        } else {
            self.desktop.set_resting_icon(self.config.auto_watch);
        }
        if self.config.auto_watch {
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
            if let Some((x_px, width_px)) = self.split_pointer_px(event.position) {
                self.compare.press_px(x_px, width_px, Instant::now());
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
            let (lx, ly) = self.pan_limits();
            let dx = f32::from(event.position.x) - f32::from(start_pos.x);
            let dy = f32::from(event.position.y) - f32::from(start_pos.y);
            self.pan.0 = (start_pan.0 + dx).clamp(-lx, lx);
            self.pan.1 = (start_pan.1 + dy).clamp(-ly, ly);
            cx.notify();
            return;
        }
        if self.compare.held() {
            if !event.dragging() {
                self.compare.cancel();
            } else if let Some((x_px, width_px)) = self.split_pointer_px(event.position) {
                self.compare.move_px(x_px, width_px, Instant::now());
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

    fn split_pointer_px(&self, pos: Point<Pixels>) -> Option<(f32, f32)> {
        let bounds = self.image_bounds.get()?;
        let width = f32::from(bounds.size.width);
        (width > 0.0).then(|| (f32::from(pos.x - bounds.left()), width))
    }

    fn nudge_split(&mut self, step: f32, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::Split && !self.settings_open {
            self.compare.nudge(step);
            cx.notify();
        }
    }

    fn set_split_target(&mut self, target: f32, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::Split && !self.settings_open {
            self.compare.set_target(target);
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
        self.preview_task = None;
        self.copy_task = None;
        if let Some(session) = self.session.take() {
            if let Some(orig) = session.original_render {
                cx.drop_image(orig, Some(window));
            }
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

    fn attach_style_and_view_actions(el: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        el.on_action(cx.listener(|this, _: &StyleBlur, window, cx| {
            if !this.settings_open {
                this.handle_set_style(RedactionStyle::Blur, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &StylePixelate, window, cx| {
            if !this.settings_open {
                this.handle_set_style(RedactionStyle::Pixelate, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &StyleSolid, window, cx| {
            if !this.settings_open {
                this.handle_set_style(RedactionStyle::Solid, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &StyleLabel, window, cx| {
            if !this.settings_open {
                this.handle_set_style(RedactionStyle::Label, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &TogglePreview, window, cx| {
            if !this.settings_open && this.session.is_some() {
                let next = match this.view_mode {
                    ViewMode::Original => ViewMode::Redacted,
                    ViewMode::Redacted | ViewMode::Split => ViewMode::Original,
                };
                this.handle_set_view_mode(next, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleSplit, window, cx| {
            if !this.settings_open {
                this.handle_toggle_split(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleOverlays, _, cx| {
            if !this.settings_open {
                this.handle_toggle_overlays(cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
            if !this.settings_open {
                this.handle_zoom_in(cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
            if !this.settings_open {
                this.handle_zoom_out(cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ZoomReset, _, cx| {
            if !this.settings_open {
                this.handle_zoom_reset(cx);
            }
        }))
    }

    fn attach_workspace_actions(el: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        let el = Self::attach_style_and_view_actions(el, cx);
        el.on_action(cx.listener(|this, _: &PasteImage, window, cx| {
            if !this.settings_open {
                this.handle_paste(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CopyCleanImage, window, cx| {
            if !this.settings_open {
                this.handle_copy_clean(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CopyAndHide, window, cx| {
            if !this.settings_open {
                this.handle_copy_and_hide(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &SavePng, window, cx| {
            if !this.settings_open {
                this.handle_save_png(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &OpenFile, window, cx| {
            if !this.settings_open {
                Self::handle_open_file(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Undo, window, cx| {
            if !this.settings_open {
                this.handle_undo(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Redo, window, cx| {
            if !this.settings_open {
                this.handle_redo(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &CaptureScreen, _, cx| {
            if !this.settings_open {
                Self::handle_capture_screen(cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| {
            this.handle_toggle_settings(cx);
        }))
        .on_action(cx.listener(|this, _: &CheckForUpdates, _, cx| {
            this.handle_menu_check_for_updates(cx);
        }))
        .on_action(cx.listener(|this, _: &EscapeAction, window, cx| {
            this.handle_escape(window, cx);
        }))
        .on_action(cx.listener(|_, _: &Quit, _, cx| {
            cx.quit();
        }))
    }
    fn handle_workspace_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if !self.settings_open && !key.modifiers.modified() && self.review_key(&key.key, window, cx)
        {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.view_mode != ViewMode::Split
            || self.settings_open
            || key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.platform
        {
            return;
        }
        let unit_step = if key.modifiers.shift { 0.1 } else { 0.01 };
        match key.key.as_str() {
            "tab" => {
                window.focus_next(cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            "left" | "down" => self.nudge_split(-unit_step, cx),
            "right" | "up" => self.nudge_split(unit_step, cx),
            "pagedown" => self.nudge_split(-0.1, cx),
            "pageup" => self.nudge_split(0.1, cx),
            "home" => self.set_split_target(0.0, cx),
            "end" => self.set_split_target(1.0, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl Render for AshFadeWorkspace {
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
            .key_context("AshFadeWorkspace")
            .track_focus(&self.focus_handle)
            .tab_group()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_workspace_key_down(event, window, cx);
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
            .font_family(crate::fonts::SANS)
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
