//! Manual, Ed25519-signed release updater for AshFade.
//!
//! Privacy & supply-chain invariants:
//! - **Zero networking crates** in `Cargo.lock`: invokes OS `curl` strictly over HTTPS when
//!   the user explicitly triggers a check or install.
//! - **Zero background traffic**: never checks on startup or on a timer.
//! - **Fail-closed verification**: automatic installation requires a configured Ed25519
//!   public key (`release-public-key.hex`), a valid signature (`SHA256SUMS.txt.sig`) over
//!   the exact `SHA256SUMS.txt` bytes, a matching SHA-256 digest for the target archive,
//!   and a strictly newer stable `SemVer` version (`latest > current`).

#![forbid(unsafe_code)]

mod install;
mod transport;
mod verify;

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use semver::Version;

pub use install::{
    BinaryRole, InstallCapability, InstallTarget, InstalledUpdate, archive_filename,
    cleanup_previous_update_artifacts, current_target_triple, detect_install_capability,
    spawn_relaunch_after_exit,
};
pub use transport::{
    GITHUB_REPO, GitHubCurlSource, MAX_ARCHIVE_BYTES, MAX_METADATA_BYTES, ReleaseSource,
    release_page_url,
};
pub use verify::{
    RELEASE_PUBLIC_KEY_RAW, embedded_public_key, lookup_sha256_entry, parse_public_key_file,
    parse_release_tag, validate_release_filename, verify_checksums_signature, verify_file_sha256,
};

/// Result of comparing the installed version against the latest GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Installed version is equal to or newer than the latest published release.
    UpToDate,
    /// A strictly newer stable release is available.
    Available,
}

/// Complete report produced by [`check_for_updates`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheck {
    /// Currently running AshFade version.
    pub current: Version,
    /// Latest stable published version on GitHub Releases.
    pub latest: Version,
    /// Canonical release tag (e.g. `"v0.8.0"`).
    pub latest_tag: String,
    /// Whether an update is available.
    pub status: UpdateStatus,
    /// Direct HTTPS URL to the GitHub Release page.
    pub release_url: String,
    /// Whether an Ed25519 verifying public key is embedded in this build.
    pub signing_configured: bool,
    /// Whether this installation can be replaced atomically in place.
    pub install_capability: InstallCapability,
}

impl UpdateCheck {
    /// Returns `true` when one-click verified in-place installation is ready to run.
    pub const fn can_auto_install(&self) -> bool {
        matches!(self.status, UpdateStatus::Available)
            && self.signing_configured
            && matches!(self.install_capability, InstallCapability::CanInstall(_))
    }

    /// Explains why one-click installation is disabled when an update is available.
    pub fn install_unavailable_reason(&self) -> Option<&str> {
        if !matches!(self.status, UpdateStatus::Available) {
            return None;
        }
        if !self.signing_configured {
            return Some(
                "Release signing key is not configured in this build — download manually from GitHub Releases.",
            );
        }
        match &self.install_capability {
            InstallCapability::CanInstall(_) => None,
            InstallCapability::Unavailable(reason) => Some(reason.as_str()),
        }
    }
}

/// Checks GitHub Releases (explicit user action only) and evaluates local install eligibility.
pub fn check_for_updates(
    current_version: &str,
    current_exe: &Path,
    role: BinaryRole,
) -> Result<UpdateCheck> {
    check_for_updates_with_source(
        current_version,
        current_exe,
        role,
        &GitHubCurlSource,
        embedded_public_key().is_some(),
    )
}

/// Testable variant of [`check_for_updates`] accepting an injected [`ReleaseSource`].
pub fn check_for_updates_with_source(
    current_version: &str,
    current_exe: &Path,
    role: BinaryRole,
    source: &dyn ReleaseSource,
    signing_configured: bool,
) -> Result<UpdateCheck> {
    let current = Version::parse(current_version)
        .with_context(|| format!("invalid current version: {current_version}"))?;
    let latest_tag = source.latest_tag()?;
    let latest = parse_release_tag(&latest_tag)?;
    let status = if latest > current {
        UpdateStatus::Available
    } else {
        UpdateStatus::UpToDate
    };
    let release_url = release_page_url(Some(&latest_tag));
    let install_capability = detect_install_capability(current_exe, role);

    Ok(UpdateCheck {
        current,
        latest,
        latest_tag,
        status,
        release_url,
        signing_configured,
        install_capability,
    })
}

