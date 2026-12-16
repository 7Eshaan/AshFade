//! Plain TOML local configuration (`~/.config/kakusu/config.toml`).
//!
//! Disk writes occur **only** when the user explicitly toggles a preference; pasting
//! or copying screenshots never touches disk.

use std::env;
use std::fs;
use std::path::PathBuf;

use kakusu_core::{Allowlist, CustomRule, Preset, RedactionStyle, Region};
use serde::{Deserialize, Serialize};

use crate::theme::ThemeMode;

/// Offline OCR engine preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OcrEngineKind {
    /// Native macOS Apple Vision (Neural Engine) when available; pure-Rust `ocrs` elsewhere.
    #[default]
    Auto,
    /// Pure-Rust embedded `ocrs` + `rten` ONNX models (cross-platform).
    Ocrs,
    /// Native macOS Apple Vision (`VNRecognizeTextRequest`, Neural Engine).
    AppleVision,
}

impl OcrEngineKind {
    /// Returns `true` if this setting should use macOS Apple Vision on the current platform.
    pub(crate) fn prefers_apple_vision(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(self, Self::Auto | Self::AppleVision)
                && kakusu_ocr::AppleVisionBackend::is_available()
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = self;
            false
        }
    }
}

/// User preferences persisted in plain TOML.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AppConfig {
    /// Active redaction style (`blur`, `pixelate`, `solid`, `label`).
    pub(crate) style: RedactionStyle,
    /// Detection sensitivity preset (`minimal`, `balanced`, `paranoid`).
    pub(crate) preset: Preset,
    /// UI color scheme (`dark` by default, `light` optional).
    pub(crate) theme: ThemeMode,
    /// Offline OCR engine preference (`auto`, `apple_vision`, `ocrs`).
    pub(crate) ocr_engine: OcrEngineKind,
    /// Zero-click mode: automatically copy the clean image back to clipboard once detection finishes.
    pub(crate) auto_copy: bool,
    /// Opt-in tray watcher: automatically detects new screenshots on the clipboard, redacts them,
    /// and swaps the clean version back in before you paste.
    pub(crate) auto_watch: bool,
    /// Brief (< 400 ms) scanline sweep animation when detections appear.
    pub(crate) scan_animation: bool,
    /// Scan image pixels for QR codes (2FA TOTP, Wi-Fi credentials, auth links).
    pub(crate) detect_qr_codes: bool,
    /// Enabled regional PII packs (India, US, EU).
    pub(crate) regions: Vec<Region>,
    /// Pixel padding around detected secret boxes.
    pub(crate) padding_px: u32,
    /// Exact tokens and domains that should never be redacted.
    pub(crate) allowlist: Allowlist,
    /// User-defined custom regex rules loaded from TOML.
    pub(crate) custom_rules: Vec<CustomRule>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            style: RedactionStyle::Blur,
            preset: Preset::Balanced,
            theme: ThemeMode::Dark,
            ocr_engine: OcrEngineKind::Auto,
            auto_copy: false,
            auto_watch: false,
            scan_animation: true,
            detect_qr_codes: true,
            regions: Vec::new(),
            padding_px: 4,
            allowlist: Allowlist::default(),
            custom_rules: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Resolves the platform-appropriate config file path without external path crates.
    pub(crate) fn config_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        let base = env::var_os("APPDATA").map(PathBuf::from);

        #[cfg(not(target_os = "windows"))]
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));

        base.map(|dir| dir.join("kakusu").join("config.toml"))
    }

    /// Loads config from disk if present; falls back cleanly to [`AppConfig::default`].
    pub(crate) fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        match fs::read_to_string(&path) {
            Ok(raw) => match toml::from_str::<Self>(&raw) {
                Ok(cfg) => cfg,
                Err(err) => {
                    tracing::warn!(?path, ?err, "invalid config.toml; using defaults");
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    /// Persists the current config to disk when the user changes a preference.
    pub(crate) fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            tracing::warn!(?parent, ?err, "failed to create config directory");
            return;
        }
        match toml::to_string_pretty(self) {
            Ok(serialized) => {
                if let Err(err) = fs::write(&path, serialized) {
                    tracing::warn!(?path, ?err, "failed to write config.toml");
                }
            }
            Err(err) => tracing::warn!(?err, "failed to serialize config"),
        }
    }

    /// Best-effort default directory for native Open/Save dialogs.
    pub(crate) fn default_dialog_dir() -> PathBuf {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .map_or_else(
                || PathBuf::from("."),
                |home| {
                    let desktop = home.join("Desktop");
                    if desktop.is_dir() { desktop } else { home }
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::AppConfig;
    use crate::theme::ThemeMode;
    use kakusu_core::{Preset, RedactionStyle, Region};

    #[test]
    fn toml_round_trip_preserves_preferences() {
        let cfg = AppConfig {
            style: RedactionStyle::Label,
            preset: Preset::Paranoid,
            theme: ThemeMode::Light,
            auto_copy: true,
            regions: vec![Region::India, Region::Us],
            padding_px: 6,
            ..Default::default()
        };
        let encoded = toml::to_string_pretty(&cfg).expect("serialize toml");
        let decoded: AppConfig = toml::from_str(&encoded).expect("deserialize toml");
        assert_eq!(cfg, decoded);
    }
}
