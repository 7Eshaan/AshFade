//! System tray icon (`tray-icon` with pure-Rust `ksni` on Linux) with Retina-sharp
//! multi-frame menu bar animations (idle shutter, Auto-Watch armed dot, scanning laser sweep,
//! and jade checkmark draw-in) plus global hotkey (`global-hotkey`).
//!
//! Initialization must run on the main thread (after `gpui_platform::application().run(...)`
//! starts the platform event loop). Failures on headless/restricted environments degrade
//! gracefully without breaking the desktop app.

use std::sync::Arc;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Number of smooth frames in the continuous menu bar scanning sweep animation.
pub(crate) const TRAY_SCAN_FRAMES: usize = 14;

/// Number of smooth frames in the menu bar checkmark draw-in animation.
pub(crate) const TRAY_SUCCESS_FRAMES: usize = 8;

/// High-level events dispatched from the system tray or global hotkey into the GPUI app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopEvent {
    /// Bring the AshFade window to the foreground.
    ShowWindow,
    /// Capture the primary screen and scan it.
    CaptureScreen,
    /// Toggle opt-in Auto-Watch clipboard mode.
    ToggleAutoWatch,
    /// Quit AshFade cleanly.
    Quit,
}

/// Owns the OS tray icon handle, pre-rendered Retina animation frames, and global hotkey manager.
pub(crate) struct DesktopBridge {
    tray: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    autowatch_item: CheckMenuItem,
    idle_icon: Option<Icon>,
    watching_icon: Option<Icon>,
    scan_frames: Vec<Icon>,
    success_frames: Vec<Icon>,
}

impl DesktopBridge {
    /// Initializes the system tray, global capture hotkey (`Cmd/Ctrl+Shift+6`), and push-based
    /// event handlers (zero polling / 0 Hz idle).
    pub(crate) fn init(
        initial_auto_watch: bool,
        on_event: impl Fn(DesktopEvent) + Send + Sync + 'static,
    ) -> Self {
        let emit: Arc<dyn Fn(DesktopEvent) + Send + Sync> = Arc::new(on_event);
        let menu = Menu::new();
        let show_item = MenuItem::new("Open AshFade", true, None);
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
        let quit_item = MenuItem::new("Quit AshFade", true, None);

        let menu_show_id = show_item.id().clone();
        let menu_capture_id = capture_item.id().clone();
        let menu_autowatch_id = autowatch_item.id().clone();
        let menu_quit_id = quit_item.id().clone();

        let _ = menu.append(&show_item);
        let _ = menu.append(&capture_item);
        let _ = menu.append(&autowatch_item);
        let (hotkey_manager, capture_hotkey_id) = register_capture_hotkey();
        let _ = menu.append(&quit_item);

        // Register OS push callbacks so tray/hotkey delivery requires zero background polling.
        {
            let emit = Arc::clone(&emit);
            MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
                if ev.id == menu_show_id {
                    emit(DesktopEvent::ShowWindow);
                } else if ev.id == menu_capture_id {
                    emit(DesktopEvent::CaptureScreen);
                } else if ev.id == menu_autowatch_id {
                    emit(DesktopEvent::ToggleAutoWatch);
                } else if ev.id == menu_quit_id {
                    emit(DesktopEvent::Quit);
                }
            })));
        }
        {
            let emit = Arc::clone(&emit);
            TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
                if matches!(ev, TrayIconEvent::DoubleClick { .. }) {
                    emit(DesktopEvent::ShowWindow);
                }
            }));
        }
        {
            let emit = Arc::clone(&emit);
            GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                if ev.state == HotKeyState::Pressed && Some(ev.id) == capture_hotkey_id {
                    emit(DesktopEvent::CaptureScreen);
                }
            }));
        }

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
                .with_tooltip("AshFade — Offline Screenshot Redactor")
                .with_icon(icon.clone())
                .build()
                .map_err(|err| tracing::warn!(?err, "system tray unavailable"))
                .ok()
        });

        #[cfg(target_os = "macos")]
        set_macos_dock_icon();

        Self {
            tray,
            _hotkey_manager: hotkey_manager,
            autowatch_item,
            idle_icon,
            watching_icon,
            scan_frames,
            success_frames,
        }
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

