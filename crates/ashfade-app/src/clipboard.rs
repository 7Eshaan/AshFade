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
//!   so `publish` uses `arboard` on Linux. Note that on X11/Wayland without a clipboard
//!   manager, clipboard contents live only while AshFade stays running.

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use std::borrow::Cow;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::Path;

use crate::AshFadeRuntime;

use anyhow::{Context, Result, anyhow};
use gpui::{App, ClipboardEntry};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use gpui::{ClipboardItem, Image as GpuiImage, ImageFormat};
use image::RgbImage;

/// Maximum image file size loaded from disk/clipboard paths (100 MiB) to prevent OOM freezes.
const MAX_IMAGE_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Reads an image from the system clipboard using GPUI native first, then `arboard`.
fn read_image(cx: &App, allow_external_paths: bool) -> Result<RgbImage> {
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
                ClipboardEntry::ExternalPaths(paths) if allow_external_paths => {
                    for path in paths.paths() {
                        if let Ok(img) = load_image_file(path) {
                            tracing::debug!("loaded image from clipboard file path");
                            return Ok(img);
                        }
                    }
                }
                ClipboardEntry::ExternalPaths(_) | ClipboardEntry::String(_) => {}
            }
        }
    }

    // 2. Fall back to `arboard` (handles macOS dual-type pasteboard & Linux X11/Wayland).
    read_image_arboard()
}

/// A clipboard origin eligible for an automatic write. Files, captures, sample
/// images, retries and engine switches do not authorize clipboard replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Paste,
    Watch,
    Tray,
}

#[derive(Clone, Copy)]
pub(crate) struct Job {
    pub(crate) origin: Origin,
    epoch: u64,
    sequence: Option<u64>,
}

/// Shared across windows and the tray. Retain no clipboard pixels between jobs.
#[derive(Default)]
pub(crate) struct Watch {
    epoch: u64,
    last_seen: Option<u64>,
    last_sequence: Option<u64>,
}

impl Watch {
    pub(crate) fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn begin(&mut self, origin: Origin, image: &RgbImage, sequence: Option<u64>) -> Option<Job> {
        let new_copy = sequence.is_some() && sequence != self.last_sequence;
        self.last_sequence = sequence;
        let key = fingerprint(image);
        if origin != Origin::Paste && !new_copy && self.last_seen == Some(key) {
            return None;
        }
        self.last_seen = Some(key);
        self.invalidate();
        Some(Job {
            origin,
            epoch: self.epoch,
            sequence,
        })
    }

    fn valid(&self, job: Job, watch: bool, auto_copy: bool, window_open: bool) -> bool {
        job.epoch == self.epoch
            && match job.origin {
                Origin::Paste => auto_copy && window_open,
                Origin::Watch => watch && window_open,
                Origin::Tray => watch && !window_open,
            }
    }
}

// A deduplication hint only. Authorization always compares the actual pixels.
fn fingerprint(image: &RgbImage) -> u64 {
    let mut hash = DefaultHasher::new();
    image.dimensions().hash(&mut hash);
    image.as_raw().hash(&mut hash);
    hash.finish()
}

