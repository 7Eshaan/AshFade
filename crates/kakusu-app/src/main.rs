//! **Kakusu** desktop application powered by GPUI 0.3.
//!
//! Closing the window (`×` or `Esc` on the empty screen) hides Kakusu to the menu bar & Dock
//! so the tray icon, `⌘⇧6` capture hotkey, and Auto-Watch clipboard cleaner remain active.
//! Clicking the Dock icon, choosing **Open Kakusu** in the menu bar, or pressing `⌘⇧6`
//! re-opens the window instantly. Use `⌘Q` / **Quit Kakusu** to exit completely.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod capture_overlay;
mod clipboard;
mod compare;
mod config;
mod desktop;
mod history;
mod icons;
#[cfg(target_os = "macos")]
mod large_alloc;
#[cfg(target_os = "macos")]
mod live;
mod theme;
mod worker;
mod workspace;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use gpui::{
    App, Bounds, Global, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowHandle,
    WindowId, WindowKind, WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;

use crate::capture_overlay::CaptureOverlayView;
use crate::config::AppConfig;
use crate::desktop::{DesktopBridge, DesktopEvent, TRAY_SUCCESS_FRAMES};
use crate::worker::{OcrEngineHandle, render_redacted_output};
use crate::workspace::app_actions::{
    CaptureScreen, CopyAndHide, CopyCleanImage, EscapeAction, OpenFile, PasteImage, Quit, Redo,
    SavePng, StyleBlur, StyleLabel, StylePixelate, StyleSolid, ToggleOverlays, TogglePreview,
    ToggleSettings, ToggleSplit, Undo, ZoomIn, ZoomOut, ZoomReset,
};
use crate::workspace::{KakusuWorkspace, LaunchAction};

/// 100% offline GPU-accelerated secret redactor for screenshots.
#[derive(Debug, Parser)]
#[command(name = "kakusu-app", version, about)]
struct AppArgs {
    /// Immediately paste and scan the current clipboard image on launch.
    #[arg(long, alias = "clipboard")]
    paste: bool,

    /// Optional image file to open immediately on launch.
    file: Option<PathBuf>,
}

/// Idle timeout before unloading resident `rten` OCR models when running headless in the tray.
const IDLE_MODEL_UNLOAD_AFTER: Duration = Duration::from_secs(60);

/// App-lifetime state shared across the menu bar tray, global hotkey, headless Auto-Watch,
/// Dock reopen / Open-With handler, and any open [`KakusuWorkspace`] window.
pub(crate) struct KakusuRuntime {
    pub(crate) desktop: Rc<DesktopBridge>,
    pub(crate) engine: OcrEngineHandle,
    pub(crate) config: AppConfig,
    pub(crate) pending_open_files: Arc<Mutex<Vec<PathBuf>>>,
    pub(crate) active_window: Option<WindowHandle<KakusuWorkspace>>,
    capture_launch: CaptureLaunch,
    pub(crate) capture_overlays: Vec<WindowHandle<CaptureOverlayView>>,
    pub(crate) watch: clipboard::Watch,
    pub(crate) headless_scanning: bool,
}

impl Global for KakusuRuntime {}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let args = AppArgs::parse();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        paste = args.paste,
        has_file = args.file.is_some(),
        "starting Kakusu desktop app"
    );

    let initial_action = if let Some(path) = args.file {
        LaunchAction::OpenFile(path)
    } else if args.paste {
        LaunchAction::Paste
    } else {
        LaunchAction::None
    };

    let pending_open_files: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let open_files_sink = Arc::clone(&pending_open_files);

    let app = application().with_assets(icons::KakusuAssets);
    app.on_open_urls(move |urls: Vec<String>| {
        if let Ok(mut queue) = open_files_sink.lock() {
            for raw in urls {
                if let Some(path) = parse_file_url(&raw) {
                    queue.push(path);
                }
            }
        }
    });
    app.on_reopen(|cx: &mut App| {
        open_or_focus_window(LaunchAction::None, cx);
    });

    app.run(move |cx: &mut App| {
        // Initialize system tray, runtime Dock icon, and global hotkey on the main thread.
        let initial_config = AppConfig::load();
        let desktop = Rc::new(DesktopBridge::init(initial_config.auto_watch));
        let engine = OcrEngineHandle::default();
        desktop.set_resting_icon(initial_config.auto_watch);

        // Warm the preferred offline OCR engine off the UI thread (Apple Vision on macOS,
        // or embedded pure-Rust `ocrs` elsewhere) so the very first paste/capture feels instant.
        let warm_engine = engine.clone();
        let initial_ocr_kind = initial_config.ocr_engine;
        cx.background_executor()
            .spawn(async move {
                warm_engine.warm_for(initial_ocr_kind);
            })
            .detach();

        cx.set_global(KakusuRuntime {
            desktop,
            engine,
            config: initial_config,
            pending_open_files,
            active_window: None,
            capture_launch: CaptureLaunch::default(),
            capture_overlays: Vec::new(),
            watch: clipboard::Watch::default(),
            headless_scanning: false,
        });

        #[cfg(target_os = "macos")]
        live::init(cx);
        register_menus_and_keybindings(cx);

        // Closing the window frees GPU textures while keeping Kakusu resident in menu bar / Dock.
        cx.on_window_closed(|cx, closed_id| {
            let runtime = cx.global_mut::<KakusuRuntime>();
            if runtime
                .active_window
                .is_some_and(|handle| handle.window_id() == closed_id)
            {
                runtime.watch.invalidate();
                runtime.active_window = None;
            }
            runtime
                .capture_overlays
                .retain(|handle| handle.window_id() != closed_id);
        })
        .detach();

        spawn_desktop_event_loop(cx);
        spawn_headless_auto_watch_loop(cx);
        spawn_idle_model_reaper(cx);
        open_or_focus_window(initial_action, cx);
    });
}

