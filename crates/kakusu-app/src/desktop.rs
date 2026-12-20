//! System tray icon (`tray-icon` with pure-Rust `ksni` on Linux) with Retina-sharp
//! multi-frame menu bar animations (idle shutter, Auto-Watch armed dot, scanning laser sweep,
//! and jade checkmark draw-in) plus global hotkey (`global-hotkey`).
//!
//! Initialization must run on the main thread (after `gpui_platform::application().run(...)`
//! starts the platform event loop). Failures on headless/restricted environments degrade
//! gracefully without breaking the desktop app.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Number of smooth frames in the continuous menu bar scanning sweep animation.
pub(crate) const TRAY_SCAN_FRAMES: usize = 14;

/// Number of smooth frames in the menu bar checkmark draw-in animation.
pub(crate) const TRAY_SUCCESS_FRAMES: usize = 8;

/// High-level events dispatched from the system tray or global hotkey into the GPUI app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopEvent {
    /// Bring the Kakusu window to the foreground.
    ShowWindow,
    /// Capture the primary screen and scan it.
    CaptureScreen,
    /// Toggle opt-in Auto-Watch clipboard mode.
    ToggleAutoWatch,
    #[cfg(target_os = "macos")]
    Live(crate::live::Action),
    /// Quit Kakusu cleanly.
    Quit,
}

/// Owns the OS tray icon handle, pre-rendered Retina animation frames, and global hotkey manager.
pub(crate) struct DesktopBridge {
    tray: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    capture_hotkey_id: Option<u32>,
    #[cfg(target_os = "macos")]
    live: Vec<(MenuId, Option<u32>, crate::live::Action)>,
    menu_show_id: MenuId,
    menu_capture_id: MenuId,
    menu_autowatch_id: MenuId,
    menu_quit_id: MenuId,
    autowatch_item: CheckMenuItem,
    idle_icon: Option<Icon>,
    watching_icon: Option<Icon>,
    scan_frames: Vec<Icon>,
    success_frames: Vec<Icon>,
}

