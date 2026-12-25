//! Workspace automation tasks for AshFade.
//!
//! Intentionally depends on zero networking Rust crates so `cargo deny check`
//! guarantees the entire workspace lockfile contains no HTTP/TLS libraries.
//! `fetch-models` shells out to the system `curl` binary only during development
//! or CI setup, verifying every downloaded file against a pinned SHA-256 digest.

use std::collections::{HashMap, hash_map::Entry};
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

struct ModelSpec {
    filename: &'static str,
    url: &'static str,
    sha256: &'static str,
}

/// Pinned `ocrs 0.14` / `rten 0.28` ONNX models (CC-BY-SA-4.0, see `NOTICE`).
const MODELS: &[ModelSpec] = &[
    ModelSpec {
        filename: "text-detection.onnx",
        url: "https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx",
        sha256: "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
    },
    ModelSpec {
        filename: "text-recognition.onnx",
        url: "https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx",
        sha256: "86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5",
    },
];

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("fetch-models") => fetch_models(),
        Some("verify-models") => verify_models(),
        Some("bench") => run_benchmarks(),
        Some("bundle-macos") => bundle_macos(&args.collect::<Vec<_>>()),
        Some("keygen") => keygen_release_signing(&args.collect::<Vec<_>>()),
        Some("sign-release") => sign_release_checksums(&args.collect::<Vec<_>>()),
        Some("help") | None => {
            print_usage();
            Ok(())
        }
        Some(other) => {
            print_usage();
            bail!("unknown xtask subcommand: {other}");
        }
    }
}

fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .context("xtask manifest must live inside workspace root")
}

fn models_dir() -> Result<PathBuf> {
    Ok(workspace_root()?.join("models"))
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut buffer = [0; 16384];
    let mut digest = Sha256::new();
    loop {
        let n = file
            .read(&mut buffer)
            .with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            return Ok(hex::encode(digest.finalize()));
        }
        digest.update(&buffer[..n]);
    }
}

