//! Command-line interface for **Kakusu**.
//!
//! Supports:
//! - Single-file redaction: `kakusu in.png -o out.png`
//! - Batch directory redaction: `kakusu docs/ -o clean-docs/`
//! - Direct clipboard redaction: `kakusu --clipboard`
//! - JSON detection reports: `kakusu --json in.png`
//! - Unix pipes: `kakusu - -o -`
//! - CI / pre-commit linting: `kakusu check docs/` (exits non-zero if secrets are found)
//! - Project-local `.kakusu.toml` custom rules & allowlists

#[cfg(target_os = "macos")]
mod agent;
use std::borrow::Cow;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use image::RgbImage;
use kakusu_core::{
    Allowlist, CustomRule, Detection, OcrBackend, OcrError, OcrOutput, Pipeline, PipelineConfig,
    Preset, RedactionStyle, Region, detectors_with_custom, encode_clean_png,
};
use kakusu_ocr::OcrsBackend;
use serde::{Deserialize, Serialize};

/// 100% offline secret redactor and leak linter for screenshots.
#[derive(Debug, Parser)]
#[command(
    name = "kakusu",
    version,
    about,
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Subcommand (e.g. `kakusu check docs/`).
    #[command(subcommand)]
    command: Option<Commands>,

    /// Input image path (PNG/JPEG/WebP), directory (for batch redaction), or `-` for stdin.
    input: Option<PathBuf>,

    /// Output PNG path, output directory (for batch input), or `-` to write PNG bytes to stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Read the input screenshot from the system clipboard (and write the clean result back to
    /// the clipboard unless `-o` or `--json` is given).
    #[arg(long)]
    clipboard: bool,

    /// Output a JSON detection report to stdout instead of writing a redacted image.
    #[arg(long)]
    json: bool,

    /// Redaction visual style.
    #[arg(long, value_enum)]
    style: Option<CliStyle>,

    /// Shared detection and configuration options.
    #[command(flatten)]
    common: CommonOpts,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Scan images/directories for leaked secrets and exit non-zero if any are found.
    /// Ideal for pre-commit hooks and CI pipelines ("lint your screenshots for leaks").
    Check(CheckArgs),
    /// Request protected screen observations (macOS only). Never returns raw pixels.
    Capture(CaptureArgs),
}

#[derive(Debug, Args)]
struct CaptureArgs {
    /// Enforce the saved Live Shield policy and strict detection.
    #[arg(long, required = true)]
    shield: bool,
    /// Write one metadata-free protected PNG to stdout.
    #[arg(long, required_unless_present = "stdio", conflicts_with = "stdio")]
    stdout: bool,
    /// Read capture requests on stdin. Emit a JSON header and PNG per response.
    #[arg(long)]
    stdio: bool,
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// Image files or directories to scan recursively (PNG/JPEG/WebP).
    #[arg(required = true)]
    paths: Vec<PathBuf>,

    /// Output a machine-readable JSON summary report to stdout.
    #[arg(long)]
    json: bool,

    /// Shared detection and configuration options.
    #[command(flatten)]
    common: CommonOpts,
}

#[derive(Debug, Args, Default)]
struct CommonOpts {
    /// Detection sensitivity preset (overrides config file).
    #[arg(long, value_enum)]
    preset: Option<CliPreset>,

    /// Regional PII packs to enable (repeatable).
    #[arg(long = "region", value_enum)]
    regions: Vec<CliRegion>,

    /// Additional exact tokens or domain suffixes to allowlist (repeatable).
    #[arg(long = "allow")]
    allow: Vec<String>,

    /// Pixel padding added around each detected secret box.
    #[arg(long)]
    padding: Option<u32>,

    /// Disable QR code detection (enabled by default).
    #[arg(long)]
    no_qr: bool,
    /// Detect axis-aligned 1D barcode patterns without decoding the payload.
    #[arg(long)]
    barcodes: bool,

    /// Offline OCR engine (`ocrs` portable pure-Rust default, or `vision` on macOS Neural Engine).
    #[arg(long, value_enum, default_value_t = CliEngine::Ocrs)]
    engine: CliEngine,

