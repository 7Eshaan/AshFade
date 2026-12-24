//! Embedded Vercel **Geist** and **Geist Mono** fonts (SIL Open Font License 1.1).
//!
//! Bundled statically via `include_bytes!` so AshFade renders identical Geist typography
//! across macOS, Windows, and Linux with zero runtime downloads or disk reads.

use std::borrow::Cow;

use gpui::App;

/// Primary UI sans-serif family name (`Geist`).
pub(crate) const SANS: &str = "Geist";

/// Monospace family name (`Geist Mono`) for shortcuts, code specimens, and numeric readouts.
pub(crate) const MONO: &str = "Geist Mono";

const EMBEDDED_FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Geist-Bold.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
    include_bytes!("../assets/fonts/GeistMono-SemiBold.ttf"),
];

/// Registers all embedded Geist Sans and Geist Mono static weights with GPUI's text system.
pub(crate) fn register(cx: &App) {
    let fonts = EMBEDDED_FONTS
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        tracing::warn!(?err, "failed to register embedded Geist fonts");
    }
}

#[cfg(test)]
mod tests {
    use super::EMBEDDED_FONTS;

    #[test]
    fn embedded_geist_fonts_have_valid_sfnt_headers() {
        assert_eq!(EMBEDDED_FONTS.len(), 7);
        for bytes in EMBEDDED_FONTS {
            assert!(bytes.len() > 32_000, "unexpectedly small font file");
            let tag = &bytes[0..4];
            assert!(
                tag == [0x00, 0x01, 0x00, 0x00] || tag == b"OTTO",
                "expected TrueType/OpenType header, got {tag:?}"
            );
        }
    }
}
