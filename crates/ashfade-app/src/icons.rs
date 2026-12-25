//! Embedded ISC-licensed Lucide vector icons and the original AshFade "Veiled Prism" brand mark.
//!
//! Served in-memory via [`AshFadeAssets`] (`gpui::AssetSource`) and rasterized directly
//! by GPUI 0.3's built-in GPU SVG atlas (`resvg`), yielding subpixel-crisp 1×/2×/3×
//! iconography on macOS, Windows, and Linux with zero runtime disk I/O and zero extra
//! dependencies in `Cargo.lock`.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, Result, SharedString, Svg, prelude::*, px, svg};

/// Static asset paths for all embedded SVG icons.
pub(crate) mod paths {
    pub(crate) const UNDO: &str = "icons/undo.svg";
    pub(crate) const REDO: &str = "icons/redo.svg";
    pub(crate) const CAPTURE: &str = "icons/capture.svg";
    pub(crate) const SUN: &str = "icons/sun.svg";
    pub(crate) const MOON: &str = "icons/moon.svg";
    pub(crate) const SLIDERS: &str = "icons/sliders.svg";
    pub(crate) const CLOSE: &str = "icons/close.svg";
    pub(crate) const COPY: &str = "icons/copy.svg";
    pub(crate) const CHECK: &str = "icons/check.svg";
    pub(crate) const DOWNLOAD: &str = "icons/download.svg";
    pub(crate) const CLIPBOARD: &str = "icons/clipboard.svg";
    pub(crate) const FOLDER: &str = "icons/folder.svg";
    pub(crate) const PLAY: &str = "icons/play.svg";
    pub(crate) const EYE: &str = "icons/eye.svg";
    pub(crate) const EYE_OFF: &str = "icons/eye-off.svg";
    pub(crate) const PLUS: &str = "icons/plus.svg";
    pub(crate) const MINUS: &str = "icons/minus.svg";
    pub(crate) const CHEVRON_LEFT: &str = "icons/chevron-left.svg";
    pub(crate) const CHEVRON_RIGHT: &str = "icons/chevron-right.svg";
    pub(crate) const ALERT: &str = "icons/alert.svg";
    pub(crate) const ARROW_RIGHT: &str = "icons/arrow-right.svg";
    pub(crate) const LOGO_FACET: &str = "icons/logo-facet.svg";
    pub(crate) const LOGO_LOUVERS: &str = "icons/logo-louvers.svg";
    pub(crate) const STYLE_BLUR: &str = "icons/style-blur.svg";
    pub(crate) const STYLE_PIXELATE: &str = "icons/style-pixelate.svg";
    pub(crate) const STYLE_SOLID: &str = "icons/style-solid.svg";
    pub(crate) const STYLE_LABEL: &str = "icons/style-label.svg";
}

/// Zero-I/O embedded [`AssetSource`] serving AshFade's vector iconography and brand mark.
pub(crate) struct AshFadeAssets;

impl AssetSource for AshFadeAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            paths::UNDO => Some(SVG_UNDO),
            paths::REDO => Some(SVG_REDO),
            paths::CAPTURE => Some(SVG_CAPTURE),
            paths::SUN => Some(SVG_SUN),
            paths::MOON => Some(SVG_MOON),
            paths::SLIDERS => Some(SVG_SLIDERS),
            paths::CLOSE => Some(SVG_CLOSE),
            paths::COPY => Some(SVG_COPY),
            paths::CHECK => Some(SVG_CHECK),
            paths::DOWNLOAD => Some(SVG_DOWNLOAD),
            paths::CLIPBOARD => Some(SVG_CLIPBOARD),
            paths::FOLDER => Some(SVG_FOLDER),
            paths::PLAY => Some(SVG_PLAY),
            paths::EYE => Some(SVG_EYE),
            paths::EYE_OFF => Some(SVG_EYE_OFF),
            paths::PLUS => Some(SVG_PLUS),
            paths::MINUS => Some(SVG_MINUS),
            paths::CHEVRON_LEFT => Some(SVG_CHEVRON_LEFT),
            paths::CHEVRON_RIGHT => Some(SVG_CHEVRON_RIGHT),
            paths::ALERT => Some(SVG_ALERT),
            paths::ARROW_RIGHT => Some(SVG_ARROW_RIGHT),
            paths::LOGO_FACET => Some(SVG_LOGO_FACET),
            paths::LOGO_LOUVERS => Some(SVG_LOGO_LOUVERS),
            paths::STYLE_BLUR => Some(SVG_STYLE_BLUR),
            paths::STYLE_PIXELATE => Some(SVG_STYLE_PIXELATE),
            paths::STYLE_SOLID => Some(SVG_STYLE_SOLID),
            paths::STYLE_LABEL => Some(SVG_STYLE_LABEL),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path.is_empty() || path == "icons" || path == "icons/" {
            Ok(vec![
                paths::UNDO.into(),
                paths::REDO.into(),
                paths::CAPTURE.into(),
                paths::SUN.into(),
                paths::MOON.into(),
                paths::SLIDERS.into(),
                paths::CLOSE.into(),
                paths::COPY.into(),
                paths::CHECK.into(),
                paths::DOWNLOAD.into(),
                paths::CLIPBOARD.into(),
                paths::FOLDER.into(),
                paths::PLAY.into(),
                paths::EYE.into(),
                paths::EYE_OFF.into(),
                paths::PLUS.into(),
                paths::MINUS.into(),
                paths::CHEVRON_LEFT.into(),
                paths::CHEVRON_RIGHT.into(),
                paths::ALERT.into(),
                paths::ARROW_RIGHT.into(),
                paths::LOGO_FACET.into(),
                paths::LOGO_LOUVERS.into(),
                paths::STYLE_BLUR.into(),
                paths::STYLE_PIXELATE.into(),
                paths::STYLE_SOLID.into(),
                paths::STYLE_LABEL.into(),
            ])
        } else {
            Ok(Vec::new())
        }
    }
}

