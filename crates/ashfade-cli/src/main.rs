//! Command-line interface for **AshFade**.
//!
//! Supports:
//! - Single-file redaction: `ashfade in.png -o out.png`
//! - Batch directory redaction: `ashfade docs/ -o clean-docs/`
//! - Direct clipboard redaction: `ashfade --clipboard`
//! - JSON detection reports: `ashfade --json in.png`
//! - Unix pipes: `ashfade - -o -`
//! - CI / pre-commit linting: `ashfade check docs/` (exits non-zero if secrets are found)
//! - Project-local `.ashfade.toml` custom rules & allowlists

use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use ashfade_core::{
    Allowlist, CustomRule, CustomRuleError, Detection, OcrBackend, OcrError, OcrOutput, Pipeline,
    PipelineConfig, Preset, RedactionStyle, Region, detectors_with_custom, encode_clean_png,
    redact_in_place,
};
use ashfade_ocr::OcrsBackend;
use clap::{Args, Parser, Subcommand, ValueEnum};
use image::RgbImage;
use serde::{Deserialize, Serialize};

/// 100% offline secret redactor and leak linter for screenshots.
#[derive(Debug, Parser)]
#[command(
    name = "ashfade",
    version,
    about,
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Subcommand (e.g. `ashfade check docs/`).
    #[command(subcommand)]
    command: Option<Commands>,

    /// Input image path (PNG/JPEG/WebP), directory (for batch redaction), or `-` for stdin.
    input: Option<PathBuf>,

    /// Output PNG path, output directory (for batch input), or `-` to write PNG bytes to stdout.
    #[arg(short, long, conflicts_with = "json")]
    output: Option<PathBuf>,

    /// Read the input screenshot from the system clipboard (and write the clean result back to
    /// the clipboard unless `-o` or `--json` is given).
    #[arg(long, conflicts_with = "input")]
    clipboard: bool,

    /// Output a JSON detection report to stdout instead of writing a redacted image.
    #[arg(long)]
    json: bool,

    /// Redaction visual style.
    #[arg(long, value_enum, conflicts_with = "json")]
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
    /// Manually check GitHub Releases for a newer version of AshFade and install verified updates.
    Update(UpdateArgs),
}

#[derive(Debug, Args)]
struct UpdateArgs {
    /// Only check whether a newer release is available without downloading or installing.
    #[arg(long)]
    check: bool,

    /// Output a machine-readable JSON update check report (implies `--check`).
    #[arg(long)]
    json: bool,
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

    /// Additional exact tokens (or DNS domains) to allowlist (repeatable).
    #[arg(long = "allow")]
    allow: Vec<String>,

    /// Additional email/host domain suffixes to allowlist (repeatable, e.g. `company.dev`).
    #[arg(long = "allow-domain")]
    allow_domains: Vec<String>,

    /// Pixel padding added around each detected secret box.
    #[arg(long)]
    padding: Option<u32>,

    /// Disable QR code detection (enabled by default).
    #[arg(long)]
    no_qr: bool,

    /// Offline OCR engine (`ocrs` portable pure-Rust default, or `vision` on macOS Neural Engine).
    #[arg(long, value_enum, default_value_t = CliEngine::Ocrs)]
    engine: CliEngine,

    /// Path to a TOML profile/rules file (auto-loads `.ashfade.toml` if present).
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
    Vision(ashfade_ocr::AppleVisionBackend),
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
                    ashfade_ocr::AppleVisionBackend::new()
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

/// Project-local `.ashfade.toml` or explicit `--config` profile.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProjectConfig {
    preset: Option<Preset>,
    style: Option<RedactionStyle>,
    padding_px: Option<u32>,
    detect_qr_codes: Option<bool>,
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
    let path = explicit.unwrap_or_else(|| Path::new(".ashfade.toml"));
    if explicit.is_none() && !path.try_exists()? && !path.is_symlink() {
        return Ok(ProjectConfig::default());
    }
    if !fs::metadata(path)
        .with_context(|| format!("reading config file {}", path.display()))?
        .is_file()
    {
        bail!("not a regular config file: {}", path.display());
    }
    let raw = fs::read_to_string(path)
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
        // Always register as an exact match so tokens with dots (JWTs, paths, versions) work.
        allowlist.allow_exact(entry.clone());
        if looks_like_dns_domain(entry) {
            allowlist.allow_domain(entry.clone());
        }
    }
    for domain in &common.allow_domains {
        allowlist.allow_domain(domain.clone());
    }

    let config = PipelineConfig {
        preset,
        style,
        padding_px,
        regions,
        allowlist,
        detect_qr_codes: !common.no_qr && project.detect_qr_codes.unwrap_or(true),
    };
    Ok((config, project.custom_rules))
}