/// Downloads, cryptographically verifies (Ed25519 + SHA-256), and atomically installs `tag`
/// into `target`.
pub fn download_and_install(
    current_version: &str,
    tag: &str,
    target: &InstallTarget,
) -> Result<InstalledUpdate> {
    let public_key = embedded_public_key().ok_or_else(|| {
        anyhow!(
            "automatic installation requires an embedded Ed25519 release signing key; \
             run `cargo xtask keygen` for signed releases or download manually from GitHub Releases"
        )
    })?;
    let target_triple = current_target_triple()
        .ok_or_else(|| anyhow!("no prebuilt release archive exists for this architecture"))?;
    download_and_install_with(
        current_version,
        tag,
        target_triple,
        target,
        &GitHubCurlSource,
        &public_key,
    )
}

/// Testable core of [`download_and_install`] accepting an injected [`ReleaseSource`] and key.
pub fn download_and_install_with(
    current_version: &str,
    tag: &str,
    target_triple: &str,
    target: &InstallTarget,
    source: &dyn ReleaseSource,
    public_key: &[u8; 32],
) -> Result<InstalledUpdate> {
    let current = Version::parse(current_version)
        .with_context(|| format!("invalid current version: {current_version}"))?;
    let next_version = parse_release_tag(tag)?;
    if next_version <= current {
        bail!("refusing to install {tag}: target version must be strictly newer than v{current}");
    }

    // 1. Fetch checksum manifest and detached Ed25519 signature, then verify signature FIRST.
    let sums_bytes = source.fetch_bytes(tag, "SHA256SUMS.txt", MAX_METADATA_BYTES)?;
    let sig_bytes = source.fetch_bytes(tag, "SHA256SUMS.txt.sig", MAX_METADATA_BYTES)?;
    let sig_text = String::from_utf8(sig_bytes).context("SHA256SUMS.txt.sig is not valid UTF-8")?;
    verify_checksums_signature(&sums_bytes, &sig_text, public_key)?;

    // 2. Look up the exact target archive digest inside the now-authenticated manifest.
    let sums_text = String::from_utf8(sums_bytes).context("SHA256SUMS.txt is not valid UTF-8")?;
    let archive_name = archive_filename(tag, target_triple);
    let expected_sha256 = lookup_sha256_entry(&sums_text, &archive_name)?;

    // 3. Stage download inside target's parent directory (guaranteed same filesystem for swap).
    let staging_parent = target.staging_parent()?;
    let stage_dir = install::StageDir::create_in(staging_parent)?;
    let archive_path = stage_dir.path().join(&archive_name);
    source.download_to_file(tag, &archive_name, &archive_path, MAX_ARCHIVE_BYTES)?;

    // 4. Verify archive SHA-256 before touching `tar` or any installed binary.
    let archive_sha256 = verify_file_sha256(&archive_path, &expected_sha256)?;

    // 5. Extract and atomically swap into place.
    install::apply_verified_archive(
        &archive_path,
        stage_dir.path(),
        tag,
        next_version,
        target_triple,
        archive_sha256,
        target,
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    struct LocalDirSource {
        tag: String,
        dir: PathBuf,
    }

    impl ReleaseSource for LocalDirSource {
        fn latest_tag(&self) -> Result<String> {
            Ok(self.tag.clone())
        }

        fn fetch_bytes(&self, _tag: &str, filename: &str, max_bytes: u64) -> Result<Vec<u8>> {
            let bytes = fs::read(self.dir.join(filename))?;
            if bytes.len() as u64 > max_bytes {
                bail!("file too large");
            }
            Ok(bytes)
        }

        fn download_to_file(
            &self,
            _tag: &str,
            filename: &str,
            dest: &Path,
            max_bytes: u64,
        ) -> Result<()> {
            let bytes = self.fetch_bytes("", filename, max_bytes)?;
            fs::write(dest, bytes)?;
            Ok(())
        }
    }

    #[test]
    fn check_reports_up_to_date_and_unsigned_available_cleanly() {
        let sandbox =
            std::env::temp_dir().join(format!("ashfade-updater-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&sandbox);
        fs::create_dir_all(&sandbox).unwrap();
        let exe = sandbox.join("ashfade-app");
        fs::write(&exe, b"stub").unwrap();

        let source = LocalDirSource {
            tag: "v0.8.0".into(),
            dir: sandbox.clone(),
        };

        let same =
            check_for_updates_with_source("0.8.0", &exe, BinaryRole::App, &source, true).unwrap();
        assert_eq!(same.status, UpdateStatus::UpToDate);
        assert!(!same.can_auto_install());

        let unsigned =
            check_for_updates_with_source("0.7.0", &exe, BinaryRole::App, &source, false).unwrap();
        assert_eq!(unsigned.status, UpdateStatus::Available);
        assert!(!unsigned.can_auto_install());
        assert!(unsigned.install_unavailable_reason().is_some());

        let _ = fs::remove_dir_all(&sandbox);
    }

    #[cfg(unix)]
    fn build_signed_unix_release(
        release_dir: &Path,
        tag: &str,
        triple: &str,
        kp: &ed25519_compact::KeyPair,
        app_payload: &[u8],
        cli_payload: &[u8],
    ) {
        use std::process::Command;

        use sha2::{Digest, Sha256};

        let stage_name = format!("ashfade-{tag}-{triple}");
        let stage_dir = release_dir.join(&stage_name);
        fs::create_dir_all(&stage_dir).unwrap();
        fs::write(stage_dir.join("ashfade-app"), app_payload).unwrap();
        fs::write(stage_dir.join("ashfade"), cli_payload).unwrap();

        let archive_name = archive_filename(tag, triple);
        let status = Command::new("tar")
            .args(["-C"])
            .arg(release_dir)
            .args(["-czf"])
            .arg(release_dir.join(&archive_name))
            .arg(&stage_name)
            .status()
            .unwrap();
        assert!(status.success());

        let archive_bytes = fs::read(release_dir.join(&archive_name)).unwrap();
        let digest = hex::encode(Sha256::digest(&archive_bytes));
        let sums = format!("{digest}  {archive_name}\n");
        let sig = hex::encode(kp.sk.sign(sums.as_bytes(), None).as_ref());

        fs::write(release_dir.join("SHA256SUMS.txt"), sums).unwrap();
        fs::write(release_dir.join("SHA256SUMS.txt.sig"), format!("{sig}\n")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn signed_update_installs_atomically_and_rejects_tampering_and_downgrades() {
        use ed25519_compact::KeyPair;
        let sandbox =
            std::env::temp_dir().join(format!("ashfade-updater-e2e-{}", std::process::id()));
        let _ = fs::remove_dir_all(&sandbox);
        let release_dir = sandbox.join("release");
        let install_dir = sandbox.join("bin");
        fs::create_dir_all(&release_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        let installed_app = install_dir.join("ashfade-app");
        let installed_cli = install_dir.join("ashfade");
        fs::write(&installed_app, b"old-app").unwrap();
        fs::write(&installed_cli, b"old-cli").unwrap();

        let kp = KeyPair::generate();
        let pk: [u8; 32] = *kp.pk;
        let triple = "x86_64-unknown-linux-gnu";
        build_signed_unix_release(
            &release_dir,
            "v0.8.0",
            triple,
            &kp,
            b"new-app-v0.8.0",
            b"new-cli-v0.8.0",
        );

        let source = LocalDirSource {
            tag: "v0.8.0".into(),
            dir: release_dir.clone(),
        };

        // 1. Check reports update available & installable.
        let check =
            check_for_updates_with_source("0.7.0", &installed_app, BinaryRole::App, &source, true)
                .unwrap();
        assert_eq!(check.status, UpdateStatus::Available);
        assert!(check.can_auto_install());
        let InstallCapability::CanInstall(target) = check.install_capability else {
            panic!("expected writable install target");
        };

        // 2. Downgrade / same-version is strictly rejected before touching disk.
        assert!(
            download_and_install_with("0.8.0", "v0.8.0", triple, &target, &source, &pk).is_err()
        );
        assert!(
            download_and_install_with("0.9.0", "v0.8.0", triple, &target, &source, &pk).is_err()
        );

        // 3. Wrong public key is strictly rejected without modifying installed binaries.
        let wrong_pk: [u8; 32] = *KeyPair::generate().pk;
        assert!(
            download_and_install_with("0.7.0", "v0.8.0", triple, &target, &source, &wrong_pk)
                .is_err()
        );
        assert_eq!(fs::read(&installed_app).unwrap(), b"old-app");

        // 4. Tampered archive fails SHA-256 verification without touching installed binaries.
        let archive_path = release_dir.join(archive_filename("v0.8.0", triple));
        let good_archive = fs::read(&archive_path).unwrap();
        let mut corrupt = good_archive.clone();
        corrupt.push(0x42);
        fs::write(&archive_path, &corrupt).unwrap();
        assert!(
            download_and_install_with("0.7.0", "v0.8.0", triple, &target, &source, &pk).is_err()
        );
        assert_eq!(fs::read(&installed_app).unwrap(), b"old-app");
        fs::write(&archive_path, &good_archive).unwrap();

        // 5. Valid signed archive replaces both `ashfade-app` and sibling `ashfade` atomically.
        let installed =
            download_and_install_with("0.7.0", "v0.8.0", triple, &target, &source, &pk).unwrap();
        assert_eq!(installed.version, Version::new(0, 8, 0));
        assert_eq!(fs::read(&installed_app).unwrap(), b"new-app-v0.8.0");
        assert_eq!(fs::read(&installed_cli).unwrap(), b"new-cli-v0.8.0");
        assert_eq!(installed.updated_paths.len(), 2);

        let _ = fs::remove_dir_all(&sandbox);
    }
}