fn fetch_models() -> Result<()> {
    let dir = models_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;

    for spec in MODELS {
        let dest = dir.join(spec.filename);
        if dest.exists() {
            let actual = sha256_file(&dest)?;
            if actual == spec.sha256 {
                println!("ok (cached): {} ({})", spec.filename, &actual[..12]);
                continue;
            }
            println!(
                "checksum mismatch on cached {}; re-downloading...",
                spec.filename
            );
        }

        // Concurrent setup jobs must not mutate another job's verified file.
        let tmp = dir.join(format!("{}.{}.part", spec.filename, std::process::id()));
        let output =
            fs::File::create_new(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
        println!("downloading {} ...", spec.filename);
        let result = (|| -> Result<()> {
            let status = Command::new("curl")
                .args([
                    "--disable",
                    "--fail",
                    "--location",
                    "--silent",
                    "--show-error",
                    "--connect-timeout",
                    "15",
                    "--max-time",
                    "120",
                    "--retry",
                    "3",
                ])
                .arg(spec.url)
                .stdout(output)
                .status()
                .context("failed to execute `curl` to download OCR models")?;
            if !status.success() {
                bail!(
                    "curl exited with status {status} while fetching {}",
                    spec.url
                );
            }
            let actual = sha256_file(&tmp)?;
            if actual != spec.sha256 {
                bail!(
                    "SHA-256 verification FAILED for {}!\n  expected: {}\n  actual:   {}",
                    spec.filename,
                    spec.sha256,
                    actual
                );
            }
            fs::rename(&tmp, &dest)
                .with_context(|| format!("moving {} to {}", tmp.display(), dest.display()))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        println!("verified: {} ({})", spec.filename, &spec.sha256[..12]);
    }

    Ok(())
}

fn verify_models() -> Result<()> {
    let dir = models_dir()?;
    for spec in MODELS {
        let path = dir.join(spec.filename);
        if !path.exists() {
            bail!(
                "missing model {} — run `cargo xtask fetch-models` first",
                path.display()
            );
        }
        let actual = sha256_file(&path)?;
        if actual != spec.sha256 {
            bail!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                spec.filename,
                spec.sha256,
                actual
            );
        }
        println!("verified: {} ({})", spec.filename, &actual[..12]);
    }
    Ok(())
}

fn run_benchmarks() -> Result<()> {
    let status = Command::new("cargo")
        .args(["bench", "-p", "ashfade-core", "--bench", "pipeline"])
        .status()
        .context("failed to execute `cargo bench -p ashfade-core --bench pipeline`")?;
    if !status.success() {
        bail!("benchmarks exited with status {status}");
    }
    Ok(())
}

fn bundle_macos(extra_args: &[String]) -> Result<()> {
    let root = workspace_root()?;
    let (release, bin_override, out_override) = parse_bundle_args(extra_args)?;
    let bin_src = resolve_macos_binary(&root, release, bin_override)?;

    let app_dir = match out_override {
        Some(path) if path.is_absolute() => path,
        Some(path) => root.join(path),
        None => root.join("target/AshFade.app"),
    };
    validate_bundle_destination(&app_dir)?;
    let parent_dir = app_dir
        .parent()
        .context("macOS bundle output path must have a parent directory")?;
    fs::create_dir_all(parent_dir)?;
    let bundle_name = app_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("AshFade.app");
    // Stage into a sibling directory so an existing signed Mach-O binary is never
    // overwritten in-place (Apple Silicon caches code-signature blobs per inode).
    let stage_dir = parent_dir.join(format!(".{bundle_name}.{}.tmp", std::process::id()));
    fs::create_dir(&stage_dir).context("creating private bundle staging directory")?;

    let bundle_result = stage_macos_bundle(&root, &bin_src, &stage_dir, &app_dir);
    if bundle_result.is_err() {
        let _ = fs::remove_dir_all(&stage_dir);
    }
    bundle_result?;

    println!(
        "bundled macOS app -> {} (launch with `open {}`)",
        app_dir.display(),
        app_dir.display()
    );
    Ok(())
}

fn parse_bundle_args(extra_args: &[String]) -> Result<(bool, Option<PathBuf>, Option<PathBuf>)> {
    let mut release = false;
    let mut bin_override: Option<PathBuf> = None;
    let mut out_override: Option<PathBuf> = None;

    let mut idx = 0;
    while idx < extra_args.len() {
        match extra_args[idx].as_str() {
            "--release" => release = true,
            "--bin" => {
                idx += 1;
                let val = extra_args.get(idx).context("expected path after `--bin`")?;
                bin_override = Some(PathBuf::from(val));
            }
            "--out" => {
                idx += 1;
                let val = extra_args.get(idx).context("expected path after `--out`")?;
                out_override = Some(PathBuf::from(val));
            }
            other => bail!("unknown flag for `bundle-macos`: {other}"),
        }
        idx += 1;
    }
    Ok((release, bin_override, out_override))
}

fn resolve_macos_binary(
    root: &Path,
    release: bool,
    bin_override: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(path) = bin_override {
        return Ok(if path.is_absolute() {
            path
        } else {
            root.join(path)
        });
    }
    let mut build_args = vec!["build", "-p", "ashfade-app"];
    if release {
        build_args.push("--release");
    }
    println!(
        "building ashfade-app ({}) ...",
        if release { "release" } else { "debug" }
    );
    let status = Command::new("cargo")
        .args(&build_args)
        .current_dir(root)
        .status()
        .context("building ashfade-app for macOS bundle")?;
    if !status.success() {
        bail!("cargo build -p ashfade-app failed with status {status}");
    }
    let profile_dir = if release { "release" } else { "debug" };
    Ok(root.join("target").join(profile_dir).join("ashfade-app"))
}

// A mistyped --out must never recursively delete an unrelated directory.
fn validate_bundle_destination(path: &Path) -> Result<()> {
    if path.is_symlink() || path.extension().is_none_or(|ext| ext != "app") {
        bail!("bundle output must be a .app directory, not a symbolic link");
    }
    if path.try_exists()? {
        let plist = fs::read_to_string(path.join("Contents/Info.plist"))
            .context("cannot verify existing AshFade bundle")?;
        if !plist.contains("<string>dev.ashfade.app</string>")
            || !path.join("Contents/MacOS/AshFade").is_file()
        {
            bail!("refusing to replace a non-AshFade bundle");
        }
    }
    Ok(())
}

fn stage_macos_bundle(root: &Path, bin_src: &Path, stage_dir: &Path, app_dir: &Path) -> Result<()> {
    let contents_dir = stage_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");

    fs::create_dir_all(&macos_dir)?;
    fs::create_dir_all(&resources_dir)?;

    let bin_dst = macos_dir.join("AshFade");
    fs::copy(bin_src, &bin_dst)
        .with_context(|| format!("copying {} -> {}", bin_src.display(), bin_dst.display()))?;

    write_macos_icns(root, &resources_dir.join("AshFade.icns"))?;
    write_macos_plist(&contents_dir.join("Info.plist"))?;

    // Best-effort ad-hoc codesign so macOS keeps Screen Recording TCC permissions consistent.
    if let Ok(status) = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(stage_dir)
        .status()
        && !status.success()
    {
        eprintln!("warning: ad-hoc codesign exited with {status} (continuing)");
    }

    validate_bundle_destination(app_dir)?;
    if !app_dir.try_exists()? {
        return fs::rename(stage_dir, app_dir).context("installing new AshFade bundle");
    }
    // Retain the previous bundle until its replacement is in place.
    let backup = stage_dir.with_extension("previous");
    if backup.try_exists()? || backup.is_symlink() {
        bail!("bundle backup path already exists: {}", backup.display());
    }
    fs::rename(app_dir, &backup).context("backing up existing bundle")?;
    if let Err(error) = fs::rename(stage_dir, app_dir) {
        fs::rename(&backup, app_dir).with_context(|| {
            format!(
                "could not restore previous bundle from {}",
                backup.display()
            )
        })?;
        return Err(error).context("installing replacement bundle");
    }
    fs::remove_dir_all(&backup).context("removing previous AshFade bundle")
}

fn write_macos_icns(root: &Path, icns_path: &Path) -> Result<()> {
    let iconset_dir = root.join(format!("target/AshFade.{}.iconset", std::process::id()));
    let _ = fs::remove_dir_all(&iconset_dir);
    fs::create_dir_all(&iconset_dir)?;
    let icon_sizes: &[(&str, usize)] = &[
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ];

    let result = (|| -> Result<()> {
        let mut rendered: HashMap<usize, Vec<u8>> = HashMap::new();
        for &(name, px_size) in icon_sizes {
            if let Entry::Vacant(entry) = rendered.entry(px_size) {
                entry.insert(render_macos_app_icon_png(px_size)?);
            }
            fs::write(iconset_dir.join(name), &rendered[&px_size])?;
        }

        let icon_status = Command::new("iconutil")
            .args(["-c", "icns", "-o"])
            .arg(icns_path)
            .arg(&iconset_dir)
            .status()
            .context("running macOS `iconutil` to create AshFade.icns")?;
        if !icon_status.success() {
            bail!("iconutil failed with status {icon_status}");
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&iconset_dir);
    result
}

fn write_macos_plist(plist_path: &Path) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>AshFade</string>
    <key>CFBundleDisplayName</key>
    <string>AshFade</string>
    <key>CFBundleIdentifier</key>
    <string>dev.ashfade.app</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleExecutable</key>
    <string>AshFade</string>
    <key>CFBundleIconFile</key>
    <string>AshFade</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>AshFade captures your screen locally to automatically detect and redact secrets offline. Nothing ever leaves your Mac.</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Image</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.png</string>
                <string>public.jpeg</string>
                <string>org.webmproject.webp</string>
                <string>public.image</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
"#
    );
    fs::write(plist_path, plist).context("writing Info.plist")
}

fn render_macos_app_icon_png(size: usize) -> Result<Vec<u8>> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    let mut rgba = vec![0u8; size * size * 4];
    let s = size as f32;
    let center = s * 0.5;
    let half = s * 0.41;
    let radius = s * 0.19;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let shadow_d = sd_rounded_box(fx, fy - s * 0.016, center, center, half, half, radius);
            if shadow_d < s * 0.055 {
                let falloff = (1.0 - shadow_d.max(0.0) / (s * 0.055)).powi(2);
                blend_rgba(&mut rgba, size, x, y, [0, 0, 0], falloff * 0.36);
            }

            let body_d = sd_rounded_box(fx, fy, center, center, half, half, radius);
            let body_cov = (0.75 - body_d).clamp(0.0, 1.0);
            if body_cov > 0.0 {
                let v = ((fy - (center - half)) / (half * 2.0)).clamp(0.0, 1.0);
                let luma = (28.0 - v * 15.0).round() as u8;
                blend_rgba(&mut rgba, size, x, y, [luma, luma, luma], body_cov);

                let rim_cov = (s * 0.011 - body_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = 0.16 + 0.46 * (1.0 - v).powf(1.6);
                blend_rgba(
                    &mut rgba,
                    size,
                    x,
                    y,
                    [138, 142, 150],
                    body_cov * rim_cov * rim_alpha,
                );
            }

            // Original "Veiled Prism" architectural mark inside the macOS .icns squircle
            let unit = (half * 1.48) / 24.0;
            let (facet_d, louvers_d) = sd_ashfade_mark(fx, fy, center, unit);

            if body_cov > 0.0 && louvers_d > 0.0 && louvers_d < s * 0.14 {
                let glow = (1.0 - louvers_d / (s * 0.14)).powi(2);
                blend_rgba(&mut rgba, size, x, y, [238, 89, 12], glow * 0.24 * body_cov);
            }

            let facet_cov = (0.75 - facet_d).clamp(0.0, 1.0);
            if facet_cov > 0.0 {
                let lv = ((fy - (center - half * 0.6)) / (half * 1.2)).clamp(0.0, 1.0);
                let r = (250.0 - lv * 18.0).round() as u8;
                let g = (245.0 - lv * 19.0).round() as u8;
                let b = (236.0 - lv * 20.0).round() as u8;
                blend_rgba(&mut rgba, size, x, y, [r, g, b], facet_cov);
            }

            let louvers_cov = (0.75 - louvers_d).clamp(0.0, 1.0);
            if louvers_cov > 0.0 {
                let sv = ((fy - (center - half * 0.2)) / (half * 0.9)).clamp(0.0, 1.0);
                let r = (245.0 - sv * 26.0).clamp(0.0, 255.0).round() as u8;
                let g = (102.0 - sv * 30.0).clamp(0.0, 255.0).round() as u8;
                let b = (22.0 - sv * 12.0).clamp(0.0, 255.0).round() as u8;
                blend_rgba(&mut rgba, size, x, y, [r, g, b], louvers_cov);
            }
        }
    }

    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgba, size as u32, size as u32, ExtendedColorType::Rgba8)
        .context("encoding AshFade macOS icon PNG")?;
    Ok(png)
}

