//! Hardened HTTPS-only release transport backed by OS `curl`.
//!
//! Using the system `curl` binary only on explicit user action keeps `Cargo.lock`
//! free of HTTP/TLS networking crates (`deny.toml`) and preserves 0 open network
//! sockets during normal app and CLI operation.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

use crate::verify::{parse_release_tag, validate_release_filename};

/// Canonical GitHub repository (`owner/name`) hosting official AshFade releases.
pub const GITHUB_REPO: &str = "7Eshaan/AshFade";

/// Maximum accepted byte size for `SHA256SUMS.txt` and `SHA256SUMS.txt.sig` (64 KiB).
pub const MAX_METADATA_BYTES: u64 = 64 * 1024;

/// Maximum accepted byte size for a single release archive (100 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;

/// Returns the HTTPS GitHub Releases URL for a specific tag (or the latest releases page).
pub fn release_page_url(tag: Option<&str>) -> String {
    match tag {
        Some(tag) if parse_release_tag(tag).is_ok() => {
            format!("https://github.com/{GITHUB_REPO}/releases/tag/{tag}")
        }
        _ => format!("https://github.com/{GITHUB_REPO}/releases/latest"),
    }
}

/// Abstract release host used to decouple update verification and staging from live networking
/// in tests.
pub trait ReleaseSource {
    /// Resolves the latest stable release tag (e.g. `"v0.8.0"`).
    fn latest_tag(&self) -> Result<String>;

    /// Fetches a small text/signature artifact (bounded by `max_bytes`).
    fn fetch_bytes(&self, tag: &str, filename: &str, max_bytes: u64) -> Result<Vec<u8>>;

    /// Downloads a larger release archive directly to `dest` (bounded by `max_bytes`).
    fn download_to_file(
        &self,
        tag: &str,
        filename: &str,
        dest: &Path,
        max_bytes: u64,
    ) -> Result<()>;
}

/// Production [`ReleaseSource`] fetching strictly over HTTPS via the OS `curl` binary.
#[derive(Debug, Default, Clone, Copy)]
pub struct GitHubCurlSource;

impl GitHubCurlSource {
    fn curl_command() -> Command {
        #[cfg(target_os = "windows")]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut c = Command::new("curl.exe");
            c.creation_flags(CREATE_NO_WINDOW);
            c
        };
        #[cfg(not(target_os = "windows"))]
        let mut cmd = Command::new("curl");

        cmd.args([
            "--disable",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "15",
        ]);
        cmd
    }

    fn download_url(tag: &str, filename: &str) -> Result<String> {
        let _ = parse_release_tag(tag)?;
        validate_release_filename(filename)?;
        Ok(format!(
            "https://github.com/{GITHUB_REPO}/releases/download/{tag}/{filename}"
        ))
    }

    fn extract_tag_from_redirect_url(effective_url: &str) -> Result<String> {
        let expected_prefix = format!("https://github.com/{GITHUB_REPO}/releases/tag/");
        let trimmed = effective_url.trim();
        let rest = trimmed
            .strip_prefix(&expected_prefix)
            .ok_or_else(|| anyhow!("could not determine latest AshFade release tag from GitHub"))?;
        let tag = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let _ = parse_release_tag(tag)?;
        Ok(tag.to_owned())
    }
}

impl ReleaseSource for GitHubCurlSource {
    fn latest_tag(&self) -> Result<String> {
        let null_sink = if cfg!(target_os = "windows") {
            "NUL"
        } else {
            "/dev/null"
        };
        let url = format!("https://github.com/{GITHUB_REPO}/releases/latest");
        let output = Self::curl_command()
            .args([
                "--max-time",
                "20",
                "-I",
                "-o",
                null_sink,
                "-w",
                "%{url_effective}",
                &url,
            ])
            .output()
            .context("could not launch system `curl` to check GitHub Releases")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            if detail.is_empty() {
                bail!("GitHub update check failed (exit {})", output.status);
            }
            bail!("GitHub update check failed: {detail}");
        }

        let effective_url =
            String::from_utf8(output.stdout).context("GitHub redirect URL was not valid UTF-8")?;
        Self::extract_tag_from_redirect_url(&effective_url)
    }

    fn fetch_bytes(&self, tag: &str, filename: &str, max_bytes: u64) -> Result<Vec<u8>> {
        let url = Self::download_url(tag, filename)?;
        let output = Self::curl_command()
            .args([
                "--max-time",
                "25",
                "--max-filesize",
                &max_bytes.to_string(),
                &url,
            ])
            .output()
            .with_context(|| format!("could not launch system `curl` to fetch {filename}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            if detail.is_empty() {
                bail!("failed to fetch {filename} from GitHub Releases");
            }
            bail!("failed to fetch {filename}: {detail}");
        }

        if output.stdout.len() as u64 > max_bytes {
            bail!("{filename} exceeded maximum allowed size ({max_bytes} bytes)");
        }
        Ok(output.stdout)
    }

    fn download_to_file(
        &self,
        tag: &str,
        filename: &str,
        dest: &Path,
        max_bytes: u64,
    ) -> Result<()> {
        let url = Self::download_url(tag, filename)?;
        let output = Self::curl_command()
            .args([
                "--max-time",
                "180",
                "--max-filesize",
                &max_bytes.to_string(),
                "-o",
            ])
            .arg(dest)
            .arg(&url)
            .output()
            .with_context(|| format!("could not launch system `curl` to download {filename}"))?;

        if !output.status.success() {
            let _ = fs::remove_file(dest);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            if detail.is_empty() {
                bail!("failed to download {filename} from GitHub Releases");
            }
            bail!("failed to download {filename}: {detail}");
        }

        let meta = fs::metadata(dest)
            .with_context(|| format!("reading downloaded file metadata {}", dest.display()))?;
        if meta.len() > max_bytes {
            let _ = fs::remove_file(dest);
            bail!("{filename} exceeded maximum allowed size ({max_bytes} bytes)");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_url_parsing_requires_official_repo_and_valid_tag() {
        assert_eq!(
            GitHubCurlSource::extract_tag_from_redirect_url(
                "https://github.com/7Eshaan/AshFade/releases/tag/v0.8.0\n"
            )
            .unwrap(),
            "v0.8.0"
        );
        assert!(
            GitHubCurlSource::extract_tag_from_redirect_url(
                "https://github.com/7Eshaan/AshFade/releases"
            )
            .is_err()
        );
        assert!(
            GitHubCurlSource::extract_tag_from_redirect_url(
                "https://evil.example/7Eshaan/AshFade/releases/tag/v0.8.0"
            )
            .is_err()
        );
        assert!(
            GitHubCurlSource::extract_tag_from_redirect_url(
                "http://github.com/7Eshaan/AshFade/releases/tag/v0.8.0"
            )
            .is_err()
        );
    }

    #[test]
    fn release_page_url_falls_back_cleanly_for_untrusted_tags() {
        assert_eq!(
            release_page_url(Some("v0.8.0")),
            "https://github.com/7Eshaan/AshFade/releases/tag/v0.8.0"
        );
        assert_eq!(
            release_page_url(Some("../bad")),
            "https://github.com/7Eshaan/AshFade/releases/latest"
        );
        assert_eq!(
            release_page_url(None),
            "https://github.com/7Eshaan/AshFade/releases/latest"
        );
    }
}
