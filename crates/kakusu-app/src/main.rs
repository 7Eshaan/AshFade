//! **Kakusu** desktop application powered by GPUI 0.3.
//!
//! Closing the window (`×` or `Esc` on the empty screen) hides Kakusu to the menu bar & Dock
//! so the tray icon, `⌘⇧6` capture hotkey, and Auto-Watch clipboard cleaner remain active.
//! Clicking the Dock icon, choosing **Open Kakusu** in the menu bar, or pressing `⌘⇧6`
//! re-opens the window instantly. Use `⌘Q` / **Quit Kakusu** to exit completely.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod config;
mod desktop;
mod history;
mod theme;
mod worker;
mod workspace;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use clap::Parser;
use gpui::{
    App, Bounds, Global, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;

use crate::config::AppConfig;
use crate::desktop::{DesktopBridge, DesktopEvent, TRAY_SUCCESS_FRAMES};
use crate::worker::{OcrEngineHandle, render_redacted_output};
use crate::workspace::app_actions::{
    CaptureScreen, CopyCleanImage, EscapeAction, OpenFile, PasteImage, Quit, Redo, SavePng,
    TogglePreview, ToggleSplit, Undo,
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

/// App-lifetime state shared across the menu bar tray, global hotkey, headless Auto-Watch,
/// Dock reopen handler, and any open [`KakusuWorkspace`] window.
pub(crate) struct KakusuRuntime {
    pub(crate) desktop: Rc<DesktopBridge>,
    pub(crate) engine: OcrEngineHandle,
    pub(crate) active_window: Option<WindowHandle<KakusuWorkspace>>,
    pub(crate) last_watch_seen_hash: Option<u64>,
    pub(crate) last_watch_written_hash: Option<u64>,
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
        file = ?args.file,
        "starting Kakusu desktop app"
    );

    let initial_action = if let Some(path) = args.file {
        LaunchAction::OpenFile(path)
    } else if args.paste {
        LaunchAction::Paste
    } else {
        LaunchAction::None
    };

    let app = application();
    app.on_reopen(|cx: &mut App| {
        open_or_focus_window(LaunchAction::None, cx);
    });

    app.run(move |cx: &mut App| {
        // Initialize system tray, runtime Dock icon, and global hotkey on the main thread.
        let desktop = Rc::new(DesktopBridge::init());
        let engine = OcrEngineHandle::default();
        let initial_config = AppConfig::load();
        desktop.set_resting_icon(initial_config.auto_watch);

        // Warm the neural OCR engine once off the UI thread so window opens feel instant.
        let warm_engine = engine.clone();
        cx.background_executor()
            .spawn(async move {
                warm_engine.warm();
            })
            .detach();

        cx.set_global(KakusuRuntime {
            desktop,
            engine,
            active_window: None,
            last_watch_seen_hash: None,
            last_watch_written_hash: None,
            headless_scanning: false,
        });

        cx.set_menus(vec![
            Menu::new("Kakusu").items(vec![MenuItem::action("Quit Kakusu", Quit)]),
            Menu::new("File").items(vec![
                MenuItem::action("Open Image…", OpenFile),
                MenuItem::action("Capture Screen", CaptureScreen),
                MenuItem::separator(),
                MenuItem::action("Save Clean PNG…", SavePng),
            ]),
            Menu::new("Edit").items(vec![
                MenuItem::action("Undo", Undo),
                MenuItem::action("Redo", Redo),
                MenuItem::separator(),
                MenuItem::action("Paste Screenshot", PasteImage),
                MenuItem::action("Copy Clean Image", CopyCleanImage),
            ]),
            Menu::new("View").items(vec![
                MenuItem::action("Toggle Split View", ToggleSplit),
                MenuItem::action("Toggle Original / Redacted", TogglePreview),
            ]),
        ]);

        cx.bind_keys([
            KeyBinding::new("cmd-v", PasteImage, None),
            KeyBinding::new("ctrl-v", PasteImage, None),
            KeyBinding::new("enter", CopyCleanImage, None),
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
            KeyBinding::new("cmd-shift-6", CaptureScreen, None),
            KeyBinding::new("ctrl-shift-6", CaptureScreen, None),
            KeyBinding::new("escape", EscapeAction, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        // Closing the window frees GPU textures while keeping Kakusu resident in menu bar / Dock.
        cx.on_window_closed(|cx, closed_id| {
            let runtime = cx.global_mut::<KakusuRuntime>();
            if runtime
                .active_window
                .is_some_and(|handle| handle.window_id() == closed_id)
            {
                runtime.active_window = None;
            }
        })
        .detach();

        spawn_desktop_event_loop(cx);
        spawn_headless_auto_watch_loop(cx);
        open_or_focus_window(initial_action, cx);
    });
}

/// Focuses the existing Kakusu window if open, or opens a fresh window reusing the warm OCR engine.
fn open_or_focus_window(action: LaunchAction, cx: &mut App) {
    if let Some(handle) = cx.global::<KakusuRuntime>().active_window {
        let updated = handle.update(cx, |view, window, cx| {
            cx.activate(true);
            window.activate_window();
            if matches!(action, LaunchAction::CaptureScreen) {
                view.handle_capture_screen(window, cx);
            }
        });
        if updated.is_ok() {
            return;
        }
        cx.global_mut::<KakusuRuntime>().active_window = None;
    }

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
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            cx.update(|cx| {
                let events = cx.global::<KakusuRuntime>().desktop.poll_events();
                for ev in events {
                    handle_desktop_event(ev, cx);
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
            open_or_focus_window(LaunchAction::CaptureScreen, cx);
        }
        DesktopEvent::ToggleAutoWatch => {
            if let Some(handle) = cx.global::<KakusuRuntime>().active_window {
                let _ = handle.update(cx, |view, window, cx| {
                    view.handle_toggle_auto_watch(window, cx);
                });
            } else {
                let mut cfg = AppConfig::load();
                cfg.auto_watch = !cfg.auto_watch;
                cfg.save();
                let watched = cfg.auto_watch;
                let fp = watched
                    .then(|| clipboard::read_image(cx).ok())
                    .flatten()
                    .map(|rgb| clipboard::image_fingerprint(&rgb));
                let runtime = cx.global_mut::<KakusuRuntime>();
                if let Some(hash) = fp {
                    runtime.last_watch_seen_hash = Some(hash);
                }
                if !runtime.headless_scanning {
                    runtime.desktop.set_resting_icon(watched);
                }
            }
        }
        DesktopEvent::Quit => cx.quit(),
    }
}

/// Runs Auto-Watch silently in the menu bar whenever the user has closed the main window.
fn spawn_headless_auto_watch_loop(cx: &App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(750))
                .await;
            cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if runtime.active_window.is_some() || runtime.headless_scanning {
                    return;
                }
                let cfg = AppConfig::load();
                if !cfg.auto_watch {
                    return;
                }
                let Ok(rgb) = clipboard::read_image(cx) else {
                    return;
                };
                let fp = clipboard::image_fingerprint(&rgb);
                if runtime.last_watch_seen_hash == Some(fp)
                    || runtime.last_watch_written_hash == Some(fp)
                {
                    return;
                }

                let engine = runtime.engine.clone();
                let runtime = cx.global_mut::<KakusuRuntime>();
                runtime.last_watch_seen_hash = Some(fp);
                runtime.headless_scanning = true;

                run_headless_auto_clean(rgb, cfg, engine, cx);
            });
        }
    })
    .detach();
}

