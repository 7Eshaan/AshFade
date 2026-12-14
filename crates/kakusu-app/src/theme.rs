//! Dark (default) and Light theme palettes plus per-kind overlay colors.

#![allow(clippy::unreadable_literal)]

use gpui::{Hsla, rgb, rgba};
use kakusu_core::SecretKind;
use serde::{Deserialize, Serialize};

/// Active UI theme mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemeMode {
    /// Crisp dark theme (default).
    #[default]
    Dark,
    /// Clean high-contrast light theme.
    Light,
}

impl ThemeMode {
    pub(crate) const fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub(crate) const fn button_label(self) -> &'static str {
        match self {
            Self::Dark => "Light",
            Self::Light => "Dark",
        }
    }
}

/// Resolved color tokens for the current [`ThemeMode`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) bg_canvas: Hsla,
    pub(crate) bg_surface: Hsla,
    pub(crate) bg_elevated: Hsla,
    pub(crate) bg_hover: Hsla,
    pub(crate) border_subtle: Hsla,
    pub(crate) border_dashed: Hsla,
    pub(crate) text_primary: Hsla,
    pub(crate) text_secondary: Hsla,
    pub(crate) text_muted: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) accent_fill: Hsla,
    pub(crate) primary_btn_bg: Hsla,
    pub(crate) primary_btn_hover: Hsla,
    pub(crate) primary_btn_text: Hsla,
    pub(crate) offline_badge_bg: Hsla,
    pub(crate) offline_badge_border: Hsla,
    pub(crate) offline_badge_text: Hsla,
    pub(crate) warn_bg: Hsla,
    pub(crate) warn_border: Hsla,
    pub(crate) warn_text: Hsla,
    pub(crate) disabled_box_border: Hsla,
    pub(crate) disabled_box_fill: Hsla,
}

impl Palette {
    pub(crate) fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg_canvas: rgb(0x0d0f12).into(),
                bg_surface: rgb(0x14171c).into(),
                bg_elevated: rgb(0x1c2129).into(),
                bg_hover: rgb(0x242b36).into(),
                border_subtle: rgb(0x262c36).into(),
                border_dashed: rgb(0x323a47).into(),
                text_primary: rgb(0xf2f4f8).into(),
                text_secondary: rgb(0x94a0b3).into(),
                text_muted: rgb(0x636e80).into(),
                accent: rgb(0x38bdf8).into(),
                accent_fill: rgba(0x38bdf826).into(),
                primary_btn_bg: rgb(0x0ea5e9).into(),
                primary_btn_hover: rgb(0x38bdf8).into(),
                primary_btn_text: rgb(0x061018).into(),
                offline_badge_bg: rgb(0x0f291e).into(),
                offline_badge_border: rgb(0x1e5c40).into(),
                offline_badge_text: rgb(0x4ade80).into(),
                warn_bg: rgb(0x331b1d).into(),
                warn_border: rgb(0x7f1d1d).into(),
                warn_text: rgb(0xfca5a5).into(),
                disabled_box_border: rgba(0x64748b80).into(),
                disabled_box_fill: rgba(0x0f172a18).into(),
            },
            ThemeMode::Light => Self {
                bg_canvas: rgb(0xf1f5f9).into(),
                bg_surface: rgb(0xffffff).into(),
                bg_elevated: rgb(0xf8fafc).into(),
                bg_hover: rgb(0xe2e8f0).into(),
                border_subtle: rgb(0xcbd5e1).into(),
                border_dashed: rgb(0x94a3b8).into(),
                text_primary: rgb(0x0f172a).into(),
                text_secondary: rgb(0x475569).into(),
                text_muted: rgb(0x64748b).into(),
                accent: rgb(0x0284c7).into(),
                accent_fill: rgba(0x0284c722).into(),
                primary_btn_bg: rgb(0x0284c7).into(),
                primary_btn_hover: rgb(0x0369a1).into(),
                primary_btn_text: rgb(0xffffff).into(),
                offline_badge_bg: rgb(0xecfdf5).into(),
                offline_badge_border: rgb(0x6ee7b7).into(),
                offline_badge_text: rgb(0x047857).into(),
                warn_bg: rgb(0xfef2f2).into(),
                warn_border: rgb(0xfca5a5).into(),
                warn_text: rgb(0xb91c1c).into(),
                disabled_box_border: rgba(0x64748b99).into(),
                disabled_box_fill: rgba(0x94a3b820).into(),
            },
        }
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
            SecretKind::QrCode => (
                rgb(0xd946ef).into(),
                rgba(0xd946ef24).into(),
                rgb(0x4a044e).into(),
                rgb(0xf5d0fe).into(),
            ),
            SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual => (
                rgb(0x94a3b8).into(),
                rgba(0x94a3b822).into(),
                rgb(0x1e293b).into(),
                rgb(0xe2e8f0).into(),
            ),
        }
    }
}
