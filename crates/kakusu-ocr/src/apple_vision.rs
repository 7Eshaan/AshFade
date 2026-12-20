//! Native 100% offline macOS Apple Vision (`VNRecognizeTextRequest`) OCR backend.
//!
//! Runs directly on the Apple Neural Engine via `Vision.framework` with:
//! - Zero additional binary size and zero network access
//! - `VNRequestTextRecognitionLevelAccurate` + `usesLanguageCorrection = false`
//!   (so API keys, `.env` values, and random tokens are transcribed literally)
//! - Exact sub-word per-character bounding boxes via `boundingBoxForRange:error:`
//! - Automatic co-linear line merging for side-by-side headers and JSON columns

#![allow(unsafe_code)]

mod worker;

use std::ptr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use worker::Worker;

use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbImage};
use kakusu_core::{BBox, OcrBackend, OcrError, OcrOutput, TextLine, Word};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSRange, NSString};

use crate::merge_colinear_lines;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// `VNRequestTextRecognitionLevelAccurate = 0`.
const VN_RECOGNITION_LEVEL_ACCURATE: isize = 0;

/// Native macOS Apple Vision OCR backend powered by `VNRecognizeTextRequest`.
///
/// 100% on-device (Apple Neural Engine), zero network access, zero extra binary weight,
/// and supports tiny fonts, low-contrast dark IDEs, and non-Latin scripts.
#[derive(Debug, Default, Clone, Copy)]
pub struct AppleVisionBackend;

impl AppleVisionBackend {
    /// Returns `true` if macOS `Vision.framework` text recognition classes are available.
    pub fn is_available() -> bool {
        AnyClass::get(c"VNRecognizeTextRequest").is_some()
            && AnyClass::get(c"VNImageRequestHandler").is_some()
    }

    /// Creates a new [`AppleVisionBackend`] after verifying `Vision.framework` availability.
    pub fn new() -> Result<Self, OcrError> {
        if Self::is_available() {
            Ok(Self)
        } else {
            Err(OcrError::Backend(
                "macOS Vision.framework text recognition is unavailable on this system".into(),
            ))
        }
    }
}

fn shared_worker() -> Result<&'static Worker, OcrError> {
    static WORKER: OnceLock<Result<Worker, OcrError>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            Worker::start(|| {
                let start = Instant::now();
                // Warm-up is best-effort. A failure here does not replace a real scan.
                if let Ok(png) = encode_frame(&RgbImage::new(64, 32))
                    && run_vision_request(png, 64, 32).is_ok()
                {
                    tracing::info!(
                        elapsed_ms = start.elapsed().as_millis(),
                        "warmed native Apple Vision OCR engine"
                    );
                }
            })
        })
        .as_ref()
        .map_err(|_| OcrError::Backend("could not start Apple Vision worker".into()))
}

impl AppleVisionBackend {
    /// Starts shared background initialization without waiting for Vision.
    pub fn warm_up(&self) -> Result<(), OcrError> {
        shared_worker().map(|_| ())
    }

    /// Bounds the wait for startup and native recognition together. A native
    /// call already in progress may finish later. Its response is discarded.
    pub fn recognize_with_timeout(
        &self,
        image: &RgbImage,
        budget: Duration,
    ) -> Result<OcrOutput, OcrError> {
        if image.width() == 0 || image.height() == 0 {
            return Ok(OcrOutput::default());
        }
        let worker = shared_worker()?;
        crate::recognize_content(image, |frame| {
            let (width, height) = frame.dimensions();
            let png = encode_frame(frame)?;
            worker.run(budget, move || run_vision_request(png, width, height))?
        })
    }
}

impl OcrBackend for AppleVisionBackend {
    fn name(&self) -> &'static str {
        "apple-vision"
    }

    fn recognize(&self, image: &RgbImage) -> Result<OcrOutput, OcrError> {
        self.recognize_with_timeout(image, Duration::from_secs(5))
    }
}

fn encode_frame(image: &RgbImage) -> Result<Vec<u8>, OcrError> {
    let (width, height) = image.dimensions();
    let mut png = Vec::with_capacity(width as usize * height as usize);
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, PngFilter::NoFilter)
        .write_image(image.as_raw(), width, height, ExtendedColorType::Rgb8)
        .map_err(|err| OcrError::Backend(format!("encoding frame for Apple Vision: {err}")))?;
    Ok(png)
}

fn run_vision_request(png: Vec<u8>, width: u32, height: u32) -> Result<OcrOutput, OcrError> {
    autoreleasepool(|_| {
        let data = NSData::with_bytes(&png);
        drop(png);
        perform_request(&data, width, height)
    })
}

