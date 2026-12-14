//! Cross-platform image clipboard abstraction.
//!
//! Tries GPUI's native clipboard first (`ClipboardEntry::Image` and copied image file paths),
//! then falls back to `arboard` (`3.7.0`, with `wayland-data-control` enabled on Linux).
//!
//! Platform notes:
//! - macOS: GPUI's `NSPasteboard` checks `public.utf8-plain-text` before image UTIs, so
//!   if an app copies both text and an image, GPUI returns only text; falling back to
//!   `arboard` recovers the image cleanly.
//! - Linux: GPUI 0.3.0 does not implement `ClipboardEntry::Image` writes on Wayland/X11,
//!   so `write_image` uses `arboard` on Linux. Note that on X11/Wayland without a clipboard
//!   manager, clipboard contents live only while Kakusu stays running.

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use std::borrow::Cow;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use gpui::{App, ClipboardEntry};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use gpui::{ClipboardItem, Image as GpuiImage, ImageFormat};
use image::RgbImage;

/// Reads an image from the system clipboard using GPUI native first, then `arboard`.
pub(crate) fn read_image(cx: &App) -> Result<RgbImage> {
    // 1. Try GPUI's native clipboard first.
    if let Some(item) = cx.read_from_clipboard() {
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(img) => {
                    if let Ok(decoded) = image::load_from_memory(&img.bytes) {
                        tracing::debug!(format = ?img.format, "loaded image from GPUI clipboard");
                        return Ok(decoded.into_rgb8());
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in paths.paths() {
                        if let Ok(img) = load_image_file(path) {
                            tracing::debug!(?path, "loaded image from clipboard file path");
                            return Ok(img);
                        }
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
    }

    // 2. Fall back to `arboard` (handles macOS dual-type pasteboard & Linux X11/Wayland).
    read_image_arboard()
}

/// Writes a clean, metadata-free redacted image to the system clipboard.
///
/// Uses GPUI's native PNG clipboard on macOS/Windows (preserving exact metadata-free PNG bytes)
/// and `arboard` on Linux (where GPUI 0.3.0 does not write image clipboard entries).
#[allow(clippy::unnecessary_wraps)] // Returns fallible Result on Linux (`arboard`).
pub(crate) fn write_image(cx: &App, rgb: &RgbImage, clean_png_bytes: &[u8]) -> Result<()> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let gpui_img = GpuiImage::from_bytes(ImageFormat::Png, clean_png_bytes.to_vec());
        cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::Image(gpui_img)));
        let _ = rgb;
        tracing::debug!(
            bytes = clean_png_bytes.len(),
            "wrote clean PNG to native GPUI clipboard"
        );
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (cx, clean_png_bytes);
        write_image_arboard(rgb)
    }
}

/// Computes a fast 64-bit FNV-1a fingerprint over image dimensions and sampled pixels
/// so Auto-Watch only processes brand-new clipboard screenshots and never loops on its own output.
pub(crate) fn image_fingerprint(rgb: &RgbImage) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, byte: u8| {
        *h ^= u64::from(byte);
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };

    for b in rgb.width().to_le_bytes() {
        mix(&mut hash, b);
    }
    for b in rgb.height().to_le_bytes() {
        mix(&mut hash, b);
    }

    let raw = rgb.as_raw();
    // Sample up to ~4096 evenly-spaced bytes for O(1) sub-millisecond fingerprinting even on 4K images.
    let stride = (raw.len() / 4096).max(1);
    let mut idx = 0;
    while idx < raw.len() {
        mix(&mut hash, raw[idx]);
        idx += stride;
    }
    hash
}

/// Loads an image file from disk (PNG/JPEG/WebP) into RGB8.
pub(crate) fn load_image_file(path: &Path) -> Result<RgbImage> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let decoded =
        image::load_from_memory(&bytes).with_context(|| format!("decoding {}", path.display()))?;
    Ok(decoded.into_rgb8())
}

fn read_image_arboard() -> Result<RgbImage> {
    let mut clipboard = arboard::Clipboard::new().context("opening system clipboard")?;
    let img_data = clipboard
        .get_image()
        .map_err(|err| anyhow!("no image found on clipboard ({err})"))?;

    let width = u32::try_from(img_data.width).context("clipboard image width overflow")?;
    let height = u32::try_from(img_data.height).context("clipboard image height overflow")?;
    let rgba = img_data.bytes.into_owned();
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .context("clipboard image dimensions overflow")?;

    if rgba.len() < expected {
        return Err(anyhow!(
            "clipboard image buffer truncated ({} < {expected})",
            rgba.len()
        ));
    }

    let mut rgb_bytes = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba[..expected].as_chunks::<4>().0 {
        rgb_bytes.extend_from_slice(&px[..3]);
    }

    RgbImage::from_raw(width, height, rgb_bytes)
        .ok_or_else(|| anyhow!("invalid RGB buffer from clipboard"))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn write_image_arboard(rgb: &RgbImage) -> Result<()> {
    let (width, height) = rgb.dimensions();
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for px in rgb.pixels() {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    let mut clipboard = arboard::Clipboard::new().context("opening system clipboard")?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Owned(rgba),
        })
        .context("writing clean image to clipboard")?;
    Ok(())
}
