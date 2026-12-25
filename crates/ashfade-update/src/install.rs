//! OS-specific install-target detection, atomic staging/swap, rollback, and detached relaunch.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use semver::Version;

static STAGE_NONCE: AtomicU64 = AtomicU64::new(1);

/// Which AshFade executable is performing the update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryRole {
    /// The GPUI desktop application (`AshFade.app` or `ashfade-app`).
    App,
    /// The portable command-line tool (`ashfade`).
    Cli,
}

/// Concrete writable installation target eligible for atomic in-place replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// macOS application bundle (`AshFade.app`) verified via `dev.ashfade.app` bundle ID.
    MacOsBundle {
        /// Path to the `.app` directory (e.g. `/Applications/AshFade.app`).
        bundle_path: PathBuf,
    },
    /// Standalone executable on macOS, Linux, or Windows (e.g. `~/.local/bin/ashfade-app`).
    StandaloneBinary {
        /// Path to the currently running executable.
        exe_path: PathBuf,
        /// Whether this executable is the desktop app or CLI.
        role: BinaryRole,
    },
}

impl InstallTarget {
    /// Directory containing the target bundle or executable (used for same-filesystem staging).
    pub fn staging_parent(&self) -> Result<&Path> {
        let path = match self {
            Self::MacOsBundle { bundle_path } => bundle_path.as_path(),
            Self::StandaloneBinary { exe_path, .. } => exe_path.as_path(),
        };
        path.parent()
            .ok_or_else(|| anyhow!("install target has no parent directory"))
    }
}

/// Whether the current installation supports one-click in-place replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallCapability {
    /// Installation is writable and safe to update atomically.
    CanInstall(InstallTarget),
    /// Check-only mode (dev build, package-manager install, unsupported arch, or read-only dir).
    Unavailable(String),
}

/// Result returned after a verified release archive has been atomically installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledUpdate {
    /// Installed semantic version.
    pub version: Version,
    /// Release tag installed (e.g. `"v0.8.0"`).
    pub tag: String,
    /// Verified SHA-256 hex digest of the release archive.
    pub archive_sha256: String,
    /// Target replaced (used by [`spawn_relaunch_after_exit`]).
    pub target: InstallTarget,
    /// Every installed bundle or executable path updated during this operation.
    pub updated_paths: Vec<PathBuf>,
}

/// Returns the official release target triple for the compiled platform, if prebuilt binaries ship.
pub const fn current_target_triple() -> Option<&'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("aarch64-apple-darwin")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("x86_64-apple-darwin")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some("x86_64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("x86_64-pc-windows-msvc")
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        None
    }
}

/// Returns the expected release archive filename for `tag` and `target_triple`.
pub fn archive_filename(tag: &str, target_triple: &str) -> String {
    if target_triple.contains("windows") {
        format!("ashfade-{tag}-{target_triple}.zip")
    } else {
        format!("ashfade-{tag}-{target_triple}.tar.gz")
    }
}

/// Inspects `current_exe` to determine whether AshFade can safely replace itself in place.
pub fn detect_install_capability(current_exe: &Path, role: BinaryRole) -> InstallCapability {
    if current_target_triple().is_none() {
        return InstallCapability::Unavailable(
            "No prebuilt release archive for this CPU architecture — download or build from source."
                .into(),
        );
    }
    detect_install_capability_for_os(current_exe, role)
}