/// Evaluates the signed distance fields for the original AshFade "Veiled Prism" mark
/// mapped into a square tile centered at `(center, center)` with visual scale `unit`
/// (`tile_width / 24.0`, matching `icons::paths::LOGO_FACET` & `LOGO_LOUVERS`).
///
/// Returns `(facet_sdf, louvers_sdf)`:
/// - `facet_sdf`: upper-left solid rounded prism facet (the revealed half)
/// - `louvers_sdf`: three stepped precision horizontal redaction bars (the concealed half)
fn sd_ashfade_mark(fx: f32, fy: f32, center: f32, unit: f32) -> (f32, f32) {
    let u = (fx - center) / unit + 12.0;
    let v = (fy - center) / unit + 12.0;

    // Upper-left rounded diagonal facet: intersection of rounded square [3.2..20.8] (r=3.6)
    // with half-plane `u + v <= 23.2`, smoothly rounded at the two diagonal tips.
    let sq = sd_rounded_box(u, v, 12.0, 12.0, 8.8, 8.8, 3.6);
    let diag = (u + v - 23.2) * std::f32::consts::FRAC_1_SQRT_2;
    // Smooth max (`k = 0.85`) rounds the 45° corners cleanly without sharp spikes.
    let k = 0.85_f32;
    let h = (k - (sq - diag).abs()).max(0.0) / k;
    let facet_d = (sq.max(diag) + h * h * k * 0.25) * unit;

    // Three stepped horizontal redaction louver pills aligned at right=20.8.
    let b1 = sd_rounded_box(u, v, 17.95, 10.3, 2.85, 1.3, 1.3);
    let b2 = sd_rounded_box(u, v, 15.65, 14.9, 5.15, 1.3, 1.3);
    let b3 = sd_rounded_box(u, v, 13.35, 19.5, 7.45, 1.3, 1.3);
    let louvers_d = b1.min(b2).min(b3) * unit;

    (facet_d, louvers_d)
}

fn blend_watching_dot(rgba: &mut [u8], size: usize, x: usize, y: usize, fx: f32, fy: f32) {
    let dot_dist = ((fx - 34.5).powi(2) + (fy - 9.5).powi(2)).sqrt();
    let halo_cov = (6.4 - dot_dist).clamp(0.0, 1.0);
    if halo_cov > 0.0 {
        blend_pixel(rgba, size, x, y, [10, 10, 10], halo_cov);
    }
    let dot_cov = (4.3 - dot_dist).clamp(0.0, 1.0);
    if dot_cov > 0.0 {
        // Sharp Geist Green live Auto-Watch armed beacon
        blend_pixel(rgba, size, x, y, [70, 167, 88], dot_cov);
        let spec_dist = ((fx - 33.4).powi(2) + (fy - 8.4).powi(2)).sqrt();
        let spec_cov = (1.8 - spec_dist).clamp(0.0, 1.0);
        blend_pixel(rgba, size, x, y, [160, 240, 178], dot_cov * spec_cov * 0.55);
    }
}