fn run_headless_auto_clean(
    rgb: image::RgbImage,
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
                .timer(Duration::from_millis(65))
                .await;
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let style = cfg.style;
        let outcome = cx
            .background_executor()
            .spawn(async move {
                let scan = engine.scan(
                    &rgb,
                    cfg.preset,
                    &cfg.regions,
                    &cfg.custom_rules,
                    &cfg.allowlist,
                    cfg.padding_px,
                )?;
                if scan.detections.is_empty() {
                    return Ok::<_, anyhow::Error>(None);
                }
                let (clean_rgb, clean_png) = render_redacted_output(&rgb, &scan.detections, style)?;
                Ok(Some((clean_rgb, clean_png)))
            })
            .await;

        let mut play_success = false;
        cx.update(|cx| {
            cx.global_mut::<KakusuRuntime>().headless_scanning = false;
            if let Ok(Some((clean_rgb, clean_png))) = outcome {
                let fp = clipboard::image_fingerprint(&clean_rgb);
                cx.global_mut::<KakusuRuntime>().last_watch_written_hash = Some(fp);
                if clipboard::write_image(cx, &clean_rgb, &clean_png).is_ok() {
                    play_success = true;
                }
            }
            if !play_success {
                let watching = AppConfig::load().auto_watch;
                cx.global::<KakusuRuntime>()
                    .desktop
                    .set_resting_icon(watching);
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
                    .timer(Duration::from_millis(48))
                    .await;
            }
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            cx.update(|cx| {
                let runtime = cx.global::<KakusuRuntime>();
                if !runtime.headless_scanning {
                    let watching = AppConfig::load().auto_watch;
                    runtime.desktop.set_resting_icon(watching);
                }
            });
        }
    })
    .detach();
}
