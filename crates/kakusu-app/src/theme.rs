//! Sumi Dark (default) and Washi Light architectural color systems.
//!
//! Design principles:
//! - 90–95% warm architectural neutrals (warm obsidian / Japanese washi paper; never pure `#000`
//!   or cold Tailwind slate).
//! - Single signature accent: Hanko Vermilion (`#E5482B` dark / `#C93B20` light), reserved for the
//!   primary action, seal emblem, scan beam, and active divider.
//! - Zero violet or lavender anywhere in the palette or semantic detection badges.
//! - Crisp 1px hairlines and theme-aware detection overlay chips.

#![allow(clippy::unreadable_literal)]

use gpui::{BoxShadow, Hsla, point, px, rgb, rgba};
use kakusu_core::SecretKind;
use serde::{Deserialize, Serialize};

/// Active UI theme mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemeMode {
    /// Warm obsidian architectural dark mode (default).
    #[default]
    Dark,
    /// Warm paper & carbon ink light mode.
    Light,
}

impl ThemeMode {
    pub(crate) const fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub(crate) const fn switch_icon_path(self) -> &'static str {
        match self {
            Self::Dark => crate::icons::paths::SUN,
            Self::Light => crate::icons::paths::MOON,
        }
    }
}

/// Resolved color and elevation tokens for the active [`ThemeMode`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) mode: ThemeMode,
    pub(crate) bg_canvas: Hsla,
    pub(crate) bg_chrome: Hsla,
    pub(crate) bg_surface: Hsla,
    pub(crate) bg_track: Hsla,
    pub(crate) bg_elevated: Hsla,
    pub(crate) bg_hud: Hsla,
    pub(crate) bg_hover: Hsla,
    pub(crate) bg_active: Hsla,
    pub(crate) border_subtle: Hsla,
    pub(crate) border_strong: Hsla,
    pub(crate) grid_dot: Hsla,
    pub(crate) text_primary: Hsla,
    pub(crate) text_secondary: Hsla,
    pub(crate) text_muted: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) accent_hover: Hsla,
    pub(crate) accent_active: Hsla,
    pub(crate) accent_fill: Hsla,
    pub(crate) accent_border: Hsla,
    pub(crate) accent_text: Hsla,
    pub(crate) jade: Hsla,
    pub(crate) jade_bg: Hsla,
    pub(crate) jade_border: Hsla,
    pub(crate) jade_text: Hsla,
    pub(crate) warn_bg: Hsla,
    pub(crate) warn_border: Hsla,
    pub(crate) warn_text: Hsla,
    pub(crate) disabled_box_border: Hsla,
    pub(crate) disabled_box_fill: Hsla,
    pub(crate) shadow_subtle: Hsla,
    pub(crate) shadow_stage: Hsla,
    pub(crate) thumb_border: Hsla,
    pub(crate) rim_light: Hsla,
    pub(crate) rim_accent: Hsla,
    pub(crate) kbd_bg: Hsla,
    pub(crate) kbd_border: Hsla,
    pub(crate) kbd_shadow: Hsla,
}