fn perform_request(ns_data: &NSData, img_w: u32, img_h: u32) -> Result<OcrOutput, OcrError> {
    let req_cls = AnyClass::get(c"VNRecognizeTextRequest")
        .ok_or_else(|| OcrError::Backend("VNRecognizeTextRequest class not found".into()))?;
    let handler_cls = AnyClass::get(c"VNImageRequestHandler")
        .ok_or_else(|| OcrError::Backend("VNImageRequestHandler class not found".into()))?;

    let empty_opts: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();

    // SAFETY: Standard Vision.framework Objective-C initialization inside an autoreleasepool.
    let request: Retained<AnyObject> = unsafe { msg_send![req_cls, new] };
    unsafe {
        let _: () = msg_send![&*request, setRecognitionLevel: VN_RECOGNITION_LEVEL_ACCURATE];
        // Disable language correction so API keys, hex strings, and tokens are read literally.
        let _: () = msg_send![&*request, setUsesLanguageCorrection: Bool::NO];
    }

    // SAFETY: `alloc` + `initWithData:options:` returns a +1 retained `VNImageRequestHandler`.
    let handler: Retained<AnyObject> = unsafe {
        let alloc: Allocated<AnyObject> = msg_send![handler_cls, alloc];
        msg_send![alloc, initWithData: ns_data, options: &*empty_opts]
    };

    let requests = NSArray::from_retained_slice(&[Retained::clone(&request)]);
    let mut err_ptr: *mut NSError = ptr::null_mut();

    // SAFETY: `performRequests:error:` executes synchronously on the calling thread and populates
    // `err_ptr` only when returning `NO`.
    let ok: Bool =
        unsafe { msg_send![&*handler, performRequests: &*requests, error: &mut err_ptr] };

    if !ok.as_bool() {
        let msg = unsafe {
            err_ptr.as_ref().map_or_else(
                || "unknown Vision error".into(),
                |e| e.localizedDescription().to_string(),
            )
        };
        return Err(OcrError::Backend(format!(
            "Apple Vision performRequests failed: {msg}"
        )));
    }

    // SAFETY: `results` returns `NSArray<VNRecognizedTextObservation *>` (or `nil`).
    let results: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![&*request, results] };
    // An empty array is a valid blank frame. Missing results cannot authorize export.
    let observations =
        results.ok_or_else(|| OcrError::Backend("Apple Vision returned no result array".into()))?;

    let count = observations.count();
    let mut lines = Vec::with_capacity(count);
    for idx in 0..count {
        let obs = observations.objectAtIndex(idx);
        if let Some(line) = extract_observation_line(&obs, img_w, img_h) {
            lines.push(line);
        }
    }

    let mut lines = merge_colinear_lines(lines);
    lines.sort_by_key(|line| (line.bbox.y, line.bbox.x));

    tracing::debug!(line_count = lines.len(), "OCR complete");
    Ok(OcrOutput { lines })
}

fn extract_observation_line(obs: &AnyObject, img_w: u32, img_h: u32) -> Option<TextLine> {
    // SAFETY: `topCandidates:` returns `NSArray<VNRecognizedText *>`.
    let candidates: Retained<NSArray<AnyObject>> = unsafe { msg_send![obs, topCandidates: 1usize] };
    let top = candidates.firstObject()?;

    // SAFETY: `string` returns `NSString *`; `boundingBox` returns normalized bottom-left `CGRect`.
    let ns_text: Retained<NSString> = unsafe { msg_send![&*top, string] };
    let obs_rect: CGRect = unsafe { msg_send![obs, boundingBox] };
    let full_text = ns_text.to_string();
    if full_text.trim().is_empty() {
        return None;
    }

    let fallback_line_box = vision_rect_to_bbox(obs_rect, img_w, img_h);
    let words = split_words_with_vision_boxes(&top, &full_text, fallback_line_box, img_w, img_h);
    if words.is_empty() {
        return None;
    }

    let line_bbox = words
        .iter()
        .map(|w| w.bbox)
        .reduce(BBox::union)
        .unwrap_or(fallback_line_box);

    Some(TextLine {
        words,
        bbox: line_bbox,
    })
}