fn register_menus_and_keybindings(cx: &mut App) {
    cx.set_menus(vec![
        Menu::new("Kakusu").items(vec![
            MenuItem::action("Settings…", ToggleSettings),
            MenuItem::separator(),
            MenuItem::action("Quit Kakusu", Quit),
        ]),
        Menu::new("File").items(vec![
            MenuItem::action("Open Image…", OpenFile),
            MenuItem::action("Capture Region / Screen", CaptureScreen),
            MenuItem::separator(),
            MenuItem::action("Save Clean PNG…", SavePng),
        ]),
        Menu::new("Edit").items(vec![
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::action("Paste Screenshot", PasteImage),
            MenuItem::action("Copy Clean Image", CopyCleanImage),
            MenuItem::action("Copy Clean Image & Hide", CopyAndHide),
        ]),
        Menu::new("View").items(vec![
            MenuItem::action("Style: Blur", StyleBlur),
            MenuItem::action("Style: Pixelate", StylePixelate),
            MenuItem::action("Style: Solid", StyleSolid),
            MenuItem::action("Style: Label", StyleLabel),
            MenuItem::separator(),
            MenuItem::action("Toggle Split View", ToggleSplit),
            MenuItem::action("Toggle Original / Redacted", TogglePreview),
            MenuItem::action("Show / Hide Detection Overlays", ToggleOverlays),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Reset Zoom", ZoomReset),
        ]),
    ]);

    cx.bind_keys([
        KeyBinding::new("cmd-v", PasteImage, None),
        KeyBinding::new("ctrl-v", PasteImage, None),
        KeyBinding::new("enter", CopyCleanImage, None),
        KeyBinding::new("shift-enter", CopyAndHide, None),
        KeyBinding::new("1", StyleBlur, None),
        KeyBinding::new("2", StylePixelate, None),
        KeyBinding::new("3", StyleSolid, None),
        KeyBinding::new("4", StyleLabel, None),
        KeyBinding::new("cmd-s", SavePng, None),
        KeyBinding::new("ctrl-s", SavePng, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("ctrl-o", OpenFile, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("ctrl-z", Undo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("ctrl-shift-z", Redo, None),
        KeyBinding::new("ctrl-y", Redo, None),
        KeyBinding::new("space", TogglePreview, None),
        KeyBinding::new("b", ToggleSplit, None),
        KeyBinding::new("h", ToggleOverlays, None),
        KeyBinding::new("cmd-shift-6", CaptureScreen, None),
        KeyBinding::new("ctrl-shift-6", CaptureScreen, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("cmd-,", ToggleSettings, None),
        KeyBinding::new("ctrl-,", ToggleSettings, None),
        KeyBinding::new("escape", EscapeAction, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

// Cover the compositor delay and asynchronous window creation. A late
// overlay must never survive Escape or a selection on another display.
#[derive(Default)]
struct CaptureLaunch {
    generation: u64,
    pending: usize,
}

impl CaptureLaunch {
    fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = 0;
    }

    fn finished(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.pending == 0 {
            return false;
        }
        self.pending -= 1;
        true
    }
}

/// Closes and frees GPU textures for every open capture overlay except `caller_id`
/// (which cleans up and closes itself directly to avoid re-entrant entity borrows).
pub(crate) fn close_other_capture_overlays(caller_id: WindowId, cx: &mut App) {
    let runtime = cx.global_mut::<KakusuRuntime>();
    runtime.capture_launch.cancel();
    let others = std::mem::take(&mut runtime.capture_overlays);
    for handle in others {
        if handle.window_id() != caller_id {
            let _ = handle.update(cx, |view, window, cx| {
                view.drop_texture_and_close(window, cx);
            });
        }
    }
}

/// Captures every connected display cleanly (hiding Kakusu first if open) and launches
/// simultaneous borderless crosshair region-selection overlays (`⌘⇧6` / `Ctrl+Shift+6`).
pub(crate) fn start_interactive_capture(cx: &mut App) {
    if cx.global::<KakusuRuntime>().capture_launch.pending != 0 {
        return;
    }
    if !cx.global::<KakusuRuntime>().capture_overlays.is_empty() {
        if let Some(first) = cx
            .global::<KakusuRuntime>()
            .capture_overlays
            .first()
            .copied()
        {
            let focused = first.update(cx, |_, window, cx| {
                cx.activate(true);
                window.activate_window();
            });
            if focused.is_ok() {
                return;
            }
        }
        cx.global_mut::<KakusuRuntime>().capture_overlays.clear();
    }

    cx.global_mut::<KakusuRuntime>().capture_launch.pending = 1;
    let had_window = cx.global::<KakusuRuntime>().active_window.is_some();
    if had_window {
        #[cfg(target_os = "windows")]
        if let Some(handle) = cx.global::<KakusuRuntime>().active_window {
            let _ = handle.update(cx, |_, window, _| window.minimize_window());
        }
        #[cfg(not(target_os = "windows"))]
        cx.hide();
    }

    cx.spawn(async move |cx| {
        if had_window {
            // Allow OS compositor to complete hiding/minimizing Kakusu before snapping displays.
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
        }

        let captured = cx
            .background_executor()
            .spawn(async { capture::capture_all_screens() })
            .await;

        cx.update(|cx| match captured {
            Ok(monitors) => open_capture_overlays(monitors, had_window, cx),
            Err(err) => {
                cx.global_mut::<KakusuRuntime>().capture_launch.cancel();
                tracing::error!(?err, "screen capture failed");
                open_or_focus_window(LaunchAction::ShowError(err.to_string()), cx);
            }
        });
    })
    .detach();
}

fn open_capture_overlays(
    mut monitors: Vec<capture::CapturedMonitor>,
    restore_on_cancel: bool,
    cx: &mut App,
) {
    let displays = cx.displays();
    let primary_id = cx.primary_display().map(|d| d.id());
    let mut used = vec![false; monitors.len()];
    let mut targets = Vec::new();

    if displays.is_empty() {
        if let Some(mon) = monitors.into_iter().next() {
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1440.0), px(900.0)));
            targets.push((None, bounds, mon.image));
        }
    } else {
        for display in &displays {
            let bounds = display.bounds();
            let is_primary = primary_id.is_some_and(|pid| pid == display.id());
            let rect = (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            );
            if let Some(idx) = capture::match_monitor_index(&monitors, &used, rect, is_primary) {
                used[idx] = true;
                targets.push((
                    Some(display.id()),
                    bounds,
                    std::mem::take(&mut monitors[idx].image),
                ));
            }
        }
        // Fallback if GPUI reported displays that didn't match: open primary capture.
        if targets.is_empty()
            && let Some(mon) = monitors.into_iter().next()
        {
            let primary = cx.primary_display();
            let bounds = primary.as_ref().map_or_else(
                || Bounds::new(point(px(0.0), px(0.0)), size(px(1440.0), px(900.0))),
                |d| d.bounds(),
            );
            targets.push((primary.map(|d| d.id()), bounds, mon.image));
        }
    }

    let launch = &mut cx.global_mut::<KakusuRuntime>().capture_launch;
    launch.pending = targets.len();
    let generation = launch.generation;
    for (display_id, bounds, image) in targets {
        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: true,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                display_id,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    CaptureOverlayView::new(focus_handle, image, restore_on_cancel)
                })
            },
        );

        cx.spawn(async move |cx| {
            let result = open_task.await;
            cx.update(|cx| {
                let runtime = cx.global_mut::<KakusuRuntime>();
                if !runtime.capture_launch.finished(generation) {
                    if let Ok(handle) = result {
                        let _ = handle.update(cx, |view, window, cx| {
                            view.drop_texture_and_close(window, cx);
                        });
                    }
                    return;
                }
                if let Ok(handle) = result {
                    runtime.capture_overlays.push(handle);
                    cx.activate(true);
                } else if runtime.capture_launch.pending == 0 && runtime.capture_overlays.is_empty()
                {
                    open_or_focus_window(
                        LaunchAction::ShowError("Could not open capture overlay".into()),
                        cx,
                    );
                } else {
                    tracing::warn!("Could not open a display capture overlay");
                }
            });
        })
        .detach();
    }
}

