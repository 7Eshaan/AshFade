//! Irreversible pixel redaction styles.
//!
//! Plain blur or fine-grained pixelation can be inverted by deconvolution / Depix-style
//! attacks. Kakusu synthesizes replacement pixels from surrounding context and coarse
//! averages so original glyph shapes are destroyed before any cosmetic blur is applied.

use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};

use crate::detect::Detection;

/// Visual style used to render an irreversible redaction region.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactionStyle {
    /// Context-synthesized coarse fill followed by cosmetic blur (default).
    #[default]
    Blur,
    /// Large-cell coarse pixelation synthesized from surrounding background.
    Pixelate,
    /// Clean opaque solid bar.
    Solid,
    /// Clean chip displaying the secret category (e.g., `API KEY`, `EMAIL`).
    Label,
}

/// Applies all enabled `detections` irreversibly to `image` in place.
///
/// M0 provides the solid-bar baseline; full context-synthesized Blur, Pixelate,
/// Label, and the irreversibility property tests land in M1.
pub fn redact_in_place(image: &mut RgbImage, detections: &[Detection], _style: RedactionStyle) {
    let (width, height) = image.dimensions();
    for detection in detections.iter().filter(|d| d.enabled) {
        let x_start = detection.rect.x.min(width);
        let y_start = detection.rect.y.min(height);
        let x_end = detection.rect.right().min(width);
        let y_end = detection.rect.bottom().min(height);

        for y in y_start..y_end {
            for x in x_start..x_end {
                image.put_pixel(x, y, Rgb([20, 22, 26]));
            }
        }
    }
}