fn looks_like_dns_domain(value: &str) -> bool {
    let trimmed = value.trim().trim_matches('.');
    trimmed.contains('.')
        && !trimmed.contains(['@', '/', '\\', '_', ' ', ':'])
        && !trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && trimmed.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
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
    let rgba = img_data.bytes.as_ref();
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

fn collect_image_files(inputs: &[PathBuf], exclude: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in inputs {
        if path.is_dir() {
            collect_dir_recursive(path, &mut files, &mut HashSet::new(), exclude)?;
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

fn collect_dir_recursive(
    dir: &Path,
    out: &mut Vec<PathBuf>,
    ancestors: &mut HashSet<PathBuf>,
    exclude: Option<&Path>,
) -> Result<()> {
    let real = dir
        .canonicalize()
        .with_context(|| format!("resolving {}", dir.display()))?;
    if Some(real.as_path()) == exclude || !ancestors.insert(real.clone()) {
        return Ok(());
    }
    for entry in
        fs::read_dir(dir).with_context(|| format!("reading directory {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        let kind = if kind.is_symlink() {
            match fs::metadata(&path) {
                Ok(meta) => meta.file_type(),
                Err(_) if !is_supported_image(&path) => continue,
                Err(err) => {
                    return Err(err).with_context(|| format!("resolving {}", path.display()));
                }
            }
        } else {
            kind
        };
        if kind.is_dir() {
            collect_dir_recursive(&path, out, ancestors, exclude)?;
        } else if is_supported_image(&path) {
            if !kind.is_file() {
                bail!("not a regular image file: {}", path.display());
            }
            out.push(path);
        }
    }
    ancestors.remove(&real);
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
    let files = collect_image_files(&args.paths, None)?;
    let (config, custom_rules) = build_pipeline_settings(&args.common, None)?;
    // Validate custom rules even if `files` is empty so config errors always fail cleanly.
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;

    let started = Instant::now();
    if files.is_empty() {
        let elapsed_ms = started.elapsed().as_millis();
        if args.json {
            let report = CheckReport {
                backend: match args.common.engine {
                    CliEngine::Ocrs => "ocrs-0.14",
                    CliEngine::Vision => "apple-vision",
                },
                checked_files: 0,
                files_with_secrets: 0,
                total_detections: 0,
                elapsed_ms,
                files: Vec::new(),
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            println!("ashfade check: OK — scanned 0 image(s) in {elapsed_ms} ms, 0 secrets found.");
        }
        return Ok(ExitCode::SUCCESS);
    }

    let backend = init_ocr_backend(args.common.engine)?;
    let backend_name = backend.name();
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
        if args.json {
            results.push(CheckFileReport {
                path: path.display().to_string(),
                detections,
            });
        }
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
            "ashfade check: OK — scanned {} image(s) in {} ms, 0 secrets found.",
            files.len(),
            elapsed_ms
        );
    } else {
        eprintln!(
            "ashfade check: FAILED — found {} secret(s) across {} of {} image(s) in {} ms.",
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
            "specify an input image/directory, `--clipboard`, or `ashfade check <paths...>`; run `ashfade --help`"
        );
    };

    if input.is_dir() {
        return run_redact_directory(input, cli);
    }

    if !cli.json && cli.output.is_none() {
        bail!("specify either `-o <out.png>` (or `-o -` for stdout) or `--json`");
    }

    let mut image = load_image(input)?;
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

    let (_, detections) = pipeline.detect(&image, &config)?;
    redact_in_place(&mut image, &detections, config.style);
    let png_bytes = encode_clean_png(&image)?;
    let out_path = cli.output.as_deref().expect("checked above");
    write_output_png(out_path, &png_bytes)?;

    if out_path != Path::new("-") {
        eprintln!(
            "ashfade: redacted {} item(s) in {} ms -> {}",
            detections.len(),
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

    if let Some(out_path) = cli.output.as_deref() {
        let mut image = image;
        let (_ocr, detections) = pipeline.detect(&image, &config)?;
        redact_in_place(&mut image, &detections, config.style);
        let png_bytes = encode_clean_png(&image)?;
        write_output_png(out_path, &png_bytes)?;
        if out_path != Path::new("-") {
            eprintln!(
                "ashfade: redacted {} item(s) from clipboard in {} ms -> {}",
                detections.len(),
                started.elapsed().as_millis(),
                out_path.display()
            );
        }
    } else {
        let output = pipeline.run(&image, &config)?;
        write_clipboard_image(&output.redacted, &image)?;
        eprintln!(
            "ashfade: redacted {} item(s) in {} ms -> clipboard",
            output.detections.len(),
            started.elapsed().as_millis()
        );
    }

    Ok(ExitCode::SUCCESS)
}

fn run_redact_directory(input_dir: &Path, cli: &Cli) -> Result<ExitCode> {
    if cli.json {
        bail!("for directory inspection in JSON, use `ashfade check --json <dir>`");
    }
    let Some(out_dir) = cli.output.as_deref() else {
        bail!("batch directory redaction requires `-o <output-dir>`");
    };
    if out_dir == Path::new("-") {
        bail!("cannot write batch directory redaction to stdout (`-o -`)");
    }
    if out_dir.is_file() {
        bail!(
            "batch output path is an existing file, expected a directory: {}",
            out_dir.display()
        );
    }

    // A repeated run into a nested directory must not ingest previous outputs.
    let source = input_dir.canonicalize()?;
    let output_root = if out_dir.try_exists()? {
        let root = out_dir.canonicalize()?;
        if source == root {
            bail!("batch output must not be the input directory");
        }
        Some(root)
    } else {
        None
    };
    let files = collect_image_files(&[input_dir.to_path_buf()], output_root.as_deref())?;
    // A symlinked input can point at a destination outside the source tree.
    let inputs = if output_root.is_some() {
        files
            .iter()
            .map(|file| file.canonicalize())
            .collect::<std::io::Result<HashSet<_>>>()?
    } else {
        HashSet::new()
    };
    let mut targets = HashSet::new();
    let mut jobs = Vec::with_capacity(files.len());
    for path in &files {
        let relative = path.strip_prefix(input_dir)?.with_extension("png");
        // Default Windows and macOS volumes fold filename case.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        let key = relative.to_string_lossy().to_lowercase();
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let key = relative.clone();
        if !targets.insert(key) {
            bail!("multiple inputs map to {}", relative.display());
        }
        let dest = out_dir.join(&relative);
        if relative
            .ancestors()
            .any(|part| !part.as_os_str().is_empty() && out_dir.join(part).is_symlink())
        {
            bail!(
                "batch output would follow a symbolic link: {}",
                dest.display()
            );
        }
        if dest.try_exists()? {
            if inputs.contains(&dest.canonicalize()?) {
                bail!("batch output would overwrite an input: {}", dest.display());
            }
            let meta = fs::metadata(&dest)?;
            if !meta.is_file() {
                bail!("not a regular batch output file: {}", dest.display());
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                bail!("batch output has multiple hard links: {}", dest.display());
            }
        }
        jobs.push((path, dest));
    }
    let (config, custom_rules) = build_pipeline_settings(&cli.common, cli.style)?;
    let detectors = detectors_with_custom(&config.regions, &custom_rules)?;

    let started = Instant::now();
    if jobs.is_empty() {
        eprintln!(
            "ashfade: redacted 0 image(s) (0 secret(s) hidden) in {} ms -> {}",
            started.elapsed().as_millis(),
            out_dir.display()
        );
        return Ok(ExitCode::SUCCESS);
    }

    let backend = init_ocr_backend(cli.common.engine)?;
    let pipeline = Pipeline::new(backend, detectors);
    let total_redacted = execute_batch_jobs(&pipeline, &config, jobs)?;

    eprintln!(
        "ashfade: redacted {} image(s) ({} secret(s) hidden) in {} ms -> {}",
        files.len(),
        total_redacted,
        started.elapsed().as_millis(),
        out_dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// Pipelines PNG encoding + disk writes on a background thread while the main thread runs OCR
/// on the next image (bounded channel = 2 keeps peak RAM low).
fn execute_batch_jobs<B: OcrBackend>(
    pipeline: &Pipeline<B>,
    config: &PipelineConfig,
    jobs: Vec<(&PathBuf, PathBuf)>,
) -> Result<usize> {
    let mut total_redacted = 0usize;
    let (tx, rx) = std::sync::mpsc::sync_channel::<(PathBuf, RgbImage)>(2);
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> Result<()> {
            for (dest, img) in rx {
                let png_bytes = encode_clean_png(&img)?;
                write_output_png(&dest, &png_bytes)?;
            }
            Ok(())
        });

        let mut producer_err = None;
        for (path, dest) in jobs {
            let mut image = match load_image(path) {
                Ok(img) => img,
                Err(err) => {
                    producer_err = Some(err);
                    break;
                }
            };
            let (_, detections) = match pipeline.detect(&image, config) {
                Ok(res) => res,
                Err(err) => {
                    producer_err = Some(err.into());
                    break;
                }
            };
            redact_in_place(&mut image, &detections, config.style);
            total_redacted += detections.len();
            if tx.send((dest, image)).is_err() {
                break;
            }
        }
        drop(tx);
        let write_res = writer
            .join()
            .map_err(|_| anyhow!("batch writer thread panicked"))?;
        if let Some(err) = producer_err {
            return Err(err);
        }
        write_res?;
        Ok(total_redacted)
    })
}

#[derive(Debug, Serialize)]
struct UpdateJsonReport {
    current: String,
    latest: String,
    latest_tag: String,
    update_available: bool,
    signing_configured: bool,
    can_install: bool,
    release_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

fn run_update(args: &UpdateArgs) -> Result<ExitCode> {
    let current_exe = std::env::current_exe().context("locating current ashfade executable")?;
    let check = ashfade_update::check_for_updates(
        env!("CARGO_PKG_VERSION"),
        &current_exe,
        ashfade_update::BinaryRole::Cli,
    )?;

    if args.json {
        let report = UpdateJsonReport {
            current: check.current.to_string(),
            latest: check.latest.to_string(),
            latest_tag: check.latest_tag.clone(),
            update_available: check.status == ashfade_update::UpdateStatus::Available,
            signing_configured: check.signing_configured,
            can_install: check.can_auto_install(),
            release_url: check.release_url.clone(),
            note: check.install_unavailable_reason().map(str::to_owned),
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(ExitCode::SUCCESS);
    }

    if check.status == ashfade_update::UpdateStatus::UpToDate {
        eprintln!("ashfade: already up to date (v{})", check.current);
        return Ok(ExitCode::SUCCESS);
    }

    if args.check {
        eprintln!(
            "ashfade: update available v{} -> {}",
            check.current, check.latest_tag
        );
        eprintln!("  release: {}", check.release_url);
        if let Some(reason) = check.install_unavailable_reason() {
            eprintln!("  note:    {reason}");
        }
        return Ok(ExitCode::SUCCESS);
    }

    if !check.can_auto_install() {
        let reason = check
            .install_unavailable_reason()
            .unwrap_or("automatic installation unavailable");
        bail!(
            "update {} is available ({}) but cannot be auto-installed: {reason}",
            check.latest_tag,
            check.release_url
        );
    }

    let ashfade_update::InstallCapability::CanInstall(target) = check.install_capability else {
        bail!("install target unavailable");
    };
    eprintln!(
        "ashfade: downloading & verifying {} (Ed25519 + SHA-256) ...",
        check.latest_tag
    );
    let installed = ashfade_update::download_and_install(
        env!("CARGO_PKG_VERSION"),
        &check.latest_tag,
        &target,
    )?;
    eprintln!(
        "ashfade: updated to {} (sha256 {}...)",
        installed.tag,
        &installed.archive_sha256[..12]
    );
    for path in &installed.updated_paths {
        eprintln!("  updated: {}", path.display());
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    ashfade_update::cleanup_previous_update_artifacts();

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(io::stderr)
        .init();

    let cli = Cli::parse();
    let result = match &cli.command {
        Some(Commands::Check(check_args)) => run_check(check_args),
        Some(Commands::Update(update_args)) => run_update(update_args),
        None => run_redact(&cli),
    };

    match result {
        Ok(code) => code,
        Err(err) => {
            // The regex error chain includes the full configured pattern.
            match err.downcast_ref::<CustomRuleError>() {
                Some(CustomRuleError::InvalidRegex { .. }) => {
                    eprintln!("ashfade error: invalid regex in custom rule");
                }
                Some(CustomRuleError::MissingGroup { group, .. }) => {
                    eprintln!("ashfade error: missing capture group {group} in custom rule");
                }
                None => eprintln!("ashfade error: {err:#}"),
            }
            ExitCode::from(2)
        }
    }
}