/// Focuses the existing Kakusu window if open, or opens a fresh window reusing the warm OCR engine.
pub(crate) fn open_or_focus_window(action: LaunchAction, cx: &mut App) {
    if let Some(handle) = cx.global::<KakusuRuntime>().active_window {
        let mut action_slot = Some(action);
        let updated = handle.update(cx, |view, window, cx| {
            let act = action_slot.take().unwrap_or(LaunchAction::None);
            match act {
                LaunchAction::None => {
                    cx.activate(true);
                    window.activate_window();
                }
                LaunchAction::Paste => {
                    cx.activate(true);
                    window.activate_window();
                    view.handle_paste(window, cx);
                }
                LaunchAction::OpenFile(path) => {
                    cx.activate(true);
                    window.activate_window();
                    view.handle_open_path(&path, window, cx);
                }
                LaunchAction::LoadedImage(rgb) => {
                    cx.activate(true);
                    window.activate_window();
                    view.load_captured_image(rgb, window, cx);
                }
                LaunchAction::ShowError(msg) => {
                    cx.activate(true);
                    window.activate_window();
                    view.show_error_toast(msg, window, cx);
                }
            }
        });
        if updated.is_ok() {
            return;
        }
        cx.global_mut::<KakusuRuntime>().active_window = None;
        let action = action_slot.unwrap_or(LaunchAction::None);
        return open_fresh_window(action, cx);
    }

    open_fresh_window(action, cx);
}