fn sd_ashfade_mark(fx: f32, fy: f32, center: f32, unit: f32) -> (f32, f32) {
    let u = (fx - center) / unit + 12.0;
    let v = (fy - center) / unit + 12.0;
    let sq = sd_rounded_box(u, v, 12.0, 12.0, 8.8, 8.8, 3.6);
    let diag = (u + v - 23.2) * std::f32::consts::FRAC_1_SQRT_2;
    let k = 0.85_f32;
    let h = (k - (sq - diag).abs()).max(0.0) / k;
    let facet_d = (sq.max(diag) + h * h * k * 0.25) * unit;
    let b1 = sd_rounded_box(u, v, 17.95, 10.3, 2.85, 1.3, 1.3);
    let b2 = sd_rounded_box(u, v, 15.65, 14.9, 5.15, 1.3, 1.3);
    let b3 = sd_rounded_box(u, v, 13.35, 19.5, 7.45, 1.3, 1.3);
    let louvers_d = b1.min(b2).min(b3) * unit;
    (facet_d, louvers_d)
}

fn sd_rounded_box(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
) -> f32 {
    let qx = (px - cx).abs() - (half_w - radius);
    let qy = (py - cy).abs() - (half_h - radius);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - radius
}

fn blend_rgba(rgba: &mut [u8], size: usize, x: usize, y: usize, color: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.001 || x >= size || y >= size {
        return;
    }
    let idx = (y * size + x) * 4;
    let dst_a = f32::from(rgba[idx + 3]) / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.001 {
        return;
    }
    for c in 0..3 {
        let src_c = f32::from(color[c]) / 255.0;
        let dst_c = f32::from(rgba[idx + c]) / 255.0;
        let out_c = (src_c * a + dst_c * dst_a * (1.0 - a)) / out_a;
        rgba[idx + c] = (out_c * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn keygen_release_signing(extra_args: &[String]) -> Result<()> {
    use ed25519_compact::KeyPair;

    let mut force = false;
    for arg in extra_args {
        match arg.as_str() {
            "--force" => force = true,
            other => bail!("unknown flag for `keygen`: {other}"),
        }
    }

    let root = workspace_root()?;
    let pub_path = root.join("crates/ashfade-update/release-public-key.hex");
    if pub_path.exists() && !force {
        let existing = fs::read_to_string(&pub_path)
            .with_context(|| format!("reading {}", pub_path.display()))?;
        let has_key = existing
            .lines()
            .map(str::trim)
            .any(|line| !line.is_empty() && !line.starts_with('#'));
        if has_key {
            bail!(
                "{} already contains a release public key; pass `--force` only if rotating keys",
                pub_path.display()
            );
        }
    }

    let kp = KeyPair::generate();
    let pub_hex = hex::encode(kp.pk.as_ref());
    let content = format!(
        "# Embedded Ed25519 release verifying public key (64 lowercase hex characters).\n\
         # Generated via `cargo xtask keygen`. Safe to commit.\n\
         {pub_hex}\n"
    );
    fs::write(&pub_path, content).with_context(|| format!("writing {}", pub_path.display()))?;

    let pem = kp.sk.to_pem();
    println!(
        "wrote Ed25519 verifying public key -> {}",
        pub_path.display()
    );
    println!("public key (hex): {pub_hex}");
    println!();
    println!("=== PRIVATE SIGNING KEY (SAVE ONCE IN GITHUB SECRETS AS `ASHFADE_SIGNING_KEY`) ===");
    print!("{pem}");
    if !pem.ends_with('\n') {
        println!();
    }
    println!("=== NEVER COMMIT THIS PRIVATE KEY ===");
    Ok(())
}

fn sign_release_checksums(extra_args: &[String]) -> Result<()> {
    use ed25519_compact::{PublicKey, SecretKey};

    let [sums_arg] = extra_args else {
        bail!("usage: cargo xtask sign-release <path/to/SHA256SUMS.txt>");
    };
    let pem = env::var("ASHFADE_SIGNING_KEY")
        .context("ASHFADE_SIGNING_KEY environment variable is required to sign releases")?;
    let sk = SecretKey::from_pem(pem.trim())
        .map_err(|err| anyhow::anyhow!("invalid Ed25519 PEM private key: {err}"))?;

    let root = workspace_root()?;
    let pub_path = root.join("crates/ashfade-update/release-public-key.hex");
    let expected_pk_hex = fs::read_to_string(&pub_path).ok().and_then(|raw| {
        raw.lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
    });
    let derived_pk = sk.public_key();
    if let Some(hex_key) = expected_pk_hex {
        let bytes = hex::decode(&hex_key).context("committed release public key is invalid hex")?;
        let committed_pk = PublicKey::from_slice(&bytes)
            .map_err(|err| anyhow::anyhow!("committed release public key is invalid: {err}"))?;
        if committed_pk != derived_pk {
            bail!(
                "ASHFADE_SIGNING_KEY does not match committed public key in {}",
                pub_path.display()
            );
        }
    }

    let sums_path = Path::new(sums_arg);
    let sums_bytes =
        fs::read(sums_path).with_context(|| format!("reading {}", sums_path.display()))?;
    let sig = sk.sign(&sums_bytes, None);
    derived_pk
        .verify(&sums_bytes, &sig)
        .map_err(|err| anyhow::anyhow!("signature self-check failed: {err}"))?;

    let sig_path = PathBuf::from(format!("{}.sig", sums_path.display()));
    let sig_hex = format!("{}\n", hex::encode(sig.as_ref()));
    fs::write(&sig_path, sig_hex).with_context(|| format!("writing {}", sig_path.display()))?;
    println!("signed {} -> {}", sums_path.display(), sig_path.display());
    Ok(())
}

fn print_usage() {
    println!("Usage: cargo xtask <command>");
    println!();
    println!("Commands:");
    println!("  fetch-models   Download SHA-256 pinned OCR models into models/");
    println!("  verify-models  Verify SHA-256 checksums of local models/");
    println!("  bench          Run Criterion benchmarks for ashfade-core");
    println!("  bundle-macos   Build target/AshFade.app with custom AshFade.icns icon");
    println!("  keygen         Generate an Ed25519 release signing keypair");
    println!("  sign-release   Sign SHA256SUMS.txt using ASHFADE_SIGNING_KEY");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_output_must_be_new_or_an_existing_ashfade_app() {
        let root = env::temp_dir().join(format!("ashfade-bundle-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let app = root.join("Test.app");
        assert!(validate_bundle_destination(&root).is_err());
        assert!(validate_bundle_destination(&app).is_ok());
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        assert!(validate_bundle_destination(&app).is_err());
        fs::write(app.join("Contents/MacOS/AshFade"), b"stub").unwrap();
        let plist = app.join("Contents/Info.plist");
        fs::write(&plist, "<string>other.app</string>").unwrap();
        assert!(validate_bundle_destination(&app).is_err());
        write_macos_plist(&plist).unwrap();
        assert!(validate_bundle_destination(&app).is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ed25519_pem_round_trip_matches_rfc8032_raw_signature() {
        use ed25519_compact::{KeyPair, PublicKey, SecretKey, Signature};

        let kp = KeyPair::generate();
        let pem = kp.sk.to_pem();
        let reloaded_sk = SecretKey::from_pem(&pem).expect("reloading PKCS#8 PEM private key");
        assert_eq!(reloaded_sk.public_key(), kp.pk);

        let payload = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  ashfade-v0.8.0-aarch64-apple-darwin.tar.gz\n";
        let sig_hex = hex::encode(reloaded_sk.sign(payload, None).as_ref());
        let pk_hex = hex::encode(kp.pk.as_ref());

        let pk = PublicKey::from_slice(&hex::decode(&pk_hex).unwrap()).unwrap();
        let sig = Signature::from_slice(&hex::decode(&sig_hex).unwrap()).unwrap();
        pk.verify(payload, &sig)
            .expect("signature verifies cleanly");

        // Verify `ed25519-compact` PKCS#8 PEM + raw signature interop with system `openssl`
        // (matching `.github/workflows/release.yml` when `openssl` supports Ed25519 `-rawin`).
        #[cfg(unix)]
        if let Ok(ver) = Command::new("openssl").arg("version").output()
            && ver.status.success()
            && String::from_utf8_lossy(&ver.stdout).starts_with("OpenSSL ")
        {
            let dir =
                env::temp_dir().join(format!("ashfade-openssl-interop-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let key_file = dir.join("signing.pem");
            let msg_file = dir.join("SHA256SUMS.txt");
            let sig_file = dir.join("sums.sig.bin");
            fs::write(&key_file, &pem).unwrap();
            fs::write(&msg_file, payload).unwrap();

            let status = Command::new("openssl")
                .args(["pkeyutl", "-sign", "-inkey"])
                .arg(&key_file)
                .args(["-rawin", "-in"])
                .arg(&msg_file)
                .args(["-out"])
                .arg(&sig_file)
                .status()
                .unwrap();
            assert!(
                status.success(),
                "openssl pkeyutl -sign must accept keygen PEM"
            );

            let openssl_sig_bytes = fs::read(&sig_file).unwrap();
            assert_eq!(openssl_sig_bytes.len(), 64);
            let openssl_sig = Signature::from_slice(&openssl_sig_bytes).unwrap();
            pk.verify(payload, &openssl_sig)
                .expect("ashfade-update must verify OpenSSL Ed25519 signature");
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
