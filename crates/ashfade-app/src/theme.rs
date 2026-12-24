//! Monochrome Geist-inspired color system (Obsidian Dark default & Porcelain Light)
//! paired with sharp, high-contrast Geist semantic color scales.
//!
//! Architecture:
//! - ~92% pure achromatic shell (Geist Gray 1–10 + Background 1–2 + inverted primary CTA).
//! - ~8% surgical Geist semantic accents (Blue, Green, Red, Amber, Teal, Pink, Purple)
//!   applied purposefully to active switches, scanning optics, confirmation states,
//!   alerts, and secret classification chips.

#![allow(clippy::unreadable_literal)]

use ashfade_core::SecretKind;
use gpui::{BoxShadow, Hsla, point, px, rgb, rgba};
use serde::{Deserialize, Serialize};

/// Active UI theme mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemeMode {
    /// True obsidian carbon dark mode (default).
    #[default]
    Dark,
    /// Crisp gallery porcelain light mode.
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
    /// Primary workspace backdrop (`Geist Background 1`).
    pub(crate) bg_canvas: Hsla,
    /// Header, bottom bar, and drawer chrome (`Geist Background 2`).
    pub(crate) bg_chrome: Hsla,
    /// Resting card and control fill (`Geist Gray 1`).
    pub(crate) bg_surface: Hsla,
    /// Recessed track and code-specimen surface.
    pub(crate) bg_track: Hsla,
    /// Raised control and active segmented thumb fill.
    pub(crate) bg_elevated: Hsla,
    /// Translucent floating canvas HUD surface.
    pub(crate) bg_hud: Hsla,
    /// Hover surface fill (`Geist Gray 2`).
    pub(crate) bg_hover: Hsla,
    /// Active/pressed surface fill (`Geist Gray 3`).
    pub(crate) bg_active: Hsla,
    /// Subtle structural hairline (`Geist Gray 4`).
    pub(crate) border_subtle: Hsla,
    /// Default control border (`Geist Gray 5`).
    pub(crate) border_default: Hsla,
    /// Hover and active frame border (`Geist Gray 6`).
    pub(crate) border_strong: Hsla,
    /// Opening architectural grid hairline & intersection crosshair colors.
    pub(crate) grid_line: Hsla,
    pub(crate) grid_cross: Hsla,
    /// Primary ink (`Geist Gray 10`).
    pub(crate) text_primary: Hsla,
    /// Secondary ink (`Geist Gray 9`).
    pub(crate) text_secondary: Hsla,
    /// Tertiary metadata & quiet hints.
    pub(crate) text_muted: Hsla,
    /// High-contrast inverted monochrome primary CTA (`#EDEDED` dark / `#111111` light).
    pub(crate) cta_bg: Hsla,
    pub(crate) cta_hover: Hsla,
    pub(crate) cta_active: Hsla,
    pub(crate) cta_text: Hsla,
    /// Subtle monochrome highlight tint.
    pub(crate) soft_fill: Hsla,
    /// Geist Blue scale — focus rings, settings switches, scanning optics, active cards.
    pub(crate) blue: Hsla,
    pub(crate) blue_bg: Hsla,
    pub(crate) blue_border: Hsla,
    pub(crate) blue_text: Hsla,
    /// Geist Green scale — Auto-Watch live armed, Copied confirmation, Ready status.
    pub(crate) green: Hsla,
    pub(crate) green_bg: Hsla,
    pub(crate) green_border: Hsla,
    pub(crate) green_text: Hsla,
    /// Geist Red scale — critical keys, errors, scan failure.
    pub(crate) red: Hsla,
    pub(crate) red_bg: Hsla,
    pub(crate) red_border: Hsla,
    pub(crate) red_text: Hsla,
    /// Geist Amber scale — tokens, contextual `.env` secrets, manual review state.
    pub(crate) amber: Hsla,
    /// Geist Teal scale — network addresses, allowlisted domain suffixes.
    pub(crate) teal_bg: Hsla,
    pub(crate) teal_border: Hsla,
    pub(crate) teal_text: Hsla,
    /// Inactive liquid switch track & thumb tokens.
    pub(crate) switch_off_bg: Hsla,
    pub(crate) switch_off_thumb: Hsla,
    pub(crate) switch_on_thumb: Hsla,
    /// Disabled/skipped detection box tokens.
    pub(crate) disabled_box_border: Hsla,
    pub(crate) disabled_box_fill: Hsla,
    /// Translucent Geist-style shadow colors.
    pub(crate) shadow_subtle: Hsla,
    pub(crate) shadow_hud: Hsla,
    pub(crate) shadow_stage: Hsla,
    pub(crate) thumb_border: Hsla,
    pub(crate) rim_light: Hsla,
    pub(crate) rim_cta: Hsla,
    /// Keycap (`<kbd>`) tokens.
    pub(crate) kbd_bg: Hsla,
    pub(crate) kbd_border: Hsla,
    pub(crate) kbd_text: Hsla,
    pub(crate) kbd_on_cta_bg: Hsla,
    pub(crate) kbd_on_cta_border: Hsla,
    pub(crate) kbd_on_cta_text: Hsla,
    /// Backdrop scrim for slide-over sheet.
    pub(crate) backdrop_scrim: Hsla,
}