fn open_fresh_window(action: LaunchAction, cx: &mut App) {
    cx.global_mut::<KakusuRuntime>().watch.invalidate();
    let bounds = Bounds::centered(None, size(px(1140.0), px(750.0)), cx);
    let desktop = Rc::clone(&cx.global::<KakusuRuntime>().desktop);
    let engine = cx.global::<KakusuRuntime>().engine.clone();

    let open_task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Kakusu".into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: cfg!(target_os = "macos")
                    .then(|| point(px(16.0), px(18.0))),
            }),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                let focus_handle = cx.focus_handle();
                focus_handle.focus(window, cx);
                KakusuWorkspace::new(focus_handle, desktop, engine, action, window, cx)
            })
        },
    );

    cx.spawn(async move |cx| {
        if let Ok(handle) = open_task.await {
            cx.update(|cx| {
                cx.global_mut::<KakusuRuntime>().active_window = Some(handle);
                cx.activate(true);
            });
        }
    })
    .detach();
}

/// App-level event poller for menu bar tray items and the `⌘⇧6` global hotkey.
/// Runs continuously even when all windows are closed.
fn spawn_desktop_event_loop(cx: &App) {
    cx.spawn(async move |cx| {
        loop {
            #[cfg(target_os = "macos")]
            let interval = cx.update(|cx| if live::active(cx) { 16 } else { 80 });
            #[cfg(not(target_os = "macos"))]
            let interval = 80;
            cx.background_executor()
                .timer(Duration::from_millis(interval))
                .await;
            cx.update(|cx| {
                let events = cx.global::<KakusuRuntime>().desktop.poll_events();
                for ev in events {
                    handle_desktop_event(ev, cx);
                }

                let opened_paths: Vec<PathBuf> = cx
                    .global::<KakusuRuntime>()
                    .pending_open_files
                    .lock()
                    .map_or_default(|mut q| std::mem::take(&mut *q));
                if let Some(path) = opened_paths.into_iter().last() {
                    open_or_focus_window(LaunchAction::OpenFile(path), cx);
                }
            });
        }
    })
    .detach();
}

