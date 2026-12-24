//! OCR backend trait and geometric text primitives.

use image::RgbImage;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Axis-aligned bounding box in pixel coordinates relative to the top-left of the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BBox {
    /// Left edge in pixels.
    pub x: u32,
    /// Top edge in pixels.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl BBox {
    /// Creates a new bounding box.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Right edge (`x + width`), saturating on overflow.
    pub const fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// Bottom edge (`y + height`), saturating on overflow.
    pub const fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// Returns a new box expanded by `pad` pixels on all sides, clamped to `(max_w, max_h)`.
    #[must_use]
    pub const fn padded(self, pad: u32, max_w: u32, max_h: u32) -> Self {
        let x1 = self.x.saturating_sub(pad);
        let y1 = self.y.saturating_sub(pad);
        let x2 = self.right().saturating_add(pad);
        let x2 = if x2 > max_w { max_w } else { x2 };
        let y2 = self.bottom().saturating_add(pad);
        let y2 = if y2 > max_h { max_h } else { y2 };
        Self {
            x: x1,
            y: y1,
            width: x2.saturating_sub(x1),
            height: y2.saturating_sub(y1),
        }
    }

    /// Returns the smallest bounding box enclosing both `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        let x1 = if self.x < other.x { self.x } else { other.x };
        let y1 = if self.y < other.y { self.y } else { other.y };
        let r1 = self.right();
        let r2 = other.right();
        let x2 = if r1 > r2 { r1 } else { r2 };
        let b1 = self.bottom();
        let b2 = other.bottom();
        let y2 = if b1 > b2 { b1 } else { b2 };
        Self {
            x: x1,
            y: y1,
            width: x2.saturating_sub(x1),
            height: y2.saturating_sub(y1),
        }
    }
}

/// A single word recognized by an OCR backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// Recognized UTF-8 text of the word.
    pub text: String,
    /// Bounding box in original image coordinates.
    pub bbox: BBox,
    /// Optional per-character bounding boxes (in the same order as `text.chars()`).
    /// When populated by backends such as `ocrs`, sub-word redaction uses exact glyph boxes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub char_boxes: Vec<BBox>,
}

impl Word {
    /// Convenience constructor for a word without per-character boxes.
    pub fn new(text: impl Into<String>, bbox: BBox) -> Self {
        Self {
            text: text.into(),
            bbox,
            char_boxes: Vec::new(),
        }
    }
}

/// A line of recognized words in reading order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLine {
    /// Words belonging to this line, ordered left-to-right.
    pub words: Vec<Word>,
    /// Bounding box covering the full line.
    pub bbox: BBox,
}

/// Complete OCR output for an input image.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcrOutput {
    /// Lines recovered from the image in reading order.
    pub lines: Vec<TextLine>,
}

/// Errors that can occur during OCR execution.
#[derive(Debug, Error)]
pub enum OcrError {
    /// The underlying OCR engine failed to initialize or run inference.
    #[error("OCR backend failure: {0}")]
    Backend(String),
}

/// Abstraction over interchangeable OCR engines (e.g., `ocrs`, `PaddleOCR`, OS OCR, or test mocks).
pub trait OcrBackend: Send + Sync {
    /// Human-readable backend name for diagnostics and benchmarks.
    fn name(&self) -> &'static str;

    /// Runs text detection and recognition on an RGB image.
    fn recognize(&self, image: &RgbImage) -> Result<OcrOutput, OcrError>;
}

#[cfg(test)]
mod tests {
    use super::BBox;

    #[test]
    fn bbox_padding_clamps_to_image_bounds() {
        let b = BBox::new(2, 3, 10, 8);
        assert_eq!(b.padded(5, 15, 12), BBox::new(0, 0, 15, 12));
    }

    #[test]
    fn bbox_union_encloses_both_boxes() {
        let a = BBox::new(10, 20, 30, 10);
        let b = BBox::new(25, 15, 25, 25);
        assert_eq!(a.union(b), BBox::new(10, 15, 40, 25));
    }
}
