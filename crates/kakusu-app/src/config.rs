//! Plain TOML local configuration (`~/.config/kakusu/config.toml`).
//!
//! Writes only follow a preference change or a confirmed permanent exception.

use std::env;
use std::fs;
use std::io::Write;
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

#[cfg(target_os = "macos")]
impl OcrEngineKind {
    /// Returns `true` if this setting should use macOS Apple Vision on the current platform.
    pub(crate) fn prefers_apple_vision(self) -> bool {
        matches!(self, Self::Auto | Self::AppleVision)
            && kakusu_ocr::AppleVisionBackend::is_available()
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
    /// Automatically copy a successful paste scan if the clipboard is still current.
    pub(crate) auto_copy: bool,
    /// Opt-in tray watcher: automatically detects new screenshots on the clipboard, redacts them,
    /// and swaps the clean version back in before you paste.
    pub(crate) auto_watch: bool,
    /// Brief (< 400 ms) scanline sweep animation when detections appear.
    pub(crate) scan_animation: bool,
    /// Scan image pixels for QR codes (2FA TOTP, Wi-Fi credentials, auth links).
    pub(crate) detect_qr_codes: bool,
    /// Scan for axis-aligned 1D barcode patterns.
    pub(crate) detect_barcodes: bool,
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
            detect_barcodes: false,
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
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_else(|_| {
            // TOML diagnostics can include entire allowlist lines.
            tracing::warn!("invalid config.toml, using defaults");
            Self::default()
        })
    }

    /// Reports failure without logging TOML data. Newly created Unix files are private.
    pub(crate) fn save(&self) -> bool {
        let Some(path) = Self::config_path() else {
            return false;
        };
        if self.write_to(&path).is_err() {
            tracing::warn!("failed to save config.toml");
            return false;
        }
        true
    }

    fn write_to(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let serialized = toml::to_string_pretty(self)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)?.write_all(serialized.as_bytes())?;
        Ok(())
    }

    /// Do not leave an unsaved token in memory for the next preference write.
    pub(crate) fn save_exception(&mut self, value: &str, save: impl FnOnce(&Self) -> bool) -> bool {
        let mut next = self.clone();
        next.allowlist.allow_exact(value);
        if !save(&next) {
            return false;
        }
        *self = next;
        true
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
    fn failed_exception_write_preserves_the_active_allowlist() {
        let mut cfg = AppConfig::default();
        let value = "203.0.113.42";
        assert!(!cfg.save_exception(value, |_| false));
        assert_eq!(cfg, AppConfig::default());
        assert!(cfg.save_exception(value, |next| next.allowlist.is_allowed(value)));
        assert!(cfg.allowlist.is_allowed(value));
    }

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
