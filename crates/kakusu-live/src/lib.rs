//! Strict live redaction. Only the platform layer can access a raw capture surface.
//! A new source or policy always starts with an empty, fully covered timeline.

use kakusu_core::BBox;

mod policy;
pub use policy::*;
#[cfg(any(test, target_os = "macos"))]
mod analysis;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

/// Convert saved basis-point rectangles into outward-rounded source pixels.
/// Invalid saved regions black out the whole frame.
pub fn permanent(rect: BBox, w: u32, h: u32) -> BBox {
    if rect.right() > 10000 || rect.bottom() > 10000 || rect.width == 0 || rect.height == 0 {
        return BBox::new(0, 0, w, h);
    }
    let x = rect.x * w / 10000;
    let y = rect.y * h / 10000;
    BBox::new(
        x,
        y,
        (rect.right() * w).div_ceil(10000) - x,
        (rect.bottom() * h).div_ceil(10000) - y,
    )
}

#[cfg(test)]
mod tests;
