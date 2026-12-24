//! Platform-isolated multi-monitor screen capture via `xcap`.
//!
//! Platform notes:
//! - macOS: requires Screen Recording permission (*System Settings → Privacy & Security →
//!   Screen Recording*). If permission has not been granted, `capture_all_screens` returns
//!   an actionable error without crashing.
//! - Linux: supports X11 (`xcb`) and Wayland (`pipewire` / portal).
//! - Windows: uses Win32/DXGI monitor capture.

use anyhow::{Result, anyhow};
use image::RgbImage;

/// A single captured monitor frame together with its OS geometry metadata for matching
/// against GPUI's `PlatformDisplay` list in multi-monitor setups.
#[derive(Debug, Clone)]
pub(crate) struct CapturedMonitor {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale_factor: f32,
    pub(crate) is_primary: bool,
    pub(crate) image: RgbImage,
}

/// Captures every connected display into RGB8 frames (in RAM, zero temp files).
pub(crate) fn capture_all_screens() -> Result<Vec<CapturedMonitor>> {
    let monitors = xcap::Monitor::all().map_err(|err| {
        #[cfg(target_os = "macos")]
        {
            anyhow!(
                "screen capture failed ({err}) — grant Screen Recording permission in System Settings → Privacy & Security"
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            anyhow!("failed to enumerate displays: {err}")
        }
    })?;

    if monitors.is_empty() {
        return Err(anyhow!("no display monitors available for screen capture"));
    }

    let mut captured = Vec::with_capacity(monitors.len());
    let mut last_err = None;

    for monitor in &monitors {
        match monitor.capture_image() {
            Ok(rgba) => {
                let (w, h) = rgba.dimensions();
                let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
                for px in rgba.pixels() {
                    rgb.extend_from_slice(&[px[0], px[1], px[2]]);
                }
                if let Some(image) = RgbImage::from_raw(w, h, rgb) {
                    captured.push(CapturedMonitor {
                        x: monitor.x().unwrap_or(0),
                        y: monitor.y().unwrap_or(0),
                        width: monitor.width().unwrap_or(w),
                        height: monitor.height().unwrap_or(h),
                        scale_factor: monitor.scale_factor().unwrap_or(1.0).max(1.0),
                        is_primary: monitor.is_primary().unwrap_or(false),
                        image,
                    });
                }
            }
            Err(err) => {
                tracing::warn!(?err, "failed to capture one monitor");
                last_err = Some(err);
            }
        }
    }

    if captured.is_empty() {
        let detail = last_err.map_or_else(|| "unknown error".into(), |e| e.to_string());
        #[cfg(target_os = "macos")]
        {
            return Err(anyhow!(
                "capture blocked ({detail}) — enable Screen Recording for AshFade in System Settings"
            ));
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Err(anyhow!("display capture failed: {detail}"));
        }
    }

    Ok(captured)
}

/// Finds the best unmatched [`CapturedMonitor`] index for a GPUI display with logical
/// `(dx, dy, dw, dh)` bounds and `is_primary` flag, tolerating both logical-point (macOS)
/// and physical-pixel (Windows/Linux `HiDPI`) coordinate conventions.
pub(crate) fn match_monitor_index(
    captures: &[CapturedMonitor],
    used: &[bool],
    display_rect: (f32, f32, f32, f32),
    is_primary: bool,
) -> Option<usize> {
    let (dx, dy, dw, dh) = display_rect;
    let mut best: Option<(usize, f32)> = None;

    for (idx, cap) in captures.iter().enumerate() {
        if used.get(idx).copied().unwrap_or(true) {
            continue;
        }
        let sf = cap.scale_factor.max(1.0);
        // Compare in both unscaled coordinates (macOS) and scale-divided coordinates (Windows/Linux).
        let dist_raw = (cap.x as f32 - dx).abs()
            + (cap.y as f32 - dy).abs()
            + (cap.width as f32 - dw).abs()
            + (cap.height as f32 - dh).abs();
        let dist_scaled = (cap.x as f32 / sf - dx).abs()
            + (cap.y as f32 / sf - dy).abs()
            + (cap.width as f32 / sf - dw).abs()
            + (cap.height as f32 / sf - dh).abs();
        let mut score = dist_raw.min(dist_scaled);
        if cap.is_primary != is_primary {
            score += 50.0;
        }
        if best.is_none_or(|(_, best_score)| score < best_score) {
            best = Some((idx, score));
        }
    }

    best.map(|(idx, _)| idx)
}

#[cfg(test)]
mod tests {
    use image::RgbImage;

    use super::{CapturedMonitor, match_monitor_index};

    fn dummy_capture(x: i32, y: i32, w: u32, h: u32, sf: f32, is_primary: bool) -> CapturedMonitor {
        CapturedMonitor {
            x,
            y,
            width: w,
            height: h,
            scale_factor: sf,
            is_primary,
            image: RgbImage::new(2, 2),
        }
    }

    #[test]
    fn matches_dual_monitors_across_macos_and_windows_scaling() {
        let caps = vec![
            dummy_capture(0, 0, 1440, 900, 2.0, true),
            dummy_capture(1440, 0, 2560, 1440, 2.0, false),
        ];
        let mut used = vec![false; caps.len()];

        let ext = match_monitor_index(&caps, &used, (1440.0, 0.0, 2560.0, 1440.0), false);
        assert_eq!(ext, Some(1));
        used[1] = true;

        let primary = match_monitor_index(&caps, &used, (0.0, 0.0, 1440.0, 900.0), true);
        assert_eq!(primary, Some(0));

        // Physical-pixel monitor (Windows 200% HiDPI) matched to logical GPUI bounds
        let win_caps = vec![
            dummy_capture(0, 0, 3840, 2160, 2.0, true),
            dummy_capture(3840, 0, 2560, 1440, 1.0, false),
        ];
        let win_used = vec![false; 2];
        assert_eq!(
            match_monitor_index(&win_caps, &win_used, (0.0, 0.0, 1920.0, 1080.0), true),
            Some(0)
        );
    }
}