fn detect_install_capability_for_os(current_exe: &Path, role: BinaryRole) -> InstallCapability {
    let resolved = fs::canonicalize(current_exe).unwrap_or_else(|_| current_exe.to_path_buf());
    let norm = resolved.to_string_lossy().replace('\\', "/");

    if is_cargo_target_path(&norm) {
        return InstallCapability::Unavailable(
            "Running from a local Cargo build — update with git/cargo or install a release build."
                .into(),
        );
    }

    if cfg!(target_os = "macos")
        && (norm.starts_with("/opt/homebrew/")
            || norm.starts_with("/usr/local/Cellar/")
            || norm.starts_with("/usr/local/Caskroom/"))
    {
        return InstallCapability::Unavailable(
            "Managed by Homebrew — update via `brew upgrade`.".into(),
        );
    }

    if cfg!(target_os = "linux")
        && (norm.starts_with("/usr/bin/")
            || norm.starts_with("/usr/lib/")
            || norm.starts_with("/snap/")
            || norm.starts_with("/app/"))
    {
        return InstallCapability::Unavailable(
            "Managed by a system package manager — update via your package manager.".into(),
        );
    }

    if cfg!(target_os = "macos")
        && role == BinaryRole::App
        && let Some(bundle_path) = detect_macos_bundle(&resolved)
    {
        if !is_verified_ashfade_bundle(&bundle_path) {
            return InstallCapability::Unavailable(
                "App bundle metadata did not match dev.ashfade.app — update manually from GitHub Releases."
                    .into(),
            );
        }
        let Some(parent) = bundle_path.parent() else {
            return InstallCapability::Unavailable("App bundle has no parent directory.".into());
        };
        if !probe_dir_writable(parent) {
            return InstallCapability::Unavailable(format!(
                "{} is not writable — download the release DMG or run install.sh.",
                parent.display()
            ));
        }
        return InstallCapability::CanInstall(InstallTarget::MacOsBundle { bundle_path });
    }

    let Some(parent) = resolved.parent() else {
        return InstallCapability::Unavailable("Executable has no parent directory.".into());
    };
    if !probe_dir_writable(parent) {
        return InstallCapability::Unavailable(format!(
            "{} is not writable — download the update from GitHub Releases.",
            parent.display()
        ));
    }
    InstallCapability::CanInstall(InstallTarget::StandaloneBinary {
        exe_path: resolved,
        role,
    })
}

fn is_cargo_target_path(normalized_path: &str) -> bool {
    normalized_path.contains("/target/debug/")
        || normalized_path.contains("/target/release/")
        || normalized_path.contains("/target/aarch64-apple-darwin/")
        || normalized_path.contains("/target/x86_64-apple-darwin/")
        || normalized_path.contains("/target/x86_64-unknown-linux-gnu/")
        || normalized_path.contains("/target/x86_64-pc-windows-msvc/")
}

fn detect_macos_bundle(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    if bundle_dir.extension()? != "app" {
        return None;
    }
    Some(bundle_dir.to_path_buf())
}

fn is_verified_ashfade_bundle(bundle_path: &Path) -> bool {
    if bundle_path.is_symlink() || !bundle_path.is_dir() {
        return false;
    }
    let plist_path = bundle_path.join("Contents/Info.plist");
    let exe_path = bundle_path.join("Contents/MacOS/AshFade");
    let Ok(plist) = fs::read_to_string(plist_path) else {
        return false;
    };
    plist.contains("<string>dev.ashfade.app</string>") && exe_path.is_file()
}

fn probe_dir_writable(dir: &Path) -> bool {
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(
        ".ashfade-write-probe.{}.{nonce}",
        std::process::id()
    ));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// RAII staging directory created on the same filesystem as the install target.
pub(crate) struct StageDir {
    path: PathBuf,
}

