//! Command-line interface for **Kakusu** (隠す).

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Parser, ValueEnum};
use kakusu_core::{OcrBackend, Preset, RedactionStyle};
use kakusu_ocr::StubOcrBackend;

/// 100% offline secret redactor for screenshots.
#[derive(Debug, Parser)]
#[command(name = "kakusu", version, about)]
struct Cli {
    /// Input image path (PNG/JPEG/WebP).
    input: Option<PathBuf>,

    /// Output PNG path (metadata stripped).
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Output a JSON detection report instead of writing a redacted image.
    #[arg(long)]
    json: bool,

    /// Detection sensitivity preset.
    #[arg(long, value_enum, default_value_t = CliPreset::Balanced)]
    preset: CliPreset,

    /// Redaction visual style.
    #[arg(long, value_enum, default_value_t = CliStyle::Blur)]
    style: CliStyle,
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

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let preset: Preset = cli.preset.into();
    let style: RedactionStyle = cli.style.into();
    let backend = StubOcrBackend;

    if let Some(input) = cli.input {
        if !input.exists() {
            bail!("input file does not exist: {}", input.display());
        }
        tracing::info!(
            ?input,
            output = ?cli.output,
            json = cli.json,
            ?preset,
            ?style,
            backend = backend.name(),
            "M0 CLI scaffold"
        );
        println!(
            "kakusu {} (M0 scaffold, ocr={}): full OCR & redaction pipeline lands in M1.",
            env!("CARGO_PKG_VERSION"),
            backend.name(),
        );
    } else {
        println!(
            "kakusu {} (ocr={}) — run `kakusu --help` for usage.",
            env!("CARGO_PKG_VERSION"),
            backend.name(),
        );
    }

    Ok(())
}