/// Synthesizes a Retina 44×44 anti-aliased AshFade "Veiled Prism" mark for the system tray.
/// - `watching`: adds a crisp Geist Green armed beacon dot at top-right.
/// - `scan_t`: when `Some(0.0..1.0)`, plays a continuous Ember Orange laser sweep.
fn build_shutter_icon(watching: bool, scan_t: Option<f32>) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: usize = 44;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32) * 0.5;
    let unit = 30.0_f32 / 24.0;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Outer obsidian squircle with crisp neutral top-edge specular rim
            let outer_d = sd_rounded_box(fx, fy, center, center, 17.5, 17.5, 6.2);
            let outer_cov = (0.7 - outer_d).clamp(0.0, 1.0);
            if outer_cov > 0.0 {
                let v = ((fy - 4.5) / 35.0).clamp(0.0, 1.0);
                let luma = (26.0 - v * 12.0).round() as u8;
                blend_pixel(&mut rgba, SIZE, x, y, [luma, luma, luma], outer_cov);

                let rim_cov = (1.5 - outer_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = 0.24 + 0.48 * (1.0 - v).powf(1.5);
                blend_pixel(
                    &mut rgba,
                    SIZE,
                    x,
                    y,
                    [130, 130, 130],
                    outer_cov * rim_cov * rim_alpha,
                );
            }

            // Original "Veiled Prism" mark inside the tile
            let (facet_d, louvers_d) = sd_ashfade_mark(fx, fy, center, unit);
            let facet_cov = (0.65 - facet_d).clamp(0.0, 1.0);
            if facet_cov > 0.0 {
                let alpha = if scan_t.is_some() { 0.78 } else { 0.96 };
                blend_pixel(&mut rgba, SIZE, x, y, [246, 242, 234], facet_cov * alpha);
            }

            if let Some(t) = scan_t {
                let louver_cov = (0.65 - louvers_d).clamp(0.0, 1.0);
                if louver_cov > 0.0 {
                    let pulse = 0.35 + 0.25 * (t * std::f32::consts::TAU).sin();
                    blend_pixel(&mut rgba, SIZE, x, y, [238, 89, 12], louver_cov * pulse);
                }

                // Seamless Ember Orange ping-pong laser sweep
                let eased = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
                let beam_y = 10.5 + eased * 23.0;
                let dist_beam = (fy - beam_y).abs();
                if outer_cov > 0.0 && (8.5..=35.5).contains(&fx) && dist_beam < 6.5 {
                    let glow = (1.0 - dist_beam / 6.5).powi(2);
                    blend_pixel(
                        &mut rgba,
                        SIZE,
                        x,
                        y,
                        [238, 89, 12],
                        glow * 0.55 * outer_cov,
                    );
                }
                let beam_d = sd_rounded_box(fx, fy, center, beam_y, 12.5, 1.35, 1.0);
                let beam_cov = (0.7 - beam_d).clamp(0.0, 1.0);
                blend_pixel(&mut rgba, SIZE, x, y, [255, 174, 122], beam_cov);
            } else {
                // Soft Ember Orange ambient bloom around the redaction louvers
                if outer_cov > 0.0 && louvers_d > 0.0 && louvers_d < 4.5 {
                    let bloom = (1.0 - louvers_d / 4.5).powi(2);
                    blend_pixel(
                        &mut rgba,
                        SIZE,
                        x,
                        y,
                        [238, 89, 12],
                        bloom * 0.22 * outer_cov,
                    );
                }
                let louver_cov = (0.65 - louvers_d).clamp(0.0, 1.0);
                if louver_cov > 0.0 {
                    blend_pixel(&mut rgba, SIZE, x, y, [238, 89, 12], louver_cov);
                }
            }

            if watching {
                blend_watching_dot(&mut rgba, SIZE, x, y, fx, fy);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

/// Synthesizes a Retina 44×44 Geist Green seal with a progressively drawn checkmark.
fn build_success_seal_icon(progress: f32) -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: usize = 44;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32) * 0.5;
    let p = progress.clamp(0.0, 1.0);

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

            let outer_d = sd_rounded_box(fx, fy, center, center, 17.5, 17.5, 6.2);
            let outer_cov = (0.7 - outer_d).clamp(0.0, 1.0);
            if outer_cov > 0.0 {
                blend_pixel(&mut rgba, SIZE, x, y, [38, 138, 66], outer_cov);
                let rim_cov = (1.5 - outer_d.abs()).clamp(0.0, 1.0);
                blend_pixel(
                    &mut rgba,
                    SIZE,
                    x,
                    y,
                    [110, 224, 136],
                    outer_cov * rim_cov * 0.72,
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
            blend_pixel(&mut rgba, SIZE, x, y, [250, 255, 251], check_cov);
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

/// Synthesizes an anti-aliased macOS Dock squircle icon (`size` × `size` RGBA8)
/// featuring the deep obsidian AshFade tile and original "Veiled Prism" mark.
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

            // Soft drop shadow beneath the icon tile
            let shadow_d = sd_rounded_box(fx, fy - s * 0.016, center, center, half, half, radius);
            if shadow_d < s * 0.055 {
                let falloff = (1.0 - shadow_d.max(0.0) / (s * 0.055)).powi(2);
                blend_pixel(&mut rgba, size, x, y, [0, 0, 0], falloff * 0.36);
            }

            // Deep obsidian machined icon body with subtle vertical sheen
            let body_d = sd_rounded_box(fx, fy, center, center, half, half, radius);
            let body_cov = (0.75 - body_d).clamp(0.0, 1.0);
            if body_cov > 0.0 {
                let v = ((fy - (center - half)) / (half * 2.0)).clamp(0.0, 1.0);
                let luma = (28.0 - v * 15.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [luma, luma, luma], body_cov);

                // Subtle cool top-left architectural bevel highlight
                let rim_cov = (s * 0.011 - body_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = 0.16 + 0.46 * (1.0 - v).powf(1.6);
                blend_pixel(
                    &mut rgba,
                    size,
                    x,
                    y,
                    [138, 142, 150],
                    body_cov * rim_cov * rim_alpha,
                );
            }

            // Original "Veiled Prism" mark inside the Dock squircle
            let unit = (half * 1.48) / 24.0;
            let (facet_d, louvers_d) = sd_ashfade_mark(fx, fy, center, unit);

            // Subtle Ember Orange ambient glow beneath the redaction louvers
            if body_cov > 0.0 && louvers_d > 0.0 && louvers_d < s * 0.14 {
                let glow = (1.0 - louvers_d / (s * 0.14)).powi(2);
                blend_pixel(&mut rgba, size, x, y, [238, 89, 12], glow * 0.24 * body_cov);
            }

            let facet_cov = (0.75 - facet_d).clamp(0.0, 1.0);
            if facet_cov > 0.0 {
                let lv = ((fy - (center - half * 0.6)) / (half * 1.2)).clamp(0.0, 1.0);
                let r = (250.0 - lv * 18.0).round() as u8;
                let g = (245.0 - lv * 19.0).round() as u8;
                let b = (236.0 - lv * 20.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [r, g, b], facet_cov);
            }

            let louvers_cov = (0.75 - louvers_d).clamp(0.0, 1.0);
            if louvers_cov > 0.0 {
                let sv = ((fy - (center - half * 0.2)) / (half * 0.9)).clamp(0.0, 1.0);
                let r = (245.0 - sv * 26.0).clamp(0.0, 255.0).round() as u8;
                let g = (102.0 - sv * 30.0).clamp(0.0, 255.0).round() as u8;
                let b = (22.0 - sv * 12.0).clamp(0.0, 255.0).round() as u8;
                blend_pixel(&mut rgba, size, x, y, [r, g, b], louvers_cov);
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

/// Applies the custom AshFade icon to the macOS Dock & Cmd+Tab switcher at runtime
/// (so even bare `cargo run -p ashfade-app` launches show the custom icon instead of `exec`).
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