#[cfg(target_os = "macos")]
fn sequence() -> Option<u64> {
    u64::try_from(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount()).ok()
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn sequence() -> Option<u64> {
    // SAFETY: this read-only Win32 call takes no pointers or handles.
    let value = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    (value != 0).then_some(u64::from(value))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn sequence() -> Option<u64> {
    None
}

pub(crate) fn arm(cx: &mut App) {
    let before = sequence();
    // A native counter is enough to baseline the clipboard. Avoid decoding
    // an existing (possibly very large) image just to ignore it.
    let last_seen = if before.is_none() {
        read_image(cx, false).ok().as_ref().map(fingerprint)
    } else {
        None
    };
    let watch = &mut cx.global_mut::<AshFadeRuntime>().watch;
    watch.invalidate();
    watch.last_seen = last_seen;
    watch.last_sequence = before;
}

pub(crate) fn read_for_scan(cx: &mut App, origin: Origin) -> Option<(RgbImage, Job)> {
    let before = sequence();
    // On platforms with change counters, an idle watcher needs no image decode.
    if origin != Origin::Paste
        && before.is_some()
        && cx.global::<AshFadeRuntime>().watch.last_sequence == before
    {
        return None;
    }
    let allow_paths = origin == Origin::Paste;
    let Ok(image) = read_image(cx, allow_paths) else {
        // Record the sequence on non-image clipboards too so plain text or copied non-image files
        // are not re-polled every 750 ms forever.
        let watch = &mut cx.global_mut::<AshFadeRuntime>().watch;
        watch.last_seen = None;
        if before == sequence() {
            watch.last_sequence = before;
        }
        return None;
    };
    if before != sequence() {
        return None;
    }
    let job = cx
        .global_mut::<AshFadeRuntime>()
        .watch
        .begin(origin, &image, before)?;
    Some((image, job))
}

fn unchanged(
    job: Job,
    source: &RgbImage,
    mut version: impl FnMut() -> Option<u64>,
    read: impl FnOnce() -> Result<RgbImage>,
) -> bool {
    version() == job.sequence
        && read().is_ok_and(|current| current == *source)
        && version() == job.sequence
}

/// Final check after rendering and encoding, immediately before the OS write.
/// GPUI/arboard do not offer an atomic compare-and-replace operation.
#[cfg_attr(
    any(target_os = "macos", target_os = "windows"),
    allow(clippy::unnecessary_wraps)
)] // Linux clipboard writes are fallible.
pub(crate) fn publish(
    cx: &mut App,
    rgb: &RgbImage,
    png: Vec<u8>,
    automatic: Option<(Job, &RgbImage)>,
) -> Result<bool> {
    let output = fingerprint(rgb);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let item = ClipboardItem::from(ClipboardEntry::Image(GpuiImage::from_bytes(
        ImageFormat::Png,
        png,
    )));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (mut clipboard, item) = {
        drop(png);
        (
            arboard::Clipboard::new().context("opening system clipboard")?,
            arboard_image(rgb),
        )
    };

    if let Some((job, original)) = automatic {
        let rt = cx.global::<AshFadeRuntime>();
        let allow_paths = job.origin == Origin::Paste;
        if !rt.watch.valid(
            job,
            rt.config.auto_watch,
            rt.config.auto_copy,
            rt.active_window.is_some(),
        ) || !unchanged(job, original, sequence, || read_image(cx, allow_paths))
        {
            return Ok(false);
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    cx.write_to_clipboard(item);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    clipboard
        .set_image(item)
        .context("writing clean redacted image to clipboard")?;
    let written_seq = sequence();
    let watch = &mut cx.global_mut::<AshFadeRuntime>().watch;
    watch.invalidate();
    watch.last_seen = Some(output);
    watch.last_sequence = written_seq;
    Ok(true)
}

/// Loads an image file from disk (PNG/JPEG/WebP) into RGB8 with size and magic-byte guards.
pub(crate) fn load_image_file(path: &Path) -> Result<RgbImage> {
    // Clipboard file lists can contain pipes, devices, or huge videos/archives. Never open
    // unbounded files on the UI thread.
    let meta = fs::metadata(path).with_context(|| format!("inspecting {}", path.display()))?;
    if !meta.is_file() {
        return Err(anyhow!("not a regular file: {}", path.display()));
    }
    if meta.len() > MAX_IMAGE_FILE_BYTES {
        return Err(anyhow!(
            "file exceeds 100 MiB image limit: {}",
            path.display()
        ));
    }
    // Sniff magic bytes before reading the full file into memory.
    let mut header = [0u8; 32];
    let n = fs::File::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .read(&mut header)
        .with_context(|| format!("peeking {}", path.display()))?;
    image::guess_format(&header[..n])
        .with_context(|| format!("unsupported image format: {}", path.display()))?;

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
    let rgba = img_data.bytes.as_ref();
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
fn arboard_image(rgb: &RgbImage) -> arboard::ImageData<'static> {
    let (width, height) = rgb.dimensions();
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for px in rgb.pixels() {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: Cow::Owned(rgba),
    }
}

#[cfg(test)]
mod tests {
    use super::{Origin, Watch, fingerprint, unchanged};
    use image::RgbImage;

    #[test]
    fn rejects_changed_pixel_text_or_unreadable_clipboard_for_every_origin() {
        let original = RgbImage::new(300, 200);
        let mut newer = original.clone();
        // Same dimensions and identical old sampled positions.
        newer.as_mut()[1] = 1;
        assert_ne!(fingerprint(&original), fingerprint(&newer));
        for origin in [Origin::Paste, Origin::Watch, Origin::Tray] {
            let job = Watch::default().begin(origin, &original, None).unwrap();
            assert!(unchanged(job, &original, || None, || Ok(original.clone())));
            assert!(!unchanged(job, &original, || None, || Ok(newer.clone())));
            assert!(!unchanged(
                job,
                &original,
                || None,
                || anyhow::bail!("text only")
            ));
        }
    }

    #[test]
    fn native_sequence_rejects_aba_and_changes_during_final_read() {
        let a = RgbImage::new(4, 4);
        let job = Watch::default().begin(Origin::Tray, &a, Some(7)).unwrap();
        assert!(unchanged(job, &a, || Some(7), || Ok(a.clone())));
        assert!(!unchanged(job, &a, || Some(9), || Ok(a.clone())));
        let mut versions = [7, 8].into_iter();
        assert!(!unchanged(job, &a, || versions.next(), || Ok(a.clone())));
    }

    #[test]
    fn automatic_writes_require_the_same_window_preferences_and_epoch() {
        let a = RgbImage::new(4, 4);
        for origin in [Origin::Paste, Origin::Watch, Origin::Tray] {
            let mut watch = Watch::default();
            let job = watch.begin(origin, &a, None).unwrap();
            let window = origin != Origin::Tray;
            assert!(watch.valid(job, true, true, window));
            assert!(!watch.valid(job, true, true, !window));
            assert!(!watch.valid(
                job,
                origin == Origin::Paste,
                origin != Origin::Paste,
                window
            ));
            // Off then on, or a scan preference change, cannot revive old jobs.
            watch.invalidate();
            assert!(!watch.valid(job, true, true, window));
        }
    }

    #[test]
    fn identical_pixels_with_a_new_sequence_replace_an_inflight_job() {
        let mut watch = Watch::default();
        let image = RgbImage::new(4, 4);
        let first = watch.begin(Origin::Watch, &image, Some(10)).unwrap();
        assert!(watch.begin(Origin::Watch, &image, Some(10)).is_none());
        let next = watch.begin(Origin::Watch, &image, Some(11)).unwrap();
        assert!(!watch.valid(first, true, false, true));
        assert!(watch.valid(next, true, false, true));
    }

    #[test]
    fn duplicate_polls_are_ignored_and_only_latest_job_can_publish() {
        let mut watch = Watch::default();
        let a = RgbImage::new(4, 4);
        let b = RgbImage::new(5, 4);
        let job_a = watch.begin(Origin::Watch, &a, None).unwrap();
        assert!(watch.begin(Origin::Watch, &a, None).is_none());
        let job_b = watch.begin(Origin::Watch, &b, None).unwrap();
        assert!(!watch.valid(job_a, true, true, true));
        assert!(watch.valid(job_b, true, true, true));
        assert!(watch.begin(Origin::Paste, &b, None).is_some());
        assert!(!watch.valid(job_b, true, true, true));
    }
}