impl DesktopBridge {
    /// Attempts to initialize the system tray and global capture hotkey (`Cmd/Ctrl+Shift+6`).
    pub(crate) fn init(initial_auto_watch: bool) -> Self {
        let menu = Menu::new();
        let show_item = MenuItem::new("Open Kakusu", true, None);
        let capture_item = MenuItem::new(
            if cfg!(target_os = "macos") {
                "Capture Screen (⌘⇧6)"
            } else {
                "Capture Screen (Ctrl+Shift+6)"
            },
            true,
            None,
        );
        let autowatch_item =
            CheckMenuItem::new("Auto-Watch Clipboard", true, initial_auto_watch, None);
        let quit_item = MenuItem::new("Quit Kakusu", true, None);

        let menu_show_id = show_item.id().clone();
        let menu_capture_id = capture_item.id().clone();
        let menu_autowatch_id = autowatch_item.id().clone();
        let menu_quit_id = quit_item.id().clone();

        let _ = menu.append(&show_item);
        let _ = menu.append(&capture_item);
        let _ = menu.append(&autowatch_item);
        let (hotkey_manager, capture_hotkey_id) = register_capture_hotkey();
        #[cfg(target_os = "macos")]
        let live = {
            use crate::live::Action;
            [
                ("Live Shield…", None, Action::Show),
                (
                    "Start / Stop Shield",
                    Some((Code::Digit7, "⌘⇧7")),
                    Action::Toggle,
                ),
                (
                    "Emergency Blackout",
                    Some((Code::Digit8, "⌘⇧8")),
                    Action::Blackout,
                ),
                (
                    "Protected Preview",
                    Some((Code::Digit9, "⌘⇧9")),
                    Action::Preview,
                ),
            ]
            .into_iter()
            .map(|(title, key, action)| {
                let mut label = title.to_string();
                let id = key.and_then(|(code, hint)| {
                    let hotkey = HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), code);
                    hotkey_manager.as_ref()?.register(hotkey).ok()?;
                    label = format!("{title} ({hint})");
                    Some(hotkey.id())
                });
                let item = MenuItem::new(label, true, None);
                let _ = menu.append(&item);
                (item.id().clone(), id, action)
            })
            .collect()
        };
        let _ = menu.append(&quit_item);

        // Pre-render all Retina 44x44 menu bar frames once at startup for zero-allocation swaps.
        let idle_icon = build_shutter_icon(false, None).ok();
        let watching_icon = build_shutter_icon(true, None).ok();
        let scan_frames: Vec<Icon> = (0..TRAY_SCAN_FRAMES)
            .filter_map(|idx| {
                let t = idx as f32 / TRAY_SCAN_FRAMES as f32;
                build_shutter_icon(false, Some(t)).ok()
            })
            .collect();
        let success_frames: Vec<Icon> = (0..TRAY_SUCCESS_FRAMES)
            .filter_map(|idx| {
                let t = (idx + 1) as f32 / TRAY_SUCCESS_FRAMES as f32;
                build_success_seal_icon(t).ok()
            })
            .collect();

        let tray = idle_icon.as_ref().and_then(|icon| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Kakusu — Offline Screenshot Redactor")
                .with_icon(icon.clone())
                .build()
                .map_err(|err| tracing::warn!(?err, "system tray unavailable"))
                .ok()
        });

        #[cfg(target_os = "macos")]
        set_macos_dock_icon();

        Self {
            #[cfg(target_os = "macos")]
            live,
            tray,
            _hotkey_manager: hotkey_manager,
            capture_hotkey_id,
            menu_show_id,
            menu_capture_id,
            menu_autowatch_id,
            menu_quit_id,
            autowatch_item,
            idle_icon,
            watching_icon,
            scan_frames,
            success_frames,
        }
    }

    /// Drains any pending tray menu, tray click, or global hotkey events non-blockingly.
    pub(crate) fn poll_events(&self) -> Vec<DesktopEvent> {
        let mut events = Vec::new();

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            #[cfg(target_os = "macos")]
            if let Some((_, _, action)) = self.live.iter().find(|(id, _, _)| ev.id == *id) {
                events.push(DesktopEvent::Live(*action));
            }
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
            #[cfg(target_os = "macos")]
            if ev.state == HotKeyState::Pressed
                && let Some((_, _, action)) = self.live.iter().find(|(_, id, _)| *id == Some(ev.id))
            {
                events.push(DesktopEvent::Live(*action));
            }
            if ev.state == HotKeyState::Pressed && Some(ev.id) == self.capture_hotkey_id {
                events.push(DesktopEvent::CaptureScreen);
            }
        }

        #[cfg(target_os = "macos")]
        prioritize_blackout(&mut events);
        events
    }

    /// Sets the tray icon to its resting state (plain idle or Auto-Watch jade-armed badge)
    /// and keeps the tray menu checkmark synchronized.
    pub(crate) fn set_resting_icon(&self, watching: bool) {
        self.autowatch_item.set_checked(watching);
        if let Some(tray) = self.tray.as_ref() {
            let icon = if watching {
                self.watching_icon.as_ref()
            } else {
                self.idle_icon.as_ref()
            };
            if let Some(icon) = icon {
                let _ = tray.set_icon(Some(icon.clone()));
            }
        }
    }

    /// Synchronizes the Auto-Watch menu item checkmark even while a scan animation is playing.
    pub(crate) fn set_auto_watch_checked(&self, watching: bool) {
        self.autowatch_item.set_checked(watching);
    }

    /// Displays frame `frame % TRAY_SCAN_FRAMES` of the vermilion laser-sweep menu bar animation.
    pub(crate) fn set_scan_frame(&self, frame: usize) {
        if let Some(tray) = self.tray.as_ref()
            && !self.scan_frames.is_empty()
        {
            let icon = &self.scan_frames[frame % self.scan_frames.len()];
            let _ = tray.set_icon(Some(icon.clone()));
        }
    }

    /// Displays frame `frame.min(TRAY_SUCCESS_FRAMES - 1)` of the jade checkmark draw-in seal.
    pub(crate) fn set_success_frame(&self, frame: usize) {
        if let Some(tray) = self.tray.as_ref()
            && !self.success_frames.is_empty()
        {
            let idx = frame.min(self.success_frames.len() - 1);
            let _ = tray.set_icon(Some(self.success_frames[idx].clone()));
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

/// Anti-aliased signed distance to a centered rounded rectangle.
fn sd_rounded_box(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
) -> f32 {
    let qx = (px - cx).abs() - (half_w - radius);
    let qy = (py - cy).abs() - (half_h - radius);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - radius
}

/// Anti-aliased distance from point `(px, py)` to line segment `(ax, ay) -> (bx, by)`.
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

fn blend_pixel(rgba: &mut [u8], size: usize, x: usize, y: usize, color: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.001 || x >= size || y >= size {
        return;
    }
    let idx = (y * size + x) * 4;
    let dst_a = f32::from(rgba[idx + 3]) / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.001 {
        return;
    }
    for c in 0..3 {
        let src_c = f32::from(color[c]) / 255.0;
        let dst_c = f32::from(rgba[idx + c]) / 255.0;
        let out_c = (src_c * a + dst_c * dst_a * (1.0 - a)) / out_a;
        rgba[idx + c] = (out_c * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// Evaluates the signed distance fields for the unified Kakusu "Viewfinder Seal" mark
/// mapped into a square tile centered at `(center, center)` with visual scale `unit`
/// (where `unit = tile_width / 24.0`, matching `icons::paths::LOGO_FRAME` & `LOGO_SEAL`).
///
/// Returns `(frame_sdf, seal_sdf)`:
/// - `frame_sdf`: four crisp symmetric viewfinder corner brackets (`┌ ┐ └ ┘`)
/// - `seal_sdf`: centered Hanko Vermilion rounded redaction bar
fn sd_viewfinder_seal(fx: f32, fy: f32, center: f32, unit: f32) -> (f32, f32) {
    // Fold into the first quadrant by symmetry around (0, 0) for exact 4-corner brackets.
    let qx = (fx - center).abs() / unit;
    let qy = (fy - center).abs() / unit;

    // Rounded viewfinder perimeter ring (half-size 7.9, corner radius 1.6, stroke half-width 0.96)
    let ring = sd_rounded_box(qx, qy, 0.0, 0.0, 7.9, 7.9, 1.6).abs() - 0.96;
    // Open the middle of each side (keep only corners where qx >= 3.5 OR qy >= 3.5)
    let cutout = 3.5 - qx.min(qy);
    let corner_ring = ring.max(cutout);

    // Clean rounded end-caps at the bracket tips (3.5, 7.9) and (7.9, 3.5)
    let cap_h = ((qx - 3.5).powi(2) + (qy - 7.9).powi(2)).sqrt() - 0.96;
    let cap_v = ((qx - 7.9).powi(2) + (qy - 3.5).powi(2)).sqrt() - 0.96;
    let frame_d = corner_ring.min(cap_h).min(cap_v) * unit;

    // Centered Hanko Vermilion redaction bar (width 12.4, height 4.3, rx 1.45)
    let seal_d = sd_rounded_box(qx, qy, 0.0, 0.0, 6.2, 2.15, 1.45) * unit;

    (frame_d, seal_d)
}

fn blend_watching_dot(rgba: &mut [u8], size: usize, x: usize, y: usize, fx: f32, fy: f32) {
    let dot_dist = ((fx - 34.5).powi(2) + (fy - 9.5).powi(2)).sqrt();
    let halo_cov = (6.4 - dot_dist).clamp(0.0, 1.0);
    if halo_cov > 0.0 {
        blend_pixel(rgba, size, x, y, [18, 18, 16], halo_cov);
    }
    let dot_cov = (4.4 - dot_dist).clamp(0.0, 1.0);
    if dot_cov > 0.0 {
        blend_pixel(rgba, size, x, y, [46, 158, 107], dot_cov);
        let spec_dist = ((fx - 33.4).powi(2) + (fy - 8.4).powi(2)).sqrt();
        let spec_cov = (1.8 - spec_dist).clamp(0.0, 1.0);
        blend_pixel(rgba, size, x, y, [142, 238, 190], dot_cov * spec_cov * 0.55);
    }
}

/// Synthesizes a Retina 44×44 anti-aliased Kakusu "Viewfinder Seal" mark for the system tray / menu bar.
/// - `watching`: adds a crisp jade armed beacon dot at top-right.
/// - `scan_t`: when `Some(0.0..1.0)`, plays a continuous loop vermilion scan beam inside the viewfinder.
fn build_shutter_icon(watching: bool, scan_t: Option<f32>) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: usize = 44;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32) * 0.5;
    let unit = 32.0_f32 / 24.0;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Outer warm obsidian squircle seal with top-edge specular rim
            let outer_d = sd_rounded_box(fx, fy, center, center, 17.5, 17.5, 6.2);
            let outer_cov = (0.7 - outer_d).clamp(0.0, 1.0);
            if outer_cov > 0.0 {
                let v = ((fy - 4.5) / 35.0).clamp(0.0, 1.0);
                let bg_r = (30.0 - v * 10.0).round() as u8;
                let bg_g = (29.0 - v * 10.0).round() as u8;
                let bg_b = (26.0 - v * 9.0).round() as u8;
                blend_pixel(&mut rgba, SIZE, x, y, [bg_r, bg_g, bg_b], outer_cov);

                let rim_cov = (1.5 - outer_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = 0.24 + 0.50 * (1.0 - v).powf(1.5);
                blend_pixel(
                    &mut rgba,
                    SIZE,
                    x,
                    y,
                    [110, 106, 98],
                    outer_cov * rim_cov * rim_alpha,
                );
            }

            // Unified Viewfinder Seal mark inside the aperture
            let (frame_d, seal_d) = sd_viewfinder_seal(fx, fy, center, unit);
            let frame_cov = (0.65 - frame_d).clamp(0.0, 1.0);
            if frame_cov > 0.0 {
                let frame_alpha = if scan_t.is_some() { 0.78 } else { 0.96 };
                blend_pixel(
                    &mut rgba,
                    SIZE,
                    x,
                    y,
                    [243, 241, 236],
                    frame_cov * frame_alpha,
                );
            }

            if let Some(t) = scan_t {
                // Subtle pulsing redaction seal beneath the continuous loop laser sweep
                let seal_cov = (0.65 - seal_d).clamp(0.0, 1.0);
                if seal_cov > 0.0 {
                    let pulse = 0.28 + 0.16 * (t * std::f32::consts::TAU).sin();
                    blend_pixel(&mut rgba, SIZE, x, y, [229, 72, 43], seal_cov * pulse);
                }

                // Seamless ping-pong laser sweep inside the viewfinder brackets
                let eased = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
                let beam_y = 11.0 + eased * 22.0;
                let dist_beam = (fy - beam_y).abs();
                if outer_cov > 0.0 && (9.0..=35.0).contains(&fx) && dist_beam < 6.5 {
                    let glow = (1.0 - dist_beam / 6.5).powi(2);
                    blend_pixel(
                        &mut rgba,
                        SIZE,
                        x,
                        y,
                        [229, 72, 43],
                        glow * 0.52 * outer_cov,
                    );
                }
                let beam_d = sd_rounded_box(fx, fy, center, beam_y, 12.0, 1.4, 1.0);
                let beam_cov = (0.7 - beam_d).clamp(0.0, 1.0);
                blend_pixel(&mut rgba, SIZE, x, y, [252, 118, 88], beam_cov);
            } else {
                // Soft ambient vermilion bloom around the redaction seal
                if outer_cov > 0.0 && seal_d > 0.0 && seal_d < 4.8 {
                    let bloom = (1.0 - seal_d / 4.8).powi(2);
                    blend_pixel(
                        &mut rgba,
                        SIZE,
                        x,
                        y,
                        [229, 72, 43],
                        bloom * 0.24 * outer_cov,
                    );
                }
                let seal_cov = (0.65 - seal_d).clamp(0.0, 1.0);
                if seal_cov > 0.0 {
                    blend_pixel(&mut rgba, SIZE, x, y, [238, 78, 48], seal_cov);
                }
            }

            if watching {
                blend_watching_dot(&mut rgba, SIZE, x, y, fx, fy);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

/// Synthesizes a Retina 44×44 jade seal with a progressively drawn checkmark (`progress` in `0.0..=1.0`).
fn build_success_seal_icon(progress: f32) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: usize = 44;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32) * 0.5;
    let p = progress.clamp(0.0, 1.0);

    // Checkmark geometry: (13, 22.5) -> (19.5, 29.0) -> (31.5, 15.5)
    let seg1_t = (p / 0.42).clamp(0.0, 1.0);
    let seg2_t = ((p - 0.38) / 0.62).clamp(0.0, 1.0);

    let p0 = (13.0_f32, 22.5_f32);
    let p1 = (19.5_f32, 29.0_f32);
    let p2 = (31.5_f32, 15.5_f32);

    let seg1_end = (p0.0 + (p1.0 - p0.0) * seg1_t, p0.1 + (p1.1 - p0.1) * seg1_t);
    let seg2_end = (p1.0 + (p2.0 - p1.0) * seg2_t, p1.1 + (p2.1 - p1.1) * seg2_t);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let outer_d = sd_rounded_box(fx, fy, center, center, 17.5, 17.5, 5.5);
            let outer_cov = (0.7 - outer_d).clamp(0.0, 1.0);
            if outer_cov > 0.0 {
                blend_pixel(&mut rgba, SIZE, x, y, [22, 114, 74], outer_cov);
                let rim_cov = (1.6 - outer_d.abs()).clamp(0.0, 1.0);
                blend_pixel(
                    &mut rgba,
                    SIZE,
                    x,
                    y,
                    [78, 204, 146],
                    outer_cov * rim_cov * 0.7,
                );
            }

            let mut d_check = f32::INFINITY;
            if seg1_t > 0.0 {
                d_check = d_check.min(sd_segment(fx, fy, p0.0, p0.1, seg1_end.0, seg1_end.1));
            }
            if seg2_t > 0.0 {
                d_check = d_check.min(sd_segment(fx, fy, p1.0, p1.1, seg2_end.0, seg2_end.1));
            }
            let check_cov = (2.25 - d_check).clamp(0.0, 1.0);
            blend_pixel(&mut rgba, SIZE, x, y, [246, 252, 249], check_cov);
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

/// Synthesizes an anti-aliased macOS Dock squircle icon (`size` × `size` RGBA8)
/// featuring the warm obsidian Kakusu tile and signature vermilion redaction bar.
#[cfg(target_os = "macos")]
fn render_dock_icon_png(size: usize) -> Option<Vec<u8>> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    let mut rgba = vec![0u8; size * size * 4];
    let s = size as f32;
    let center = s * 0.5;
    let half = s * 0.41;
    let radius = s * 0.19;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Soft drop shadow beneath the icon tile (filled smoothly behind the squircle)
            let shadow_d = sd_rounded_box(fx, fy - s * 0.016, center, center, half, half, radius);
            if shadow_d < s * 0.055 {
                let falloff = (1.0 - shadow_d.max(0.0) / (s * 0.055)).powi(2);
                blend_pixel(&mut rgba, size, x, y, [0, 0, 0], falloff * 0.32);
            }

            // Warm obsidian icon body with subtle top-to-bottom depth gradient
            let body_d = sd_rounded_box(fx, fy, center, center, half, half, radius);
            let body_cov = (0.75 - body_d).clamp(0.0, 1.0);
            if body_cov > 0.0 {
                let v = ((fy - (center - half)) / (half * 2.0)).clamp(0.0, 1.0);
                let base_r = (32.0 - v * 12.0).round() as u8;
                let base_g = (31.0 - v * 12.0).round() as u8;
                let base_b = (28.0 - v * 11.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [base_r, base_g, base_b], body_cov);

                // Smooth continuous architectural top-edge specular rim (no vertical step seam)
                let rim_cov = (s * 0.011 - body_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = 0.16 + 0.42 * (1.0 - v).powf(1.6);
                blend_pixel(
                    &mut rgba,
                    size,
                    x,
                    y,
                    [112, 108, 100],
                    body_cov * rim_cov * rim_alpha,
                );
            }

            // Unified "Viewfinder Seal" architectural mark inside the Dock squircle
            let unit = (half * 1.56) / 24.0;
            let (frame_d, seal_d) = sd_viewfinder_seal(fx, fy, center, unit);

            // Subtle warm vermilion ambient bounce behind the redaction seal
            if body_cov > 0.0 && seal_d > 0.0 && seal_d < s * 0.14 {
                let glow = (1.0 - seal_d / (s * 0.14)).powi(2);
                blend_pixel(&mut rgba, size, x, y, [229, 72, 43], glow * 0.18 * body_cov);
            }

            let frame_cov = (0.75 - frame_d).clamp(0.0, 1.0);
            if frame_cov > 0.0 {
                let lv = ((fy - (center - half * 0.6)) / (half * 1.2)).clamp(0.0, 1.0);
                let r = (246.0 - lv * 10.0).round() as u8;
                let g = (244.0 - lv * 10.0).round() as u8;
                let b = (239.0 - lv * 12.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [r, g, b], frame_cov);
            }

            let seal_cov = (0.75 - seal_d).clamp(0.0, 1.0);
            if seal_cov > 0.0 {
                let sv = ((fy - (center - unit * 2.15)) / (unit * 4.3)).clamp(0.0, 1.0);
                let r = (246.0 - sv * 24.0).round() as u8;
                let g = (94.0 - sv * 26.0).round() as u8;
                let b = (60.0 - sv * 18.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [r, g, b], seal_cov);
                // Smooth top-edge specular sheen fading gently into the vermilion surface
                let sheen = (1.0 - sv / 0.38).clamp(0.0, 1.0).powi(2);
                if sheen > 0.001 {
                    blend_pixel(
                        &mut rgba,
                        size,
                        x,
                        y,
                        [255, 224, 212],
                        seal_cov * sheen * 0.24,
                    );
                }
            }
        }
    }

    let mut png = Vec::new();
    let encoder = PngEncoder::new(&mut png);
    encoder
        .write_image(&rgba, size as u32, size as u32, ExtendedColorType::Rgba8)
        .ok()?;
    Some(png)
}

/// Applies the custom Kakusu icon to the macOS Dock & Cmd+Tab switcher at runtime
/// (so even bare `cargo run -p kakusu-app` launches show the custom icon instead of `exec`).
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn set_macos_dock_icon() {
    use objc2::AnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{MainThreadMarker, NSData};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(png_bytes) = render_dock_icon_png(256) else {
        return;
    };
    let data = NSData::with_bytes(&png_bytes);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: Called on the main thread (verified by `MainThreadMarker`) with a valid `NSImage`.
    unsafe {
        app.setApplicationIconImage(Some(&image));
    }
}

#[cfg(target_os = "macos")]
fn prioritize_blackout(events: &mut Vec<DesktopEvent>) {
    use crate::live::Action;
    if events.contains(&DesktopEvent::Live(Action::Blackout)) {
        events.retain(|e| !matches!(e, DesktopEvent::Live(Action::Toggle | Action::Blackout)));
        events.insert(0, DesktopEvent::Live(Action::Blackout));
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn blackout_dominates_both_event_orders() {
    use crate::live::Action::{Blackout, Toggle};
    use DesktopEvent::{Live, ShowWindow};
    for mut events in [
        vec![Live(Toggle), ShowWindow, Live(Blackout)],
        vec![ShowWindow, Live(Blackout), Live(Toggle)],
    ] {
        prioritize_blackout(&mut events);
        assert_eq!(events, vec![Live(Blackout), ShowWindow]);
    }
}