    /// Path to a TOML profile/rules file (auto-loads `.kakusu.toml` if present).
    #[arg(long)]
    config: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
enum CliEngine {
    /// Portable pure-Rust embedded `ocrs` + `rten` ONNX models (default, cross-OS deterministic).
    #[default]
    Ocrs,
    /// Native macOS Apple Vision (`VNRecognizeTextRequest`, Neural Engine).
    Vision,
}

enum SelectedBackend {
    Ocrs(OcrsBackend),
    #[cfg(target_os = "macos")]
    Vision(kakusu_ocr::AppleVisionBackend),
}

impl OcrBackend for SelectedBackend {
    fn name(&self) -> &'static str {
        match self {
            Self::Ocrs(b) => b.name(),
            #[cfg(target_os = "macos")]
            Self::Vision(b) => b.name(),
        }
    }

    fn recognize(&self, image: &RgbImage) -> std::result::Result<OcrOutput, OcrError> {
        match self {
            Self::Ocrs(b) => b.recognize(image),
            #[cfg(target_os = "macos")]
            Self::Vision(b) => b.recognize(image),
        }
    }
}

fn init_ocr_backend(engine: CliEngine) -> Result<SelectedBackend> {
    match engine {
        CliEngine::Ocrs => Ok(SelectedBackend::Ocrs(
            OcrsBackend::from_embedded().context("initializing embedded OCR engine")?,
        )),
        CliEngine::Vision => {
            #[cfg(target_os = "macos")]
            {
                Ok(SelectedBackend::Vision(
                    kakusu_ocr::AppleVisionBackend::new()
                        .context("initializing macOS Apple Vision OCR")?,
                ))
            }
            #[cfg(not(target_os = "macos"))]
            {
                bail!("`--engine vision` is only available on macOS; use `--engine ocrs`")
            }
        }
    }
}

/// Project-local `.kakusu.toml` or explicit `--config` profile.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProjectConfig {
    preset: Option<Preset>,
    style: Option<RedactionStyle>,
    padding_px: Option<u32>,
    detect_qr_codes: Option<bool>,
    detect_barcodes: bool,
    regions: Vec<Region>,
    allowlist: Option<Allowlist>,
    custom_rules: Vec<CustomRule>,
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

#[derive(Debug, Serialize)]
struct CheckFileReport {
    path: String,
    detections: Vec<Detection>,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    backend: &'static str,
    checked_files: usize,
    files_with_secrets: usize,
    total_detections: usize,
    elapsed_ms: u128,
    files: Vec<CheckFileReport>,
}

fn load_project_config(explicit: Option<&Path>) -> Result<ProjectConfig> {
    let path = if let Some(p) = explicit {
        Some(p.to_path_buf())
    } else {
        let local = PathBuf::from(".kakusu.toml");
        local.is_file().then_some(local)
    };

    let Some(path) = path else {
        return Ok(ProjectConfig::default());
    };

    let raw = fs::read_to_string(&path)
        .with_context(|| format!("reading config file {}", path.display()))?;
    // A TOML parser error can quote secrets from the offending line.
    toml::from_str(&raw).map_err(|err: toml::de::Error| {
        let offset = err.span().map_or(0, |span| span.start);
        let line = raw[..raw.floor_char_boundary(offset)].matches('\n').count() + 1;
        anyhow!("invalid TOML config {} near line {line}", path.display())
    })
}

fn build_pipeline_settings(
    common: &CommonOpts,
    style_override: Option<CliStyle>,
) -> Result<(PipelineConfig, Vec<CustomRule>)> {
    let project = load_project_config(common.config.as_deref())?;

    let preset = common
        .preset
        .map(Into::into)
        .or(project.preset)
        .unwrap_or_default();
    let style = style_override
        .map(Into::into)
        .or(project.style)
        .unwrap_or_default();
    let padding_px = common.padding.or(project.padding_px).unwrap_or(4);

    let mut regions = project.regions;
    for &r in &common.regions {
        let reg: Region = r.into();
        if !regions.contains(&reg) {
            regions.push(reg);
        }
    }

    let mut allowlist = project.allowlist.unwrap_or_default();
    for entry in &common.allow {
        if entry.contains('.')
            && !entry.contains('@')
            && !entry.chars().all(|c| c.is_ascii_digit() || c == '.')
        {
            allowlist.allow_domain(entry.clone());
        } else {
            allowlist.allow_exact(entry.clone());
        }
    }

    let config = PipelineConfig {
        preset,
        style,
        padding_px,
        regions,
        allowlist,
        detect_barcodes: common.barcodes || project.detect_barcodes,
        detect_qr_codes: !common.no_qr && project.detect_qr_codes.unwrap_or(true),
    };
    Ok((config, project.custom_rules))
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
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating output directory {}", parent.display()))?;
        }
        fs::write(path, png_bytes)
            .with_context(|| format!("writing redacted PNG to {}", path.display()))?;
    }
    Ok(())
}

