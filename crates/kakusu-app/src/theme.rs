//! Color palette and per-kind overlay tokens for Kakusu's dark-by-default UI.

#![allow(clippy::unreadable_literal)]

use gpui::{Hsla, rgb, rgba};
use kakusu_core::SecretKind;

/// Surface, text, and accent colors for the dark theme.
pub(crate) struct Theme;

impl Theme {
    pub(crate) fn bg_canvas() -> Hsla {
        rgb(0x0d0f12).into()
    }

    pub(crate) fn bg_surface() -> Hsla {
        rgb(0x14171c).into()
    }

    pub(crate) fn bg_elevated() -> Hsla {
        rgb(0x1c2129).into()
    }

    pub(crate) fn bg_hover() -> Hsla {
        rgb(0x242b36).into()
    }

    pub(crate) fn border_subtle() -> Hsla {
        rgb(0x262c36).into()
    }

    pub(crate) fn border_dashed() -> Hsla {
        rgb(0x323a47).into()
    }

    pub(crate) fn text_primary() -> Hsla {
        rgb(0xf2f4f8).into()
    }

    pub(crate) fn text_secondary() -> Hsla {
        rgb(0x94a0b3).into()
    }

    pub(crate) fn text_muted() -> Hsla {
        rgb(0x636e80).into()
    }

    pub(crate) fn accent() -> Hsla {
        rgb(0x38bdf8).into()
    }

    pub(crate) fn primary_btn_bg() -> Hsla {
        rgb(0x0ea5e9).into()
    }

    pub(crate) fn primary_btn_hover() -> Hsla {
        rgb(0x38bdf8).into()
    }

    pub(crate) fn primary_btn_text() -> Hsla {
        rgb(0x061018).into()
    }

    pub(crate) fn offline_badge_bg() -> Hsla {
        rgb(0x0f291e).into()
    }

    pub(crate) fn offline_badge_border() -> Hsla {
        rgb(0x1e5c40).into()
    }

    pub(crate) fn offline_badge_text() -> Hsla {
        rgb(0x4ade80).into()
    }

    pub(crate) fn warn_bg() -> Hsla {
        rgb(0x331b1d).into()
    }

    pub(crate) fn warn_border() -> Hsla {
        rgb(0x7f1d1d).into()
    }

    pub(crate) fn warn_text() -> Hsla {
        rgb(0xfca5a5).into()
    }

    /// Returns `(border_color, translucent_fill, chip_bg, chip_text)` for a [`SecretKind`].
    pub(crate) fn kind_colors(kind: SecretKind) -> (Hsla, Hsla, Hsla, Hsla) {
        match kind {
            SecretKind::ApiKey => (
                rgb(0xf59e0b).into(),
                rgba(0xf59e0b22).into(),
                rgb(0x451a03).into(),
                rgb(0xfde68a).into(),
            ),
            SecretKind::Token => (
                rgb(0xa855f7).into(),
                rgba(0xa855f722).into(),
                rgb(0x3b0764).into(),
                rgb(0xe9d5ff).into(),
            ),
            SecretKind::PrivateKey | SecretKind::Financial | SecretKind::GovernmentId => (
                rgb(0xf43f5e).into(),
                rgba(0xf43f5e24).into(),
                rgb(0x4c0519).into(),
                rgb(0xfecdd3).into(),
            ),
            SecretKind::EnvSecret => (
                rgb(0xf97316).into(),
                rgba(0xf9731622).into(),
                rgb(0x431407).into(),
                rgb(0xfed7aa).into(),
            ),
            SecretKind::Email | SecretKind::Phone => (
                rgb(0x38bdf8).into(),
                rgba(0x38bdf822).into(),
                rgb(0x082f49).into(),
                rgb(0xbae6fd).into(),
            ),
            SecretKind::NetworkAddress => (
                rgb(0x10b981).into(),
                rgba(0x10b98122).into(),
                rgb(0x022c22).into(),
                rgb(0xa7f3d0).into(),
            ),
            SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual => (
                rgb(0x94a3b8).into(),
                rgba(0x94a3b822).into(),
                rgb(0x1e293b).into(),
                rgb(0xe2e8f0).into(),
            ),
        }
    }

    pub(crate) fn disabled_box_border() -> Hsla {
        rgba(0x64748b80).into()
    }

    pub(crate) fn disabled_box_fill() -> Hsla {
        rgba(0x0f172a18).into()
    }
}