fn handle_desktop_event(event: DesktopEvent, cx: &mut App) {
    match event {
        DesktopEvent::ShowWindow => {
            open_or_focus_window(LaunchAction::None, cx);
        }
        DesktopEvent::CaptureScreen => {
            start_interactive_capture(cx);
        }
        DesktopEvent::ToggleAutoWatch => {
            if let Some(handle) = cx.global::<KakusuRuntime>().active_window {
                let _ = handle.update(cx, |view, window, cx| {
                    view.handle_toggle_auto_watch(window, cx);
                });
            } else {
                let watched = {
                    let runtime = cx.global_mut::<KakusuRuntime>();
                    runtime.watch.invalidate();
                    runtime.config.auto_watch = !runtime.config.auto_watch;
                    runtime.config.save();
                    runtime.config.auto_watch
                };
                if watched {
                    clipboard::arm(cx);
                }
                let runtime = cx.global::<KakusuRuntime>();
                if runtime.headless_scanning {
                    runtime.desktop.set_auto_watch_checked(watched);
                } else {
                    runtime.desktop.set_resting_icon(watched);
                }
            }
        }
        #[cfg(target_os = "macos")]
        DesktopEvent::Live(action) => live::handle(action, cx),
        DesktopEvent::Quit => cx.quit(),
    }
}

/// Runs Auto-Watch silently in the menu bar whenever the user has closed the main window.
/// Reads live configuration from [`KakusuRuntime`] in memory (zero periodic disk I/O).
fn spawn_headless_auto_watch_loop(cx: &App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(750))
                .await;
            cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if runtime.active_window.is_some()
                    || runtime.headless_scanning
                    || !runtime.config.auto_watch
                {
                    return;
                }
                let Some((rgb, job)) = clipboard::read_for_scan(cx, clipboard::Origin::Tray) else {
                    return;
                };
                let runtime = cx.global_mut::<KakusuRuntime>();
                runtime.headless_scanning = true;
                run_headless_auto_clean(
                    rgb,
                    job,
                    runtime.config.clone(),
                    runtime.engine.clone(),
                    cx,
                );
            });
        }
    })
    .detach();
}

/// Periodically unloads the embedded `rten` neural OCR models after 60 s of inactivity while
/// running headless in the menu bar. The allocator may retain released pages.
fn spawn_idle_model_reaper(cx: &App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(15))
                .await;
            cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if runtime.active_window.is_none() && !runtime.headless_scanning {
                    runtime.engine.unload_if_idle(IDLE_MODEL_UNLOAD_AFTER);
                }
            });
        }
    })
    .detach();
}

