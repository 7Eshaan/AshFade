//! Command-line interface for **Kakusu** (隠す).
//!
//! Supports file input/output (`kakusu in.png -o out.png`), JSON detection reports
//! (`kakusu --json in.png`), and Unix pipes (`kakusu - -o -`).

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Parser, ValueEnum};
use image::RgbImage;
use kakusu_core::{
    Allowlist, Detection, OcrBackend, Pipeline, PipelineConfig, Preset, RedactionStyle, Region,
    encode_clean_png,
};
use kakusu_ocr::OcrsBackend;
use serde::Serialize;

/// 100% offline secret redactor for screenshots.
#[derive(Debug, Parser)]
#[command(name = "kakusu", version, about)]
struct Cli {
    /// Input image path (PNG/JPEG/WebP), or `-` to read image bytes from stdin.
    input: PathBuf,

    /// Output PNG path (metadata stripped), or `-` to write PNG bytes to stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Output a JSON detection report to stdout instead of writing a redacted image.
    #[arg(long)]
    json: bool,

    /// Detection sensitivity preset.
    #[arg(long, value_enum, default_value_t = CliPreset::Balanced)]
    preset: CliPreset,

    /// Redaction visual style.
    #[arg(long, value_enum, default_value_t = CliStyle::Blur)]
    style: CliStyle,

    /// Regional PII packs to enable (repeatable).
    #[arg(long = "region", value_enum)]
    regions: Vec<CliRegion>,

    /// Additional exact tokens or domain suffixes to allowlist (repeatable).
    #[arg(long = "allow")]
    allow: Vec<String>,

    /// Pixel padding added around each detected secret box.
    #[arg(long, default_value_t = 4)]
    padding: u32,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliPreset {
    Minimal,
    Balanced,
    Paranoid,
}

impl From<CliPreset> for Preset {
    fn from(value: CliPreset) -> Self {
        match value {
            CliPreset::Minimal => Self::Minimal,
            CliPreset::Balanced => Self::Balanced,
            CliPreset::Paranoid => Self::Paranoid,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliStyle {
    Blur,
    Pixelate,
    Solid,
    Label,
}

impl From<CliStyle> for RedactionStyle {
    fn from(value: CliStyle) -> Self {
        match value {
            CliStyle::Blur => Self::Blur,
            CliStyle::Pixelate => Self::Pixelate,
            CliStyle::Solid => Self::Solid,
            CliStyle::Label => Self::Label,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliRegion {
    India,
    Us,
    Eu,
}

impl From<CliRegion> for Region {
    fn from(value: CliRegion) -> Self {
        match value {
            CliRegion::India => Self::India,
            CliRegion::Us => Self::Us,
            CliRegion::Eu => Self::Eu,
        }
    }
}

#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    backend: &'static str,
    width: u32,
    height: u32,
    elapsed_ms: u128,
    detections: &'a [Detection],
}

fn load_image(path: &Path) -> Result<RgbImage> {
    let bytes = if path == Path::new("-") {
        let mut buf = Vec::new();
        io::stdin()
            .read_to_end(&mut buf)
            .context("reading image bytes from stdin")?;
        buf
    } else {
        fs::read(path).with_context(|| format!("reading input image {}", path.display()))?
    };

    let decoded = image::load_from_memory(&bytes)
        .with_context(|| format!("decoding image from {}", path.display()))?;
    Ok(decoded.into_rgb8())
}

fn write_output_png(path: &Path, png_bytes: &[u8]) -> Result<()> {
    if path == Path::new("-") {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(png_bytes)
            .context("writing redacted PNG to stdout")?;
        stdout.flush().context("flushing stdout")?;
    } else {
        fs::write(path, png_bytes)
            .with_context(|| format!("writing redacted PNG to {}", path.display()))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(io::stderr)
        .init();

    let cli = Cli::parse();
    if !cli.json && cli.output.is_none() {
        bail!("specify either `-o <out.png>` (or `-o -` for stdout) or `--json`");
    }

    let image = load_image(&cli.input)?;
    let (width, height) = image.dimensions();

    let regions: Vec<Region> = cli.regions.into_iter().map(Into::into).collect();
    let mut allowlist = Allowlist::default();
    for entry in cli.allow {
        if entry.contains('.') && !entry.chars().all(|c| c.is_ascii_digit() || c == '.') {
            allowlist.allow_domain(entry);
        } else {
            allowlist.allow_exact(entry);
        }
    }

    let config = PipelineConfig {
        preset: cli.preset.into(),
        style: cli.style.into(),
        padding_px: cli.padding,
        regions: regions.clone(),
        allowlist,
    };

    let started = Instant::now();
    let backend = OcrsBackend::from_embedded().context("initializing embedded OCR engine")?;
    let backend_name = backend.name();
    let pipeline = Pipeline::with_defaults(backend, &regions);

    if cli.json {
        let (_ocr, detections) = pipeline.detect(&image, &config)?;
        let report = JsonReport {
            backend: backend_name,
            width,
            height,
            elapsed_ms: started.elapsed().as_millis(),
            detections: &detections,
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    let output = pipeline.run(&image, &config)?;
    let png_bytes = encode_clean_png(&output.redacted)?;
    let out_path = cli.output.as_deref().expect("checked above");
    write_output_png(out_path, &png_bytes)?;

    if out_path != Path::new("-") {
        eprintln!(
            "kakusu: redacted {} item(s) in {} ms -> {}",
            output.detections.len(),
            started.elapsed().as_millis(),
            out_path.display()
        );
    }

    Ok(())
}
