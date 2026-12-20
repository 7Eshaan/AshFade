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
    /// Unreadable preferences must never be overwritten by unrelated edits.
    #[serde(skip)]
    pub(crate) invalid_file: bool,
    /// Live Shield preferences, independent of one-shot capture.
    #[cfg(target_os = "macos")]
    pub(crate) live: crate::live::Preferences,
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
            #[cfg(target_os = "macos")]
            live: crate::live::Preferences::default(),
            invalid_file: false,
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

    pub(crate) fn load() -> Self {
        Self::config_path()
            .as_deref()
            .and_then(Self::load_from)
            .unwrap_or_else(|| {
                tracing::warn!("Cannot verify config.toml. Saving and Shield disabled.");
                Self {
                    invalid_file: true,
                    ..Self::default()
                }
            })
    }

    fn load_from(path: &std::path::Path) -> Option<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => {
                return Some(Self::default());
            }
            Err(_) => return None,
        };
        let parsed: Self = toml::from_str(&raw).ok()?;
        #[cfg(target_os = "macos")]
        {
            let fields: toml::Table = toml::from_str(&raw).ok()?;
            if !kakusu_live::complete(&raw) || !parsed.live.valid() {
                return None;
            }
            if !fields.contains_key("live") {
                if raw
                    .trim_start_matches('\u{feff}')
                    .trim_start()
                    .starts_with("# Kakusu preferences")
                    || fields.is_empty()
                {
                    return None;
                }
                // A pre-Shield file may be a hand-written subset of screenshot
                // settings. Keep those, but never infer consent to broadcast.
                let mut legacy = parsed;
                legacy.live.review_required = true;
                return Some(legacy);
            }
        }
        Some(parsed)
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
        anyhow::ensure!(!self.invalid_file, "Repair preferences first");
        let serialized = toml::to_string_pretty(self)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Only an explicit preference write stages a private replacement.
        // A crash before rename leaves the verified file intact.
        let staging = path.with_extension(format!("toml.{}.pending", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&staging)?;
        let result = (|| -> std::io::Result<()> {
            writeln!(file, "# Kakusu preferences v1")?;
            file.write_all(serialized.as_bytes())?;
            writeln!(file, "\n# End Kakusu preferences")?;
            file.sync_all()?;
            drop(file);
            fs::rename(&staging, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&staging);
        }
        result?;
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

    #[cfg(target_os = "macos")]
    #[test]
    fn bad_or_interrupted_preferences_cannot_reset_or_replace_policy() {
        let base = std::env::temp_dir().join(format!("kakusu-pref-{}", std::process::id()));
        std::fs::create_dir(&base).unwrap();
        let path = base.join("config.toml");
        let mut cfg = AppConfig::load_from(&path).unwrap();
        std::fs::write(&path, "padding_px=12").unwrap();
        let legacy = AppConfig::load_from(&path).unwrap();
        assert!(legacy.live.review_required);
        assert_eq!(legacy.padding_px, 12);
        cfg.live.only = "org.fake.Test".to_owned();
        cfg.live
            .regions
            .push(kakusu_core::BBox::new(1, 1, 900, 400));
        cfg.write_to(&path).unwrap();
        assert_eq!(AppConfig::load_from(&path).unwrap(), cfg);
        let valid = std::fs::read_to_string(&path).unwrap();
        let staging = path.with_extension(format!("toml.{}.pending", std::process::id()));
        std::fs::write(&staging, "interrupted").unwrap();
        assert!(AppConfig::default().write_to(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), valid);
        std::fs::remove_file(staging).unwrap();
        for invalid in [
            "",
            "[live]",
            "[live]\nonly='org.fake.Test'",
            "bad=[",
            valid.split("# End").next().unwrap(),
            &format!("  {}", valid.split("# End").next().unwrap()),
            "# Kakusu preferences v1\nstyle='blur' # End Kakusu preferences",
            "  # Kakusu preferences v1\nstyle='blur'\n# End Kakusu preferences",
        ] {
            std::fs::write(&path, invalid).unwrap();
            assert!(AppConfig::load_from(&path).is_none());
            let locked = AppConfig {
                invalid_file: true,
                ..AppConfig::default()
            };
            assert!(locked.write_to(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(base).unwrap();
    }
}