/// Converts a macOS `file://...` URL (or raw path string) delivered by Dock drop / *Open With*
/// into a local [`PathBuf`], percent-decoding UTF-8 sequences cleanly.
fn parse_file_url(raw: &str) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix("file://") {
        let stripped = rest.strip_prefix("localhost").unwrap_or(rest);
        if !stripped.starts_with('/') {
            return None;
        }
        let bytes = stripped.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
            {
                decoded.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            decoded.push(bytes[i]);
            i += 1;
        }
        let path = String::from_utf8(decoded).ok()?;
        if path.starts_with("//") || path.contains(['\0', '\\']) {
            return None;
        }
        Some(PathBuf::from(path))
    } else if !raw.contains("://") && !raw.is_empty() {
        Some(PathBuf::from(raw))
    } else {
        None
    }
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn run_headless_auto_clean(
    rgb: image::RgbImage,
    job: clipboard::Job,
    cfg: AppConfig,
    engine: OcrEngineHandle,
    cx: &App,
) {
    // Animate the menu bar laser sweep while scanning silently in the background.
    cx.spawn(async move |cx| {
        let mut frame = 0usize;
        loop {
            let keep_going = cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if !runtime.headless_scanning {
                    return false;
                }
                runtime.desktop.set_scan_frame(frame);
                true
            });
            if !keep_going {
                break;
            }
            frame = frame.wrapping_add(1);
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let style = cfg.style;
        let outcome = cx
            .background_executor()
            .spawn(async move {
                let scan = engine.scan(&rgb, &cfg)?;
                if scan.detections.is_empty() {
                    return Ok::<_, anyhow::Error>(None);
                }
                let (clean_rgb, clean_png) = render_redacted_output(&rgb, &scan.detections, style)?;
                Ok(Some((rgb, clean_rgb, clean_png)))
            })
            .await;

        let mut play_success = false;
        cx.update(|cx| {
            cx.global_mut::<KakusuRuntime>().headless_scanning = false;
            if let Ok(Some((rgb, clean_rgb, clean_png))) = outcome {
                play_success = clipboard::publish(cx, &clean_rgb, clean_png, Some((job, &rgb)))
                    .unwrap_or_else(|_| {
                        tracing::warn!("Auto-Watch clipboard write failed");
                        false
                    });
            } else if outcome.is_err() {
                tracing::warn!("Auto-Watch scan failed, clipboard left unchanged");
            }
            if !play_success {
                let runtime = cx.global::<KakusuRuntime>();
                runtime.desktop.set_resting_icon(runtime.config.auto_watch);
            }
        });

        if play_success {
            for frame in 0..TRAY_SUCCESS_FRAMES {
                cx.update(|cx| {
                    cx.global::<KakusuRuntime>()
                        .desktop
                        .set_success_frame(frame);
                });
                cx.background_executor()
                    .timer(Duration::from_millis(36))
                    .await;
            }
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if !runtime.headless_scanning {
                    runtime.desktop.set_resting_icon(runtime.config.auto_watch);
                }
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::parse_file_url;

    #[test]
    fn late_overlay_cannot_join_a_new_capture() {
        let mut launch = super::CaptureLaunch {
            generation: 1,
            pending: 2,
        };
        assert!(launch.finished(1));
        launch.cancel();
        launch.pending = 1;
        assert!(!launch.finished(1));
        assert_eq!(launch.pending, 1);
        assert!(launch.finished(2));
        assert_eq!(launch.pending, 0);
    }

    #[test]
    fn parse_file_url_decodes_macos_finder_paths() {
        assert_eq!(
            parse_file_url("file:///Users/demo/Desktop/Screen%20Shot%201.png"),
            Some(PathBuf::from("/Users/demo/Desktop/Screen Shot 1.png"))
        );
        assert_eq!(
            parse_file_url("file://localhost/tmp/test.webp"),
            Some(PathBuf::from("/tmp/test.webp"))
        );
        for remote in [
            "https://example.com/img.png",
            "file://server/shot.png",
            "file://localhost.invalid/shot.png",
            "file:///%2fserver/share",
            "file:///a%00.png",
        ] {
            assert_eq!(parse_file_url(remote), None);
        }
    }
}
