//! Platform-isolated screen capture via `xcap`.
//!
//! Platform notes:
//! - macOS: requires Screen Recording permission (*System Settings → Privacy & Security →
//!   Screen Recording*). If permission has not been granted, `capture_primary_screen` returns
//!   an actionable error without crashing.
//! - Linux: supports X11 (`xcb`) and Wayland (`pipewire` / portal).
//! - Windows: uses Win32/DXGI monitor capture.

use anyhow::{Context, Result, anyhow};
use image::RgbImage;

/// Captures the primary display into an RGB8 image.
pub(crate) fn capture_primary_screen() -> Result<RgbImage> {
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

    let monitor = monitors
        .iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())
        .context("no display monitors available for screen capture")?;

    let rgba = monitor.capture_image().map_err(|err| {
        #[cfg(target_os = "macos")]
        {
            anyhow!(
                "capture blocked ({err}) — enable Screen Recording for Kakusu in System Settings"
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            anyhow!("display capture failed: {err}")
        }
    })?;

    let (width, height) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba.pixels() {
        rgb.extend_from_slice(&[px[0], px[1], px[2]]);
    }
    RgbImage::from_raw(width, height, rgb).context("converting captured frame to RGB8")
}
