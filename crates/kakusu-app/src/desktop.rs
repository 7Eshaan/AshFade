//! System tray icon (`tray-icon` with pure-Rust `ksni` on Linux) and global hotkey
//! (`global-hotkey`) isolated from GPUI's rendering code.
//!
//! Initialization must run on the main thread (after `gpui_platform::application().run(...)`
//! starts the platform event loop). Failures on headless/restricted environments degrade
//! gracefully without breaking the desktop app.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// High-level events dispatched from the system tray or global hotkey into the GPUI app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopEvent {
    /// Bring the Kakusu window to the foreground.
    ShowWindow,
    /// Capture the primary screen and scan it.
    CaptureScreen,
    /// Toggle opt-in Auto-Watch clipboard mode.
    ToggleAutoWatch,
    /// Quit Kakusu cleanly.
    Quit,
}

/// Owns the OS tray icon handle and global hotkey registration for the lifetime of the app.
pub(crate) struct DesktopBridge {
    tray: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    capture_hotkey_id: Option<u32>,
    menu_show_id: MenuId,
    menu_capture_id: MenuId,
    menu_autowatch_id: MenuId,
    menu_quit_id: MenuId,
    default_icon: Option<Icon>,
    check_icon: Option<Icon>,
    flashed: Arc<AtomicBool>,
}

impl DesktopBridge {
    /// Attempts to initialize the system tray and global capture hotkey (`Cmd/Ctrl+Shift+6`).
    pub(crate) fn init() -> Self {
        let menu = Menu::new();
        let show_item = MenuItem::new("Show Kakusu", true, None);
        let capture_item = MenuItem::new(
            if cfg!(target_os = "macos") {
                "Capture Screen (⌘⇧6)"
            } else {
                "Capture Screen (Ctrl+Shift+6)"
            },
            true,
            None,
        );
        let autowatch_item = MenuItem::new("Toggle Auto-Watch Clipboard", true, None);
        let quit_item = MenuItem::new("Quit Kakusu", true, None);

        let menu_show_id = show_item.id().clone();
        let menu_capture_id = capture_item.id().clone();
        let menu_autowatch_id = autowatch_item.id().clone();
        let menu_quit_id = quit_item.id().clone();

        let _ = menu.append(&show_item);
        let _ = menu.append(&capture_item);
        let _ = menu.append(&autowatch_item);
        let _ = menu.append(&quit_item);

        let default_icon = build_tray_icon(false).ok();
        let check_icon = build_tray_icon(true).ok();

        let tray = default_icon.as_ref().and_then(|icon| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Kakusu (隠す) — Offline Screenshot Redactor")
                .with_icon(icon.clone())
                .build()
                .map_err(|err| tracing::warn!(?err, "system tray unavailable"))
                .ok()
        });

        let (hotkey_manager, capture_hotkey_id) = register_capture_hotkey();

        Self {
            tray,
            _hotkey_manager: hotkey_manager,
            capture_hotkey_id,
            menu_show_id,
            menu_capture_id,
            menu_autowatch_id,
            menu_quit_id,
            default_icon,
            check_icon,
            flashed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Drains any pending tray menu, tray click, or global hotkey events non-blockingly.
    pub(crate) fn poll_events(&self) -> Vec<DesktopEvent> {
        let mut events = Vec::new();

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == self.menu_show_id {
                events.push(DesktopEvent::ShowWindow);
            } else if ev.id == self.menu_capture_id {
                events.push(DesktopEvent::CaptureScreen);
            } else if ev.id == self.menu_autowatch_id {
                events.push(DesktopEvent::ToggleAutoWatch);
            } else if ev.id == self.menu_quit_id {
                events.push(DesktopEvent::Quit);
            }
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if matches!(ev, TrayIconEvent::DoubleClick { .. }) {
                events.push(DesktopEvent::ShowWindow);
            }
        }

        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if ev.state == HotKeyState::Pressed && Some(ev.id) == self.capture_hotkey_id {
                events.push(DesktopEvent::CaptureScreen);
            }
        }

        events
    }

    /// Switches the tray icon to the emerald ✓ cleaned badge (or restores the default badge).
    pub(crate) fn set_check_badge(&self, active: bool) {
        if let Some(tray) = self.tray.as_ref() {
            let icon = if active {
                self.check_icon.as_ref()
            } else {
                self.default_icon.as_ref()
            };
            if let Some(icon) = icon {
                let _ = tray.set_icon(Some(icon.clone()));
                self.flashed.store(active, Ordering::Relaxed);
            }
        }
    }

    /// Human-readable label for the registered global capture hotkey.
    pub(crate) const fn capture_hotkey_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘⇧6"
        } else {
            "Ctrl+Shift+6"
        }
    }
}

fn register_capture_hotkey() -> (Option<GlobalHotKeyManager>, Option<u32>) {
    let Ok(manager) = GlobalHotKeyManager::new() else {
        tracing::warn!("global hotkey manager unavailable in this session");
        return (None, None);
    };

    #[cfg(target_os = "macos")]
    let mods = Modifiers::META | Modifiers::SHIFT;
    #[cfg(not(target_os = "macos"))]
    let mods = Modifiers::CONTROL | Modifiers::SHIFT;

    let hotkey = HotKey::new(Some(mods), Code::Digit6);
    let id = hotkey.id();
    match manager.register(hotkey) {
        Ok(()) => {
            tracing::info!(
                hotkey = DesktopBridge::capture_hotkey_label(),
                "registered global screen-capture hotkey"
            );
            (Some(manager), Some(id))
        }
        Err(err) => {
            tracing::warn!(?err, "failed to register global capture hotkey");
            (Some(manager), None)
        }
    }
}

/// Synthesizes a crisp 32×32 RGBA tray icon programmatically (no external icon assets).
/// When `checked` is true, draws an emerald ✓ badge indicating Auto-Watch cleaned a screenshot.
fn build_tray_icon(checked: bool) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            // Rounded square badge from 3..29.
            let in_box = (3..29).contains(&x) && (3..29).contains(&y);
            let corner = !(6..=25).contains(&x) && !(6..=25).contains(&y);
            if !in_box || corner {
                continue;
            }

            let is_border = x == 3 || x == 28 || y == 3 || y == 28;
            let color = if checked {
                if is_border {
                    [16, 185, 129, 255]
                } else {
                    [6, 78, 59, 255]
                }
            } else if is_border {
                [56, 189, 248, 255]
            } else {
                [20, 24, 32, 255]
            };

            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }

    if checked {
        // Draw crisp white checkmark inside the emerald badge.
        for step in 0..6 {
            put_thick_px(&mut rgba, SIZE, 9 + step, 16 + step, [236, 253, 245, 255]);
        }
        for step in 0..10 {
            put_thick_px(&mut rgba, SIZE, 14 + step, 21 - step, [236, 253, 245, 255]);
        }
    } else {
        // Draw minimal horizontal "redaction bar" motif inside the dark badge.
        for y in 12..20 {
            for x in 8..24 {
                let idx = (y * SIZE + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&[56, 189, 248, 255]);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

fn put_thick_px(rgba: &mut [u8], size: usize, cx: usize, cy: usize, color: [u8; 4]) {
    for dy in 0..2 {
        for dx in 0..2 {
            let x = cx + dx;
            let y = cy + dy;
            if x < size && y < size {
                let idx = (y * size + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        }
    }
}
