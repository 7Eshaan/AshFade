//! Workspace automation tasks for Kakusu.
//!
//! Intentionally depends on zero networking Rust crates so `cargo deny check`
//! guarantees the entire workspace lockfile contains no HTTP/TLS libraries.
//! `fetch-models` shells out to the system `curl` binary only during development
//! or CI setup, verifying every downloaded file against a pinned SHA-256 digest.

use std::env;
use std::fs;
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
        Some("build-web") => build_web(),
        Some("bundle-macos") => bundle_macos(&args.collect::<Vec<_>>()),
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
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let digest = Sha256::digest(&bytes);
    Ok(hex::encode(digest))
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

        let tmp = dir.join(format!("{}.part", spec.filename));
        println!("downloading {} ...", spec.filename);
        let status = Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error", "-o"])
            .arg(&tmp)
            .arg(spec.url)
            .status()
            .context("failed to execute `curl` to download OCR models")?;

        if !status.success() {
            let _ = fs::remove_file(&tmp);
            bail!(
                "curl exited with status {status} while fetching {}",
                spec.url
            );
        }

        let actual = sha256_file(&tmp)?;
        if actual != spec.sha256 {
            let _ = fs::remove_file(&tmp);
            bail!(
                "SHA-256 verification FAILED for {}!\n  expected: {}\n  actual:   {}",
                spec.filename,
                spec.sha256,
                actual
            );
        }

        fs::rename(&tmp, &dest)
            .with_context(|| format!("moving {} to {}", tmp.display(), dest.display()))?;
        println!("verified: {} ({})", spec.filename, &actual[..12]);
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
        .args(["bench", "-p", "kakusu-core", "--bench", "pipeline"])
        .status()
        .context("failed to execute `cargo bench -p kakusu-core --bench pipeline`")?;
    if !status.success() {
        bail!("benchmarks exited with status {status}");
    }
    Ok(())
}

fn build_web() -> Result<()> {
    // Ensure pinned ONNX models are present and SHA-256 verified before bundling.
    fetch_models()?;

    let root = workspace_root()?;
    let web_dir = root.join("web");
    let pkg_dir = web_dir.join("pkg");
    let web_models_dir = web_dir.join("models");
    let web_demo_dir = web_dir.join("demo");

    println!("building kakusu-wasm (wasm32-unknown-unknown --release) ...");
    let cargo_status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "kakusu-wasm",
        ])
        .current_dir(&root)
        .status()
        .context("failed to invoke cargo for wasm32 build")?;
    if !cargo_status.success() {
        bail!("wasm32 build failed (hint: run `rustup target add wasm32-unknown-unknown`)");
    }

    let wasm_path = root.join("target/wasm32-unknown-unknown/release/kakusu_wasm.wasm");
    fs::create_dir_all(&pkg_dir)?;
    println!("running wasm-bindgen -> {} ...", pkg_dir.display());
    let bindgen_status = Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(&pkg_dir)
        .arg(&wasm_path)
        .status()
        .context(
            "failed to invoke `wasm-bindgen` (install with `cargo install wasm-bindgen-cli --version 0.2.130 --locked`)",
        )?;
    if !bindgen_status.success() {
        bail!("wasm-bindgen exited with status {bindgen_status}");
    }

    fs::create_dir_all(&web_models_dir)?;
    for spec in MODELS {
        let src = root.join("models").join(spec.filename);
        let dst = web_models_dir.join(spec.filename);
        fs::copy(&src, &dst)
            .with_context(|| format!("copying {} to {}", src.display(), dst.display()))?;
    }

    let sample_src = root.join("assets/demo/before.png");
    if sample_src.exists() {
        fs::create_dir_all(&web_demo_dir)?;
        fs::copy(&sample_src, web_demo_dir.join("before.png"))
            .context("copying sample demo screenshot")?;
    }

    println!(
        "web demo ready in {} — serve locally with `python3 -m http.server -d web 8080`",
        web_dir.display()
    );
    Ok(())
}

fn bundle_macos(extra_args: &[String]) -> Result<()> {
    let root = workspace_root()?;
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

    let bin_src = if let Some(path) = bin_override {
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    } else {
        let mut build_args = vec!["build", "-p", "kakusu-app"];
        if release {
            build_args.push("--release");
        }
        println!(
            "building kakusu-app ({}) ...",
            if release { "release" } else { "debug" }
        );
        let status = Command::new("cargo")
            .args(&build_args)
            .current_dir(&root)
            .status()
            .context("building kakusu-app for macOS bundle")?;
        if !status.success() {
            bail!("cargo build -p kakusu-app failed with status {status}");
        }
        let profile_dir = if release { "release" } else { "debug" };
        root.join("target").join(profile_dir).join("kakusu-app")
    };

    let app_dir = match out_override {
        Some(path) if path.is_absolute() => path,
        Some(path) => root.join(path),
        None => root.join("target/Kakusu.app"),
    };
    let contents_dir = app_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");

    fs::create_dir_all(&macos_dir)?;
    fs::create_dir_all(&resources_dir)?;

    let bin_dst = macos_dir.join("Kakusu");
    fs::copy(&bin_src, &bin_dst)
        .with_context(|| format!("copying {} -> {}", bin_src.display(), bin_dst.display()))?;

    write_macos_icns(&root, &resources_dir.join("Kakusu.icns"))?;
    write_macos_plist(&contents_dir.join("Info.plist"))?;

    println!(
        "bundled macOS app -> {} (launch with `open {}`)",
        app_dir.display(),
        app_dir.display()
    );
    Ok(())
}