fn read_clipboard_image(clipboard: &mut arboard::Clipboard) -> Result<RgbImage> {
    let img_data = clipboard
        .get_image()
        .map_err(|err| anyhow!("no image found on clipboard ({err})"))?;

    let width = u32::try_from(img_data.width).context("clipboard image width overflow")?;
    let height = u32::try_from(img_data.height).context("clipboard image height overflow")?;
    let rgba = img_data.bytes.into_owned();
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .context("clipboard image dimensions overflow")?;
    if rgba.len() < expected {
        bail!(
            "clipboard image buffer truncated ({} < {expected})",
            rgba.len()
        );
    }

    let mut rgb_bytes = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba[..expected].as_chunks::<4>().0 {
        rgb_bytes.extend_from_slice(&px[..3]);
    }
    RgbImage::from_raw(width, height, rgb_bytes)
        .ok_or_else(|| anyhow!("invalid RGB buffer from clipboard"))
}

fn write_clipboard_image(rgb: &RgbImage, original: &RgbImage) -> Result<()> {
    let (width, height) = rgb.dimensions();
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for px in rgb.pixels() {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    let mut clipboard = arboard::Clipboard::new().context("opening system clipboard")?;
    // OCR may take longer than the user's next copy. Check after preparing RGBA.
    if read_clipboard_image(&mut clipboard)? != *original {
        bail!("clipboard changed during scan, leaving it unchanged");
    }
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Owned(rgba),
        })
        .context("writing clean redacted image to clipboard")?;
    Ok(())
}

