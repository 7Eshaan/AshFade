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

fn print_usage() {
    println!("Usage: cargo xtask <command>");
    println!();
    println!("Commands:");
    println!("  fetch-models   Download SHA-256 pinned OCR models into models/");
    println!("  verify-models  Verify SHA-256 checksums of local models/");
    println!("  bench          Run Criterion benchmarks for kakusu-core");
    println!("  build-web      Build the 100% client-side WASM demo into web/");
}