fn write_macos_icns(root: &Path, icns_path: &Path) -> Result<()> {
    let iconset_dir = root.join("target/Kakusu.iconset");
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
    for &(name, px_size) in icon_sizes {
        let png = render_macos_app_icon_png(px_size)?;
        fs::write(iconset_dir.join(name), png)?;
    }

    let icon_status = Command::new("iconutil")
        .args(["-c", "icns", "-o"])
        .arg(icns_path)
        .arg(&iconset_dir)
        .status()
        .context("running macOS `iconutil` to create Kakusu.icns")?;
    let _ = fs::remove_dir_all(&iconset_dir);
    if !icon_status.success() {
        bail!("iconutil failed with status {icon_status}");
    }
    Ok(())
}

fn write_macos_plist(plist_path: &Path) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Kakusu</string>
    <key>CFBundleDisplayName</key>
    <string>Kakusu</string>
    <key>CFBundleIdentifier</key>
    <string>dev.kakusu.app</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleExecutable</key>
    <string>Kakusu</string>
    <key>CFBundleIconFile</key>
    <string>Kakusu</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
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

            let shadow_d = sd_rounded_box(fx, fy - s * 0.018, center, center, half, half, radius);
            if shadow_d > 0.0 && shadow_d < s * 0.055 {
                let falloff = (1.0 - shadow_d / (s * 0.055)).powi(2);
                blend_rgba(&mut rgba, size, x, y, [0, 0, 0], falloff * 0.34);
            }

            let body_d = sd_rounded_box(fx, fy, center, center, half, half, radius);
            let body_cov = (0.75 - body_d).clamp(0.0, 1.0);
            if body_cov > 0.0 {
                let v = ((fy - (center - half)) / (half * 2.0)).clamp(0.0, 1.0);
                let base_r = (32.0 - v * 12.0).round() as u8;
                let base_g = (31.0 - v * 12.0).round() as u8;
                let base_b = (28.0 - v * 11.0).round() as u8;
                blend_rgba(&mut rgba, size, x, y, [base_r, base_g, base_b], body_cov);

                let rim_cov = (s * 0.012 - body_d.abs()).clamp(0.0, 1.0);
                let rim_alpha = if v < 0.35 { 0.45 } else { 0.22 };
                blend_rgba(
                    &mut rgba,
                    size,
                    x,
                    y,
                    [98, 95, 86],
                    body_cov * rim_cov * rim_alpha,
                );
            }

            let top_bar = sd_rounded_box(
                fx,
                fy,
                center - s * 0.045,
                center - s * 0.145,
                s * 0.195,
                s * 0.032,
                s * 0.016,
            );
            let bot_bar = sd_rounded_box(
                fx,
                fy,
                center - s * 0.085,
                center + s * 0.145,
                s * 0.155,
                s * 0.032,
                s * 0.016,
            );
            let doc_cov = (0.75 - top_bar.min(bot_bar)).clamp(0.0, 1.0);
            if doc_cov > 0.0 {
                blend_rgba(&mut rgba, size, x, y, [168, 164, 152], doc_cov * 0.85);
            }

            let bar_d = sd_rounded_box(fx, fy, center, center, s * 0.275, s * 0.068, s * 0.028);
            let bar_cov = (0.75 - bar_d).clamp(0.0, 1.0);
            if bar_cov > 0.0 {
                let bar_v = ((fy - (center - s * 0.068)) / (s * 0.136)).clamp(0.0, 1.0);
                let r = (238.0 - bar_v * 18.0).round() as u8;
                let g = (84.0 - bar_v * 16.0).round() as u8;
                let b = (52.0 - bar_v * 12.0).round() as u8;
                blend_rgba(&mut rgba, size, x, y, [r, g, b], bar_cov);
            }
        }
    }

    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgba, size as u32, size as u32, ExtendedColorType::Rgba8)
        .context("encoding Kakusu macOS icon PNG")?;
    Ok(png)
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

fn print_usage() {
    println!("Usage: cargo xtask <command>");
    println!();
    println!("Commands:");
    println!("  fetch-models   Download SHA-256 pinned OCR models into models/");
    println!("  verify-models  Verify SHA-256 checksums of local models/");
    println!("  bench          Run Criterion benchmarks for kakusu-core");
    println!("  build-web      Build the 100% client-side WASM demo into web/");
    println!("  bundle-macos   Build target/Kakusu.app with custom Kakusu.icns icon");
}