impl StageDir {
    pub(crate) fn create_in(parent: &Path) -> Result<Self> {
        let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".ashfade-update-stage.{}.{nonce}",
            std::process::id()
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .with_context(|| {
                    format!("creating private update staging dir {}", path.display())
                })?;
        }
        #[cfg(not(unix))]
        {
            fs::create_dir(&path).with_context(|| {
                format!("creating private update staging dir {}", path.display())
            })?;
        }
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StageDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Extracts a verified release archive into `extract_dir` and replaces `target` atomically.
pub(crate) fn apply_verified_archive(
    archive_path: &Path,
    stage_dir: &Path,
    tag: &str,
    version: Version,
    target_triple: &str,
    archive_sha256: String,
    target: &InstallTarget,
) -> Result<InstalledUpdate> {
    let extract_dir = stage_dir.join("extracted");
    fs::create_dir(&extract_dir).context("creating archive extraction directory")?;
    extract_archive(archive_path, &extract_dir, target_triple)?;

    let expected_stage_name = format!("ashfade-{tag}-{target_triple}");
    let extracted_root = ensure_inside_root(&extract_dir, &extract_dir.join(&expected_stage_name))?;
    if !extracted_root.is_dir() {
        bail!("release archive missing expected directory {expected_stage_name}");
    }

    let mut updated_paths = Vec::new();
    match target {
        InstallTarget::MacOsBundle { bundle_path } => {
            let new_bundle =
                ensure_inside_root(&extracted_root, &extracted_root.join("AshFade.app"))?;
            if !is_verified_ashfade_bundle(&new_bundle) {
                bail!("downloaded archive does not contain a valid AshFade.app bundle");
            }
            swap_directory_atomically(&new_bundle, bundle_path)?;
            updated_paths.push(bundle_path.clone());
        }
        InstallTarget::StandaloneBinary { exe_path, role } => {
            let is_win = target_triple.contains("windows");
            let (primary_name, sibling_name) = match (*role, is_win) {
                (BinaryRole::App, false) => ("ashfade-app", "ashfade"),
                (BinaryRole::Cli, false) => ("ashfade", "ashfade-app"),
                (BinaryRole::App, true) => ("ashfade-app.exe", "ashfade.exe"),
                (BinaryRole::Cli, true) => ("ashfade.exe", "ashfade-app.exe"),
            };

            let new_primary =
                ensure_inside_root(&extracted_root, &extracted_root.join(primary_name))?;
            if !new_primary.is_file() {
                bail!("downloaded archive missing {primary_name}");
            }
            swap_binary_atomically(&new_primary, exe_path)?;
            updated_paths.push(exe_path.clone());

            // Also update the sibling AshFade binary when both live in the same install folder.
            if let Some(parent) = exe_path.parent() {
                let sibling_dst = parent.join(sibling_name);
                if sibling_dst != *exe_path
                    && sibling_dst
                        .symlink_metadata()
                        .is_ok_and(|meta| meta.file_type().is_file())
                    && let Ok(new_sibling) =
                        ensure_inside_root(&extracted_root, &extracted_root.join(sibling_name))
                    && new_sibling.is_file()
                    && swap_binary_atomically(&new_sibling, &sibling_dst).is_ok()
                {
                    updated_paths.push(sibling_dst);
                }
            }

            // When updating via `ashfade update` on macOS, refresh a writable `AshFade.app` too.
            #[cfg(target_os = "macos")]
            if *role == BinaryRole::Cli
                && let Ok(new_bundle) =
                    ensure_inside_root(&extracted_root, &extracted_root.join("AshFade.app"))
                && is_verified_ashfade_bundle(&new_bundle)
                && let Some(app_bundle) = find_writable_macos_app_bundle()
                && swap_directory_atomically(&new_bundle, &app_bundle).is_ok()
            {
                updated_paths.push(app_bundle);
            }
        }
    }

    Ok(InstalledUpdate {
        version,
        tag: tag.to_owned(),
        archive_sha256,
        target: target.clone(),
        updated_paths,
    })
}

#[cfg(target_os = "macos")]
fn find_writable_macos_app_bundle() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("/Applications/AshFade.app")];
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("Applications/AshFade.app"));
    }
    candidates.into_iter().find(|bundle| {
        is_verified_ashfade_bundle(bundle) && bundle.parent().is_some_and(probe_dir_writable)
    })
}