fn collect_image_files(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in inputs {
        if path.is_dir() {
            collect_dir_recursive(path, &mut files)?;
        } else if path.is_file() {
            files.push(path.clone());
        } else {
            bail!("path does not exist: {}", path.display());
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn collect_dir_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in
        fs::read_dir(dir).with_context(|| format!("reading directory {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir_recursive(&path, out)?;
        } else if is_supported_image(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            )
        })
}

fn run_check(args: &CheckArgs) -> Result<ExitCode> {
    let files = collect_image_files(&args.paths)?;
    let (config, custom_rules) = build_pipeline_settings(&args.common, None)?;

    let started = Instant::now();
    let backend = init_ocr_backend(args.common.engine)?;
    let backend_name = backend.name();
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;
    let pipeline = Pipeline::new(backend, detectors);

    let mut results = Vec::new();
    let mut files_with_secrets = 0usize;
    let mut total_detections = 0usize;

    for path in &files {
        let image = load_image(path)?;
        let (_ocr, detections) = pipeline.detect(&image, &config)?;
        if !detections.is_empty() {
            files_with_secrets += 1;
            total_detections += detections.len();
            if !args.json {
                eprintln!(
                    "LEAK  {} ({} finding(s)):",
                    path.display(),
                    detections.len()
                );
                for det in &detections {
                    eprintln!(
                        "  - [{}] {} (x={}, y={}, {}x{})",
                        det.kind.chip_label(),
                        det.reason,
                        det.rect.x,
                        det.rect.y,
                        det.rect.width,
                        det.rect.height
                    );
                }
            }
        }
        results.push(CheckFileReport {
            path: path.display().to_string(),
            detections,
        });
    }

    let elapsed_ms = started.elapsed().as_millis();
    if args.json {
        let report = CheckReport {
            backend: backend_name,
            checked_files: files.len(),
            files_with_secrets,
            total_detections,
            elapsed_ms,
            files: results,
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else if total_detections == 0 {
        println!(
            "kakusu check: OK — scanned {} image(s) in {} ms, 0 secrets found.",
            files.len(),
            elapsed_ms
        );
    } else {
        eprintln!(
            "kakusu check: FAILED — found {} secret(s) across {} of {} image(s) in {} ms.",
            total_detections,
            files_with_secrets,
            files.len(),
            elapsed_ms
        );
    }

    Ok(if total_detections > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn run_redact(cli: &Cli) -> Result<ExitCode> {
    if cli.clipboard {
        return run_redact_clipboard(cli);
    }

    let Some(input) = cli.input.as_deref() else {
        bail!(
            "specify an input image/directory, `--clipboard`, or `kakusu check <paths...>`; run `kakusu --help`"
        );
    };

    if input.is_dir() {
        return run_redact_directory(input, cli);
    }

    if !cli.json && cli.output.is_none() {
        bail!("specify either `-o <out.png>` (or `-o -` for stdout) or `--json`");
    }

    let image = load_image(input)?;
    let (width, height) = image.dimensions();
    let (config, custom_rules) = build_pipeline_settings(&cli.common, cli.style)?;

    let started = Instant::now();
    let backend = init_ocr_backend(cli.common.engine)?;
    let backend_name = backend.name();
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;
    let pipeline = Pipeline::new(backend, detectors);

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
        return Ok(ExitCode::SUCCESS);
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

    Ok(ExitCode::SUCCESS)
}

fn run_redact_clipboard(cli: &Cli) -> Result<ExitCode> {
    let image =
        read_clipboard_image(&mut arboard::Clipboard::new().context("opening system clipboard")?)?;
    let (width, height) = image.dimensions();
    let (config, custom_rules) = build_pipeline_settings(&cli.common, cli.style)?;

    let started = Instant::now();
    let backend = init_ocr_backend(cli.common.engine)?;
    let backend_name = backend.name();
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;
    let pipeline = Pipeline::new(backend, detectors);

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
        return Ok(ExitCode::SUCCESS);
    }

    let output = pipeline.run(&image, &config)?;
    if let Some(out_path) = cli.output.as_deref() {
        let png_bytes = encode_clean_png(&output.redacted)?;
        write_output_png(out_path, &png_bytes)?;
        if out_path != Path::new("-") {
            eprintln!(
                "kakusu: redacted {} item(s) from clipboard in {} ms -> {}",
                output.detections.len(),
                started.elapsed().as_millis(),
                out_path.display()
            );
        }
    } else {
        write_clipboard_image(&output.redacted, &image)?;
        eprintln!(
            "kakusu: redacted {} item(s) in {} ms -> clipboard",
            output.detections.len(),
            started.elapsed().as_millis()
        );
    }

    Ok(ExitCode::SUCCESS)
}

fn run_redact_directory(input_dir: &Path, cli: &Cli) -> Result<ExitCode> {
    if cli.json {
        bail!("for directory inspection in JSON, use `kakusu check --json <dir>`");
    }
    let Some(out_dir) = cli.output.as_deref() else {
        bail!("batch directory redaction requires `-o <output-dir>`");
    };
    if out_dir == Path::new("-") {
        bail!("cannot write batch directory redaction to stdout (`-o -`)");
    }

    let files = collect_image_files(&[input_dir.to_path_buf()])?;
    let (config, custom_rules) = build_pipeline_settings(&cli.common, cli.style)?;

    let started = Instant::now();
    let backend = init_ocr_backend(cli.common.engine)?;
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;
    let pipeline = Pipeline::new(backend, detectors);

    let mut total_redacted = 0usize;
    for path in &files {
        let rel = path.strip_prefix(input_dir).unwrap_or(path);
        let mut dest = out_dir.join(rel);
        dest.set_extension("png");

        let image = load_image(path)?;
        let output = pipeline.run(&image, &config)?;
        let png_bytes = encode_clean_png(&output.redacted)?;
        write_output_png(&dest, &png_bytes)?;
        total_redacted += output.detections.len();
    }

    eprintln!(
        "kakusu: redacted {} image(s) ({} secret(s) hidden) in {} ms -> {}",
        files.len(),
        total_redacted,
        started.elapsed().as_millis(),
        out_dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(io::stderr)
        .init();

    let cli = Cli::parse();
    let result = match &cli.command {
        Some(Commands::Check(check_args)) => run_check(check_args),
        #[cfg(target_os = "macos")]
        Some(Commands::Capture(opts)) => agent::run(opts),
        #[cfg(not(target_os = "macos"))]
        Some(Commands::Capture(_)) => Err(anyhow!("Agent Shield capture requires macOS")),
        None => run_redact(&cli),
    };

    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("kakusu error: {err:#}");
            ExitCode::from(2)
        }
    }
}