/// Splits a recognized line string on whitespace and queries Apple Vision's exact UTF-16
/// `boundingBoxForRange:error:` for each word and each character so sub-word redaction
/// (`KEY=secret`, `postgres://user:pass@host`) stays pixel-exact.
fn split_words_with_vision_boxes(
    candidate: &AnyObject,
    full_text: &str,
    fallback_box: BBox,
    img_w: u32,
    img_h: u32,
) -> Vec<Word> {
    let mut words = Vec::new();
    let mut utf16_offset = 0usize;
    let mut iter = full_text.char_indices().peekable();

    while let Some(&(byte_start, ch)) = iter.peek() {
        if ch.is_whitespace() {
            utf16_offset += ch.len_utf16();
            iter.next();
            continue;
        }

        let word_utf16_start = utf16_offset;
        let mut word_byte_end = byte_start;
        let mut char_ranges: Vec<(usize, usize)> = Vec::new();

        while let Some(&(idx, c)) = iter.peek() {
            if c.is_whitespace() {
                break;
            }
            let c_u16_len = c.len_utf16();
            char_ranges.push((utf16_offset, c_u16_len));
            utf16_offset += c_u16_len;
            word_byte_end = idx + c.len_utf8();
            iter.next();
        }

        let word_utf16_len = utf16_offset - word_utf16_start;
        let word_text = &full_text[byte_start..word_byte_end];
        if word_text.is_empty() || word_utf16_len == 0 {
            continue;
        }

        let word_bbox = query_range_bbox(
            candidate,
            NSRange::new(word_utf16_start, word_utf16_len),
            img_w,
            img_h,
        )
        .unwrap_or(fallback_box);

        let mut char_boxes = Vec::with_capacity(char_ranges.len());
        let mut all_chars_ok = char_ranges.len() >= 2;
        if all_chars_ok {
            // Apple Vision `boundingBoxForRange:` can return token-wide boxes on unspaced URLs
            // or monospace strings. Verify single-char queries actually narrow below 70% of the
            // word width; otherwise leave `char_boxes` empty so `kakusu-core` uses exact
            // proportional character slicing.
            for &(loc, len) in &char_ranges {
                if let Some(cb) = query_range_bbox(candidate, NSRange::new(loc, len), img_w, img_h)
                    && (char_ranges.len() < 4 || cb.width * 10 <= word_bbox.width * 7)
                {
                    char_boxes.push(cb);
                } else {
                    all_chars_ok = false;
                    break;
                }
            }
        }
        if !all_chars_ok {
            char_boxes.clear();
        }

        words.push(Word {
            text: word_text.to_owned(),
            bbox: word_bbox,
            char_boxes,
        });
    }

    words
}

fn query_range_bbox(candidate: &AnyObject, range: NSRange, img_w: u32, img_h: u32) -> Option<BBox> {
    let mut err_ptr: *mut NSError = ptr::null_mut();
    // SAFETY: `boundingBoxForRange:error:` returns a nullable `VNRectangleObservation *`.
    let rect_obs: Option<Retained<AnyObject>> =
        unsafe { msg_send![candidate, boundingBoxForRange: range, error: &mut err_ptr] };
    let obs = rect_obs?;
    let cg_rect: CGRect = unsafe { msg_send![&*obs, boundingBox] };
    let bbox = vision_rect_to_bbox(cg_rect, img_w, img_h);
    (bbox.width > 0 && bbox.height > 0).then_some(bbox)
}

/// Converts a Vision normalized bottom-left `CGRect` (`[0.0..=1.0]`) into a top-left pixel [`BBox`].
pub(crate) fn vision_rect_to_bbox(rect: CGRect, img_w: u32, img_h: u32) -> BBox {
    const EPS: f64 = 1e-6;
    let wf = f64::from(img_w);
    let hf = f64::from(img_h);

    let left = (rect.origin.x * wf + EPS).floor().clamp(0.0, wf) as u32;
    let right = ((rect.origin.x + rect.size.width) * wf - EPS)
        .ceil()
        .clamp(0.0, wf) as u32;

    // Vision Y=0 is at the bottom edge of the image; flip to top-left pixel coordinates.
    let top_norm = 1.0 - (rect.origin.y + rect.size.height);
    let bottom_norm = 1.0 - rect.origin.y;
    let top = (top_norm * hf + EPS).floor().clamp(0.0, hf) as u32;
    let bottom = (bottom_norm * hf - EPS).ceil().clamp(0.0, hf) as u32;

    BBox::new(
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    )
}

#[cfg(test)]
mod tests {
    use image::RgbImage;
    use kakusu_core::{BBox, OcrBackend};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};

    use super::{AppleVisionBackend, vision_rect_to_bbox};

    #[test]
    fn vision_rect_flips_bottom_left_normalized_coords_to_top_left_pixels() {
        // Box covering left 25%..75%, top 10%..20% (so Vision bottom-left y = 0.80, h = 0.10)
        let cg = CGRect::new(CGPoint::new(0.25, 0.80), CGSize::new(0.50, 0.10));
        let bbox = vision_rect_to_bbox(cg, 1000, 500);
        assert_eq!(bbox, BBox::new(250, 50, 500, 50));
    }

    #[test]
    fn apple_vision_backend_initializes_and_handles_blank_image() {
        let backend = AppleVisionBackend::new().expect("Apple Vision available on macOS");
        assert_eq!(backend.name(), "apple-vision");
        let blank = RgbImage::new(64, 32);
        let out = backend
            .recognize(&blank)
            .expect("Vision OCR on blank image succeeds");
        assert_eq!(out.lines, Vec::new());
    }
}