impl Palette {
    pub(crate) fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,
                bg_canvas: rgb(0x111110).into(),
                bg_chrome: rgb(0x161614).into(),
                bg_surface: rgb(0x1b1b18).into(),
                bg_track: rgb(0x121210).into(),
                bg_elevated: rgb(0x23231f).into(),
                bg_hud: rgba(0x161614eb).into(),
                bg_hover: rgb(0x2c2c27).into(),
                bg_active: rgb(0x191916).into(),
                border_subtle: rgb(0x282823).into(),
                border_strong: rgb(0x3b3b34).into(),
                grid_dot: rgb(0x262620).into(),
                text_primary: rgb(0xf3f1ec).into(),
                text_secondary: rgb(0xa8a499).into(),
                text_muted: rgb(0x726e65).into(),
                accent: rgb(0xe5482b).into(),
                accent_hover: rgb(0xf0573a).into(),
                accent_active: rgb(0xc83b21).into(),
                accent_fill: rgba(0xe5482b21).into(),
                accent_border: rgba(0xe5482b6b).into(),
                accent_text: rgb(0xfaf9f5).into(),
                jade: rgb(0x2e9e6b).into(),
                jade_bg: rgb(0x11241a).into(),
                jade_border: rgb(0x214d37).into(),
                jade_text: rgb(0x66d19e).into(),
                warn_bg: rgb(0x2b1613).into(),
                warn_border: rgb(0x6b281f).into(),
                warn_text: rgb(0xf49d8d).into(),
                disabled_box_border: rgba(0x8a877e80).into(),
                disabled_box_fill: rgba(0x16161420).into(),
                shadow_subtle: rgba(0x00000048).into(),
                shadow_stage: rgba(0x00000078).into(),
                thumb_border: rgb(0x383831).into(),
                rim_light: rgba(0xffffff12).into(),
                rim_accent: rgba(0xffffff30).into(),
                kbd_bg: rgb(0x1a1a17).into(),
                kbd_border: rgb(0x33332d).into(),
                kbd_shadow: rgba(0x0a0a09cc).into(),
            },
            ThemeMode::Light => Self {
                mode,
                bg_canvas: rgb(0xf3f1eb).into(),
                bg_chrome: rgb(0xfaf9f5).into(),
                bg_surface: rgb(0xffffff).into(),
                bg_track: rgb(0xeae7df).into(),
                bg_elevated: rgb(0xffffff).into(),
                bg_hud: rgba(0xfaf9f5f0).into(),
                bg_hover: rgb(0xf1eee7).into(),
                bg_active: rgb(0xe6e2d8).into(),
                border_subtle: rgb(0xdfdcd2).into(),
                border_strong: rgb(0xc6c1b4).into(),
                grid_dot: rgb(0xd5d1c6).into(),
                text_primary: rgb(0x161614).into(),
                text_secondary: rgb(0x57544c).into(),
                text_muted: rgb(0x858176).into(),
                accent: rgb(0xc93b20).into(),
                accent_hover: rgb(0xb43219).into(),
                accent_active: rgb(0x9b2913).into(),
                accent_fill: rgba(0xc93b2017).into(),
                accent_border: rgba(0xc93b2059).into(),
                accent_text: rgb(0xfaf9f5).into(),
                jade: rgb(0x1a7f52).into(),
                jade_bg: rgb(0xebf7f1).into(),
                jade_border: rgb(0x9bd6b9).into(),
                jade_text: rgb(0x13633f).into(),
                warn_bg: rgb(0xfdf0ed).into(),
                warn_border: rgb(0xeba99d).into(),
                warn_text: rgb(0xa62c17).into(),
                disabled_box_border: rgba(0x85817699).into(),
                disabled_box_fill: rgba(0x85817618).into(),
                shadow_subtle: rgba(0x16161414).into(),
                shadow_stage: rgba(0x16161420).into(),
                thumb_border: rgb(0xd5d0c4).into(),
                rim_light: rgba(0xffffffd8).into(),
                rim_accent: rgba(0xffffff38).into(),
                kbd_bg: rgb(0xf3f1eb).into(),
                kbd_border: rgb(0xd5d1c6).into(),
                kbd_shadow: rgba(0xd5d1c6cc).into(),
            },
        }
    }

    /// Crisp subtle elevation + 1px inner top specular rim for active segmented thumbs.
    pub(crate) fn thumb_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_subtle,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: self.rim_light,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ]
    }

    /// 1px inner top-edge specular rim for elevated chrome buttons & pills.
    pub(crate) fn control_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.rim_light,
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: true,
        }]
    }

    /// Elevated primary CTA shadow with crisp 1px top specular highlight.
    pub(crate) fn primary_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_subtle,
                offset: point(px(0.0), px(1.5)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: self.rim_accent,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ]
    }

    /// Subtle 1px bottom bevel for tactile `<kbd>` shortcut keycap pills.
    pub(crate) fn kbd_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.kbd_shadow,
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    /// Deep architectural frame shadow + subtle top rim for the screenshot stage and cards.
    pub(crate) fn stage_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_stage,
                offset: point(px(0.0), px(16.0)),
                blur_radius: px(40.0),
                spread_radius: px(-10.0),
                inset: false,
            },
            BoxShadow {
                color: self.shadow_subtle,
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(6.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: self.rim_light,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ]
    }

    /// Returns `(border, translucent_fill, chip_bg, chip_text)` for a [`SecretKind`].
    /// Strictly violet-free editorial palette tuned for high contrast in both themes.
    pub(crate) fn kind_colors(&self, kind: SecretKind) -> (Hsla, Hsla, Hsla, Hsla) {
        match (self.mode, kind) {
            // Vermilion: critical API keys & private cryptographic material
            (ThemeMode::Dark, SecretKind::ApiKey | SecretKind::PrivateKey) => (
                rgb(0xe5482b).into(),
                rgba(0xe5482b24).into(),
                rgb(0x3a140d).into(),
                rgb(0xfdc9be).into(),
            ),
            (ThemeMode::Light, SecretKind::ApiKey | SecretKind::PrivateKey) => (
                rgb(0xc93b20).into(),
                rgba(0xc93b201c).into(),
                rgb(0xc93b20).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Warm Ochre Amber: auth tokens & contextual .env secrets
            (ThemeMode::Dark, SecretKind::Token | SecretKind::EnvSecret) => (
                rgb(0xd98a2b).into(),
                rgba(0xd98a2b22).into(),
                rgb(0x36220a).into(),
                rgb(0xfde1b8).into(),
            ),
            (ThemeMode::Light, SecretKind::Token | SecretKind::EnvSecret) => (
                rgb(0xb86d14).into(),
                rgba(0xb86d141a).into(),
                rgb(0xb86d14).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Carmine Rose: financial cards/IBANs & government IDs
            (ThemeMode::Dark, SecretKind::Financial | SecretKind::GovernmentId) => (
                rgb(0xd94362).into(),
                rgba(0xd9436224).into(),
                rgb(0x3a111b).into(),
                rgb(0xfdc7d3).into(),
            ),
            (ThemeMode::Light, SecretKind::Financial | SecretKind::GovernmentId) => (
                rgb(0xbe2b4c).into(),
                rgba(0xbe2b4c1a).into(),
                rgb(0xbe2b4c).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Steel Cobalt: emails & phones
            (ThemeMode::Dark, SecretKind::Email | SecretKind::Phone) => (
                rgb(0x3d8bd6).into(),
                rgba(0x3d8bd622).into(),
                rgb(0x0f253b).into(),
                rgb(0xc7e2fc).into(),
            ),
            (ThemeMode::Light, SecretKind::Email | SecretKind::Phone) => (
                rgb(0x1f6bb3).into(),
                rgba(0x1f6bb31a).into(),
                rgb(0x1f6bb3).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Deep Jade: IP / MAC network addresses
            (ThemeMode::Dark, SecretKind::NetworkAddress) => (
                rgb(0x2e9e6b).into(),
                rgba(0x2e9e6b22).into(),
                rgb(0x0d291c).into(),
                rgb(0xb5edd1).into(),
            ),
            (ThemeMode::Light, SecretKind::NetworkAddress) => (
                rgb(0x1a7f52).into(),
                rgba(0x1a7f521a).into(),
                rgb(0x1a7f52).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Terracotta Coral: QR codes (zero violet/magenta)
            (ThemeMode::Dark, SecretKind::QrCode | SecretKind::Barcode) => (
                rgb(0xe05d44).into(),
                rgba(0xe05d4424).into(),
                rgb(0x3b1811).into(),
                rgb(0xfdd2c9).into(),
            ),
            (ThemeMode::Light, SecretKind::QrCode | SecretKind::Barcode) => (
                rgb(0xc2432b).into(),
                rgba(0xc2432b1c).into(),
                rgb(0xc2432b).into(),
                rgb(0xfaf9f5).into(),
            ),
            // Warm Stone: terminal paths, entropy, and manual boxes
            (
                ThemeMode::Dark,
                SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual,
            ) => (
                rgb(0x9a968b).into(),
                rgba(0x9a968b22).into(),
                rgb(0x272622).into(),
                rgb(0xe6e3da).into(),
            ),
            (
                ThemeMode::Light,
                SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual,
            ) => (
                rgb(0x5c5950).into(),
                rgba(0x5c595018).into(),
                rgb(0x3d3b35).into(),
                rgb(0xfaf9f5).into(),
            ),
        }
    }
}
