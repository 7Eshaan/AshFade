//! Color palette and spacing tokens for Kakusu's dark-by-default UI.

#![allow(clippy::unreadable_literal)]

use gpui::{Hsla, rgb};

/// Surface & accent colors for the dark theme.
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

    pub(crate) fn offline_badge_bg() -> Hsla {
        rgb(0x0f291e).into()
    }

    pub(crate) fn offline_badge_border() -> Hsla {
        rgb(0x1e5c40).into()
    }

    pub(crate) fn offline_badge_text() -> Hsla {
        rgb(0x4ade80).into()
    }
}