impl Palette {
    pub(crate) const fn is_dark(&self) -> bool {
        matches!(self.mode, ThemeMode::Dark)
    }

    pub(crate) fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_canvas: rgb(0x0a0a0a).into(),
            bg_chrome: rgb(0x0f0f0f).into(),
            bg_surface: rgb(0x141414).into(),
            bg_track: rgb(0x0c0c0c).into(),
            bg_elevated: rgb(0x1c1c1c).into(),
            bg_hud: rgba(0x121212ef).into(),
            bg_hover: rgb(0x232323).into(),
            bg_active: rgb(0x2a2a2a).into(),
            border_subtle: rgb(0x1f1f1f).into(),
            border_default: rgb(0x2b2b2b).into(),
            border_strong: rgb(0x404040).into(),
            grid_line: rgba(0xffff_ff0e).into(),
            grid_cross: rgba(0xffff_ff26).into(),
            text_primary: rgb(0xf5f5f5).into(),
            text_secondary: rgb(0xa1a1a1).into(),
            text_muted: rgb(0x6b6b6b).into(),
            cta_bg: rgb(0xf2f2f2).into(),
            cta_hover: rgb(0xffffff).into(),
            cta_active: rgb(0xd9d9d9).into(),
            cta_text: rgb(0x0a0a0a).into(),
            soft_fill: rgba(0xffffff0f).into(),
            blue: rgb(0x0091ff).into(),
            blue_bg: rgb(0x0a1c36).into(),
            blue_border: rgb(0x0f4488).into(),
            blue_text: rgb(0x52a8ff).into(),
            green: rgb(0x46a758).into(),
            green_bg: rgb(0x0d2414).into(),
            green_border: rgb(0x1e562c).into(),
            green_text: rgb(0x62c073).into(),
            red: rgb(0xe5484d).into(),
            red_bg: rgb(0x2b1216).into(),
            red_border: rgb(0x6d252d).into(),
            red_text: rgb(0xff6166).into(),
            amber: rgb(0xffb224).into(),
            teal_bg: rgb(0x092420).into(),
            teal_border: rgb(0x14574e).into(),
            teal_text: rgb(0x2dd4bf).into(),
            switch_off_bg: rgb(0x262626).into(),
            switch_off_thumb: rgb(0x8e8e8e).into(),
            switch_on_thumb: rgb(0xffffff).into(),
            disabled_box_border: rgba(0xa1a1a178).into(),
            disabled_box_fill: rgba(0x0a0a0a24).into(),
            shadow_subtle: rgba(0x00000055).into(),
            shadow_hud: rgba(0x00000078).into(),
            shadow_stage: rgba(0x00000099).into(),
            thumb_border: rgb(0x323232).into(),
            rim_light: rgba(0xffffff10).into(),
            rim_cta: rgba(0xffffff40).into(),
            kbd_bg: rgb(0x171717).into(),
            kbd_border: rgb(0x2e2e2e).into(),
            kbd_text: rgb(0x8f8f8f).into(),
            kbd_on_cta_bg: rgba(0x0a0a0a16).into(),
            kbd_on_cta_border: rgba(0x0a0a0a28).into(),
            kbd_on_cta_text: rgb(0x1f1f1f).into(),
            backdrop_scrim: rgba(0x00000068).into(),
        }
    }

    fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg_canvas: rgb(0xf7f7f7).into(),
            bg_chrome: rgb(0xffffff).into(),
            bg_surface: rgb(0xffffff).into(),
            bg_track: rgb(0xf0f0f0).into(),
            bg_elevated: rgb(0xffffff).into(),
            bg_hud: rgba(0xfffffff2).into(),
            bg_hover: rgb(0xf2f2f2).into(),
            bg_active: rgb(0xe8e8e8).into(),
            border_subtle: rgb(0xe8e8e8).into(),
            border_default: rgb(0xdadada).into(),
            border_strong: rgb(0xb8b8b8).into(),
            grid_line: rgba(0x0000_000c).into(),
            grid_cross: rgba(0x0000_0024).into(),
            text_primary: rgb(0x111111).into(),
            text_secondary: rgb(0x5c5c5c).into(),
            text_muted: rgb(0x8a8a8a).into(),
            cta_bg: rgb(0x111111).into(),
            cta_hover: rgb(0x242424).into(),
            cta_active: rgb(0x000000).into(),
            cta_text: rgb(0xffffff).into(),
            soft_fill: rgba(0x0000000a).into(),
            blue: rgb(0x0070f3).into(),
            blue_bg: rgb(0xedf5ff).into(),
            blue_border: rgb(0x99c9ff).into(),
            blue_text: rgb(0x005ecc).into(),
            green: rgb(0x297c3b).into(),
            green_bg: rgb(0xebf9ee).into(),
            green_border: rgb(0x9bd9aa).into(),
            green_text: rgb(0x1e632d).into(),
            red: rgb(0xd93036).into(),
            red_bg: rgb(0xfff0f0).into(),
            red_border: rgb(0xf5b5b8).into(),
            red_text: rgb(0xb91c22).into(),
            amber: rgb(0xd97706).into(),
            teal_bg: rgb(0xeafaf8).into(),
            teal_border: rgb(0x8ce0d6).into(),
            teal_text: rgb(0x0a6e65).into(),
            switch_off_bg: rgb(0xd8d8d8).into(),
            switch_off_thumb: rgb(0xffffff).into(),
            switch_on_thumb: rgb(0xffffff).into(),
            disabled_box_border: rgba(0x7373738c).into(),
            disabled_box_fill: rgba(0x73737314).into(),
            shadow_subtle: rgba(0x0000000f).into(),
            shadow_hud: rgba(0x00000018).into(),
            shadow_stage: rgba(0x0000001c).into(),
            thumb_border: rgb(0xd8d8d8).into(),
            rim_light: rgba(0xffffffcc).into(),
            rim_cta: rgba(0xffffff24).into(),
            kbd_bg: rgb(0xf4f4f4).into(),
            kbd_border: rgb(0xdcdcdc).into(),
            kbd_text: rgb(0x6e6e6e).into(),
            kbd_on_cta_bg: rgba(0xffffff1c).into(),
            kbd_on_cta_border: rgba(0xffffff2e).into(),
            kbd_on_cta_text: rgb(0xe5e5e5).into(),
            backdrop_scrim: rgba(0x0000002e).into(),
        }
    }

    /// Crisp Geist `material-small` elevation for active segmented thumbs and switch knobs.
    pub(crate) fn thumb_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_subtle,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.5),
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

    /// Whisper-subtle 1px top inset highlight for resting monochrome buttons.
    pub(crate) fn control_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_subtle,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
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

    /// Elevated primary CTA shadow (`material-small` + crisp top edge).
    pub(crate) fn primary_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_hud,
                offset: point(px(0.0), px(1.5)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: self.rim_cta,
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ]
    }

    /// Floating HUD & tooltip shadow (`Geist material-menu`).
    pub(crate) fn hud_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_hud,
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(18.0),
                spread_radius: px(-4.0),
                inset: false,
            },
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

    /// Deep architectural shadow for the hero slab, screenshot stage, and slide-over sheet.
    pub(crate) fn stage_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.shadow_stage,
                offset: point(px(0.0), px(18.0)),
                blur_radius: px(44.0),
                spread_radius: px(-12.0),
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

    /// Subtle dark contrast ring behind colored detection borders so outlines read sharply
    /// over both bright white pages and dark terminals.
    pub(crate) fn detection_box_shadows(selected: bool) -> Vec<BoxShadow> {
        if selected {
            vec![
                BoxShadow {
                    color: rgba(0x00000099).into(),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(1.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x00000048).into(),
                    offset: point(px(0.0), px(3.0)),
                    blur_radius: px(10.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ]
        } else {
            vec![BoxShadow {
                color: rgba(0x00000066).into(),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.75),
                inset: false,
            }]
        }
    }

    /// Returns sharp Geist semantic `(stroke, translucent_fill, chip_bg, chip_border, chip_text)`
    /// for a [`SecretKind`] using Geist's Dark & Light 10-step color scales.
    pub(crate) fn kind_colors(&self, kind: SecretKind) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
        let (stroke, fill, bg, border, text) = match (self.mode, kind) {
            // Geist Red — API keys & private keys
            (ThemeMode::Dark, SecretKind::ApiKey | SecretKind::PrivateKey) => {
                (0xe5484d, 0xe548_4d24, 0x2a1216, 0x6d252d, 0xff6166)
            }
            (ThemeMode::Light, SecretKind::ApiKey | SecretKind::PrivateKey) => {
                (0xd93036, 0xd930_361a, 0xfff0f0, 0xf5b5b8, 0xc81e24)
            }
            // Geist Amber — Auth tokens & .env secrets
            (ThemeMode::Dark, SecretKind::Token | SecretKind::EnvSecret) => {
                (0xffb224, 0xffb2_2422, 0x2b1b06, 0x66400a, 0xffb224)
            }
            (ThemeMode::Light, SecretKind::Token | SecretKind::EnvSecret) => {
                (0xd97706, 0xd977_061a, 0xfff8eb, 0xf5ce85, 0xa35300)
            }
            // Geist Pink — Financial cards/IBANs & Government IDs
            (ThemeMode::Dark, SecretKind::Financial | SecretKind::GovernmentId) => {
                (0xe93d82, 0xe93d_8224, 0x2b101c, 0x692041, 0xf75990)
            }
            (ThemeMode::Light, SecretKind::Financial | SecretKind::GovernmentId) => {
                (0xdb2777, 0xdb27_771a, 0xfff0f6, 0xf4b0cd, 0xbe185d)
            }
            // Geist Blue — Emails & phone numbers
            (ThemeMode::Dark, SecretKind::Email | SecretKind::Phone) => {
                (0x0091ff, 0x0091_ff24, 0x0a1c36, 0x0f4488, 0x52a8ff)
            }
            (ThemeMode::Light, SecretKind::Email | SecretKind::Phone) => {
                (0x0070f3, 0x0070_f318, 0xedf5ff, 0x99c9ff, 0x005ecc)
            }
            // Geist Teal — Network / IP / MAC addresses
            (ThemeMode::Dark, SecretKind::NetworkAddress) => {
                (0x0ac7b4, 0x0ac7_b422, 0x092420, 0x14574e, 0x2dd4bf)
            }
            (ThemeMode::Light, SecretKind::NetworkAddress) => {
                (0x0d9488, 0x0d94_8818, 0xeafaf8, 0x8ce0d6, 0x0a6e65)
            }
            // Geist Purple — QR codes
            (ThemeMode::Dark, SecretKind::QrCode) => {
                (0x9d5bd2, 0x9d5b_d226, 0x1f142b, 0x4e2b6e, 0xbf7af0)
            }
            (ThemeMode::Light, SecretKind::QrCode) => {
                (0x7e22ce, 0x7e22_ce18, 0xf6f0ff, 0xd2b3f7, 0x6b21a8)
            }
            // Geist Neutral — Host paths, high entropy, and manual regions
            (
                ThemeMode::Dark,
                SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual,
            ) => (0xa1a1a1, 0xffff_ff18, 0x1c1c1c, 0x3a3a3a, 0xe5e5e5),
            (
                ThemeMode::Light,
                SecretKind::HostPath | SecretKind::HighEntropy | SecretKind::Manual,
            ) => (0x525252, 0x0000_0012, 0xf4f4f4, 0xd4d4d4, 0x262626),
        };
        (
            rgb(stroke).into(),
            rgba(fill).into(),
            rgb(bg).into(),
            rgb(border).into(),
            rgb(text).into(),
        )
    }
}
