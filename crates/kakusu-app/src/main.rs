//! **Kakusu** (隠す) desktop application powered by GPUI 0.3.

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

use clap::Parser;
use gpui::{
    App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_platform::application;

use crate::desktop::DesktopBridge;
use crate::workspace::KakusuWorkspace;
use crate::workspace::app_actions::{
    CaptureScreen, CopyCleanImage, EscapeAction, OpenFile, PasteImage, Quit, Redo, SavePng,
    TogglePreview, ToggleSplit, Undo,
};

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

    application().run(move |cx: &mut App| {
        // Initialize system tray + global hotkey on the main thread after platform init.
        let desktop = Rc::new(DesktopBridge::init());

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
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1100.0), px(730.0)), cx);
        let auto_paste = args.paste;
        let initial_file = args.file.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Kakusu — 隠す".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    KakusuWorkspace::new(
                        focus_handle,
                        desktop,
                        auto_paste,
                        initial_file,
                        window,
                        cx,
                    )
                })
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