/// Renders a crisp GPU-cached SVG icon tinted to `color` at `size_px × size_px`.
pub(crate) fn icon(path: &'static str, size_px: f32, color: Hsla) -> Svg {
    svg()
        .path(path)
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

// ---------------------------------------------------------------------------
// Embedded SVG definitions (explicit `#000000` strokes/fills for GPUI alpha mask)
// Icon geometry derived from Lucide Icons (ISC License — see `NOTICE`).
// ---------------------------------------------------------------------------

const SVG_UNDO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/></svg>"##;

const SVG_REDO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"/></svg>"##;

const SVG_CAPTURE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7V5a2 2 0 0 1 2-2h2"/><path d="M17 3h2a2 2 0 0 1 2 2v2"/><path d="M21 17v2a2 2 0 0 1-2 2h-2"/><path d="M7 21H5a2 2 0 0 1-2-2v-2"/><circle cx="12" cy="12" r="2.2"/></svg>"##;

const SVG_SUN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/></svg>"##;

const SVG_MOON: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"##;

const SVG_SLIDERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/></svg>"##;

const SVG_CLOSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"##;

const SVG_COPY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"##;

const SVG_CHECK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"##;

const SVG_DOWNLOAD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/></svg>"##;

const SVG_CLIPBOARD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/></svg>"##;

const SVG_FOLDER: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"##;

const SVG_PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#000000" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 4 20 12 6 20 6 4"/></svg>"##;

const SVG_EYE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/></svg>"##;

const SVG_EYE_OFF: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"/><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"/><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"/><path d="m2 2 20 20"/></svg>"##;

const SVG_PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>"##;

const SVG_MINUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/></svg>"##;

const SVG_CHEVRON_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"##;

const SVG_CHEVRON_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>"##;

const SVG_ALERT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><line x1="12" x2="12" y1="8" y2="12.5"/><line x1="12" x2="12.01" y1="16" y2="16"/></svg>"##;

const SVG_ARROW_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="m13 6 6 6-6 6"/></svg>"##;

/// Original AshFade "Veiled Prism" mark — Layer 1: solid upper-left revealed prism facet.
/// Zero letters, pure geometric silhouette expressing "half exposed, half redacted".
const SVG_LOGO_FACET: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><path d="M3.2 6.8A3.6 3.6 0 0 1 6.8 3.2h9.4c1.4 0 2.1 1.7 1.1 2.7L5.9 17.3c-1 1-2.7.3-2.7-1.1V6.8Z" fill="#000000"/></svg>"##;

/// Original AshFade "Veiled Prism" mark — Layer 2: three stepped precision redaction louvers.
const SVG_LOGO_LOUVERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><rect x="15.1" y="9.0" width="5.7" height="2.6" rx="1.3" fill="#000000"/><rect x="10.5" y="13.6" width="10.3" height="2.6" rx="1.3" fill="#000000"/><rect x="5.9" y="18.2" width="14.9" height="2.6" rx="1.3" fill="#000000"/></svg>"##;

/// Redaction style icon — Blur: concentric solid core, feathered middle ring, and 12-dash outer halo.
const SVG_STYLE_BLUR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><circle cx="12" cy="12" r="10.2" stroke="#000000" stroke-opacity="0.34" stroke-width="1.5" stroke-dasharray="2.45 2.89" stroke-linecap="round"/><circle cx="12" cy="12" r="6.8" stroke="#000000" stroke-opacity="0.65" stroke-width="1.8"/><circle cx="12" cy="12" r="3.2" fill="#000000"/></svg>"##;

/// Redaction style icon — Pixelate: 3×3 dithered rounded-square mosaic grid with stepped alpha weights.
const SVG_STYLE_PIXELATE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><rect x="2.5" y="2.5" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.95"/><rect x="9.4" y="2.5" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.45"/><rect x="16.3" y="2.5" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.80"/><rect x="2.5" y="9.4" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.35"/><rect x="9.4" y="9.4" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="1.0"/><rect x="16.3" y="9.4" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.50"/><rect x="2.5" y="16.3" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.75"/><rect x="9.4" y="16.3" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.40"/><rect x="16.3" y="16.3" width="5.2" height="5.2" rx="1.1" fill="#000000" fill-opacity="0.95"/></svg>"##;

/// Redaction style icon — Solid: crisp horizontal filled redaction bar.
const SVG_STYLE_SOLID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><rect x="2.2" y="6.6" width="19.6" height="10.8" rx="3.8" fill="#000000"/></svg>"##;

/// Redaction style icon — Label: rounded outline chip enclosing a centered redaction dash.
const SVG_STYLE_LABEL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none"><rect x="2.2" y="5.0" width="19.6" height="14.0" rx="4.2" stroke="#000000" stroke-width="2.0"/><rect x="7.4" y="10.9" width="9.2" height="2.2" rx="1.1" fill="#000000"/></svg>"##;

#[cfg(test)]
mod tests {
    use gpui::AssetSource;

    use super::AshFadeAssets;

    #[test]
    fn all_listed_svg_icons_load_valid_markup() {
        let assets = AshFadeAssets;
        let entries = assets.list("icons").expect("listing embedded icons");
        assert_eq!(entries.len(), 27);
        for path in entries {
            let bytes = assets
                .load(path.as_ref())
                .expect("loading embedded icon")
                .expect("icon bytes present");
            let text = std::str::from_utf8(&bytes).expect("valid utf-8 svg");
            assert!(
                text.starts_with("<svg") && text.ends_with("</svg>"),
                "malformed svg for {path}"
            );
        }
    }
}
