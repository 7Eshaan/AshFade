//! Plain TOML local configuration (`~/.config/kakusu/config.toml`).
//!
//! Writes only follow a preference change or a confirmed permanent exception.

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kakusu_core::{Allowlist, CustomRule, Preset, RedactionStyle, Region};
use serde::{Deserialize, Serialize};

use crate::theme::ThemeMode;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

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
    /// Set when an existing config.toml could not be read or parsed so we never clobber it.
    #[serde(skip)]
    pub(crate) invalid_file: bool,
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
            invalid_file: false,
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
        let base = env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());

        #[cfg(not(target_os = "windows"))]
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));

        base.map(|dir| dir.join("kakusu").join("config.toml"))
    }

    pub(crate) fn load() -> Self {
        Self::config_path()
            .as_deref()
            .and_then(Self::load_from)
            .unwrap_or_else(|| {
                tracing::warn!(
                    "Could not parse config.toml; using defaults without overwriting it."
                );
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
        toml::from_str(&raw).ok()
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
        anyhow::ensure!(!self.invalid_file, "Repair config.toml before saving");
        let serialized = toml::to_string_pretty(self)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let staging = path.with_extension(format!("toml.{}.{seq}.pending", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&staging)?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(serialized.as_bytes())?;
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

    #[test]
    fn legacy_and_hand_edited_toml_loads_and_malformed_file_is_not_clobbered() {
        let base = std::env::temp_dir().join(format!("kakusu-pref-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&base);
        let path = base.join("config.toml");

        // Missing file loads defaults cleanly.
        let _ = std::fs::remove_file(&path);
        assert_eq!(AppConfig::load_from(&path), Some(AppConfig::default()));

        // Hand-edited subset & legacy v0.4.0 `[live]` / `detect_barcodes` fields load seamlessly.
        std::fs::write(
            &path,
            "padding_px = 12\ndetect_barcodes = true\n[live]\nonly = 'org.fake.Test'\n",
        )
        .unwrap();
        let legacy = AppConfig::load_from(&path).unwrap();
        assert_eq!(legacy.padding_px, 12);

        // Saving persists cleanly and round-trips.
        legacy.write_to(&path).unwrap();
        assert_eq!(AppConfig::load_from(&path), Some(legacy));

        // Malformed TOML refuses overwrite when `invalid_file` is set.
        std::fs::write(&path, "bad = [").unwrap();
        assert!(AppConfig::load_from(&path).is_none());
        let locked = AppConfig {
            invalid_file: true,
            ..AppConfig::default()
        };
        assert!(locked.write_to(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bad = [");

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&base);
    }
}