fn extract_archive(archive_path: &Path, extract_dir: &Path, target_triple: &str) -> Result<()> {
    if target_triple.contains("windows") {
        extract_zip(archive_path, extract_dir)
    } else {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive_path)
            .arg("-C")
            .arg(extract_dir)
            .status()
            .context("could not run `tar` to extract release archive")?;
        if !status.success() {
            bail!("`tar` failed while extracting release archive ({status})");
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn extract_zip(archive_path: &Path, extract_dir: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if let Ok(status) = Command::new("tar.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(extract_dir)
        .status()
        && status.success()
    {
        return Ok(());
    }

    let status = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Expand-Archive -LiteralPath $env:ASHFADE_ZIP_SRC -DestinationPath $env:ASHFADE_ZIP_DST -Force",
        ])
        .env("ASHFADE_ZIP_SRC", archive_path)
        .env("ASHFADE_ZIP_DST", extract_dir)
        .status()
        .context("could not extract Windows release zip archive")?;
    if !status.success() {
        bail!("failed to extract Windows release zip archive ({status})");
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn extract_zip(archive_path: &Path, extract_dir: &Path) -> Result<()> {
    let status = Command::new("unzip")
        .args(["-q"])
        .arg(archive_path)
        .arg("-d")
        .arg(extract_dir)
        .status()
        .context("could not run `unzip` to extract zip archive")?;
    if !status.success() {
        bail!("`unzip` failed while extracting release archive ({status})");
    }
    Ok(())
}

/// Ensures `candidate` is not a symlink and resolves strictly inside `root`.
fn ensure_inside_root(root: &Path, candidate: &Path) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(candidate)
        .with_context(|| format!("expected extracted path missing: {}", candidate.display()))?;
    if meta.file_type().is_symlink() {
        bail!(
            "refusing symlink in extracted release archive: {}",
            candidate.display()
        );
    }
    let canon_root = fs::canonicalize(root).context("canonicalizing extraction root")?;
    let canon_candidate =
        fs::canonicalize(candidate).context("canonicalizing extracted release entry")?;
    if !canon_candidate.starts_with(&canon_root) {
        bail!("extracted release path escaped staging root");
    }
    Ok(canon_candidate)
}

/// Atomically replaces `dst_dir` with `src_dir` on the same filesystem, retaining a backup
/// until the replacement is in place and rolling back if installation fails.
fn swap_directory_atomically(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    let parent = dst_dir
        .parent()
        .ok_or_else(|| anyhow!("destination directory has no parent"))?;
    let name = dst_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("AshFade.app");
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let incoming = parent.join(format!(".{name}.incoming.{}.{nonce}", std::process::id()));
    let backup = parent.join(format!(".{name}.previous.{}.{nonce}", std::process::id()));

    fs::rename(src_dir, &incoming)
        .with_context(|| format!("staging incoming bundle {}", incoming.display()))?;

    let result = (|| -> Result<()> {
        if !dst_dir.try_exists()? {
            fs::rename(&incoming, dst_dir).context("installing new app bundle")?;
            return Ok(());
        }
        fs::rename(dst_dir, &backup).context("backing up existing app bundle")?;
        if let Err(err) = fs::rename(&incoming, dst_dir) {
            let _ = fs::rename(&backup, dst_dir);
            return Err(err).context("installing replacement app bundle");
        }
        let _ = fs::remove_dir_all(&backup);
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_dir_all(&incoming);
    }
    result
}

/// Atomically replaces `dst_exe` with `src_exe` (Unix atomic rename; Windows rename-running-exe).
fn swap_binary_atomically(src_exe: &Path, dst_exe: &Path) -> Result<()> {
    let parent = dst_exe
        .parent()
        .ok_or_else(|| anyhow!("destination executable has no parent"))?;
    let name = dst_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ashfade-app");
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let incoming = parent.join(format!(".{name}.incoming.{}.{nonce}", std::process::id()));

    fs::copy(src_exe, &incoming)
        .with_context(|| format!("staging replacement executable {}", incoming.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&incoming, fs::Permissions::from_mode(0o755))
            .context("setting executable permissions on updated binary")?;
        let res = fs::rename(&incoming, dst_exe)
            .with_context(|| format!("replacing executable {}", dst_exe.display()));
        if res.is_err() {
            let _ = fs::remove_file(&incoming);
        }
        res
    }

    #[cfg(target_os = "windows")]
    {
        let backup = dst_exe.with_extension("exe.old");
        let _ = fs::remove_file(&backup);
        if dst_exe.try_exists()?
            && let Err(err) = fs::rename(dst_exe, &backup)
        {
            let _ = fs::remove_file(&incoming);
            return Err(err).context("moving running executable aside before update");
        }
        if let Err(err) = fs::rename(&incoming, dst_exe) {
            let _ = fs::rename(&backup, dst_exe);
            let _ = fs::remove_file(&incoming);
            return Err(err).context("moving updated executable into place");
        }
        // Best-effort cleanup; if still locked by this running process, next startup removes it.
        let _ = fs::remove_file(&backup);
        Ok(())
    }
}

/// Removes leftover `.exe.old` swap artifacts from a previous Windows update.
pub fn cleanup_previous_update_artifacts() {
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            let old = exe.with_extension("exe.old");
            let _ = fs::remove_file(old);
            if let Some(parent) = exe.parent() {
                let _ = fs::remove_file(parent.join("ashfade.exe.old"));
                let _ = fs::remove_file(parent.join("ashfade-app.exe.old"));
            }
        }
    }
}

/// Spawns a detached helper process that waits for the current AshFade process to exit
/// and then launches the newly installed version.
pub fn spawn_relaunch_after_exit(target: &InstallTarget) -> Result<()> {
    let pid = std::process::id().to_string();
    match target {
        InstallTarget::MacOsBundle { bundle_path } => {
            #[cfg(target_os = "macos")]
            {
                Command::new("/bin/sh")
                    .args([
                        "-c",
                        "pid=\"$1\"; app=\"$2\"; i=0; while kill -0 \"$pid\" 2>/dev/null && [ \"$i\" -lt 100 ]; do sleep 0.1; i=$((i+1)); done; open -n \"$app\"",
                        "_",
                        &pid,
                    ])
                    .arg(bundle_path)
                    .spawn()
                    .context("spawning macOS relaunch helper")?;
                Ok(())
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (pid, bundle_path);
                bail!("macOS bundle relaunch is only supported on macOS");
            }
        }
        InstallTarget::StandaloneBinary { exe_path, .. } => {
            #[cfg(unix)]
            {
                Command::new("/bin/sh")
                    .args([
                        "-c",
                        "pid=\"$1\"; exe=\"$2\"; i=0; while kill -0 \"$pid\" 2>/dev/null && [ \"$i\" -lt 100 ]; do sleep 0.1; i=$((i+1)); done; exec \"$exe\"",
                        "_",
                        &pid,
                    ])
                    .arg(exe_path)
                    .spawn()
                    .context("spawning relaunch helper")?;
                Ok(())
            }
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                Command::new("powershell.exe")
                    .creation_flags(CREATE_NO_WINDOW)
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        "Wait-Process -Id $env:ASHFADE_RELAUNCH_PID -Timeout 15 -ErrorAction SilentlyContinue; Start-Process -FilePath $env:ASHFADE_RELAUNCH_EXE",
                    ])
                    .env("ASHFADE_RELAUNCH_PID", &pid)
                    .env("ASHFADE_RELAUNCH_EXE", exe_path)
                    .spawn()
                    .context("spawning Windows relaunch helper")?;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cargo_dev_builds_as_unmanaged() {
        let dev_path = PathBuf::from("/Users/dev/AshFade/target/debug/ashfade-app");
        assert!(matches!(
            detect_install_capability(&dev_path, BinaryRole::App),
            InstallCapability::Unavailable(_)
        ));
    }

    #[test]
    fn detects_macos_bundle_and_standalone_install_targets() {
        let root = std::env::temp_dir().join(format!("ashfade-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let standalone = root.join("ashfade-app");
        fs::write(&standalone, b"stub").unwrap();
        assert!(matches!(
            detect_install_capability(&standalone, BinaryRole::App),
            InstallCapability::CanInstall(InstallTarget::StandaloneBinary { .. })
        ));

        #[cfg(target_os = "macos")]
        {
            let bundle = root.join("AshFade.app");
            fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
            let exe = bundle.join("Contents/MacOS/AshFade");
            fs::write(&exe, b"stub").unwrap();
            fs::write(
                bundle.join("Contents/Info.plist"),
                "<string>dev.ashfade.app</string>",
            )
            .unwrap();
            assert!(matches!(
                detect_install_capability(&exe, BinaryRole::App),
                InstallCapability::CanInstall(InstallTarget::MacOsBundle { .. })
            ));
        }

        let _ = fs::remove_dir_all(&root);
    }
}
