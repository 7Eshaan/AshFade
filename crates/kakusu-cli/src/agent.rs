//! No working-directory policy, output paths, clipboard access or raw capture mode.
use super::{CaptureArgs, CliEngine, init_ocr_backend};
use anyhow::{Result, anyhow, ensure};
use kakusu_core::{CustomRule, Region};
use kakusu_live::{Agent, Policy, Rules};
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Deserialize)]
struct Settings {
    live: Policy,
    custom_rules: Vec<CustomRule>,
    regions: Vec<Region>,
    detect_barcodes: bool,
    padding_px: u32,
    ocr_engine: String,
}

fn settings(raw: &str) -> Result<(Policy, Rules, CliEngine)> {
    let invalid = || anyhow!("Invalid Shield preferences. Review config.toml in Kakusu.");
    ensure!(kakusu_live::complete(raw), "Incomplete Shield preferences");
    let cfg: Settings = toml::from_str(raw).map_err(|_| invalid())?;
    ensure!(cfg.live.valid(), "Invalid Shield policy");
    ensure!(
        !cfg.live.review_required,
        "Confirm the source in Live Shield first"
    );
    let rules = Rules::new(
        &cfg.regions,
        &cfg.custom_rules,
        cfg.padding_px,
        cfg.detect_barcodes,
    )
    .ok_or_else(invalid)?;
    let engine = match cfg.ocr_engine.as_str() {
        "auto" | "apple_vision" => CliEngine::Vision,
        "ocrs" => CliEngine::Ocrs,
        _ => return Err(invalid()),
    };
    Ok((cfg.live, rules, engine))
}

// A tiny bounded, literal request grammar. No file names or settings can
// be supplied by the client. EOF before the first request never starts capture.
fn request(input: &mut impl BufRead) -> Result<bool> {
    let mut line = Vec::new();
    if input.take(10).read_until(b'\n', &mut line)? == 0 {
        return Ok(false);
    }
    ensure!(
        line == b"capture\n" || line == b"capture\r\n",
        "Expected capture followed by a newline"
    );
    Ok(true)
}

pub(super) fn run(args: &CaptureArgs) -> Result<ExitCode> {
    ensure!(
        args.shield && args.stdout != args.stdio,
        "Use --shield with --stdout or --stdio"
    );
    let mut input = io::stdin().lock();
    if args.stdio && !request(&mut input)? {
        return Ok(ExitCode::SUCCESS);
    }
    let path = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| anyhow!("No Shield configuration directory"))?
        .join("kakusu/config.toml");
    let load = || {
        fs::read_to_string(&path)
            .map_err(|_| anyhow!("Save a policy in Live Shield before capture"))
    };
    let raw = load()?;
    let (policy, rules, engine) = settings(&raw)?;
    let backend = init_ocr_backend(engine).map_err(|_| anyhow!("Shield OCR unavailable"))?;
    let mut agent = Agent::start(&policy, rules).map_err(|e| anyhow!(e))?;
    let mut output = io::stdout().lock();
    loop {
        ensure!(
            load()? == raw,
            "Shield preferences changed. Restart the client."
        );
        let frame = agent.observe(&backend).map_err(|e| anyhow!(e))?;
        ensure!(
            load()? == raw,
            "Shield preferences changed. Restart the client."
        );
        if args.stdio {
            let header = serde_json::json!({"version":1,"bytes":frame.png.len(),"content":frame.content,"display_points":frame.display});
            writeln!(output, "{header}")?;
        }
        output.write_all(&frame.png)?;
        output.flush()?;
        if !args.stdio || !request(&mut input)? {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[test]
fn protocol_requires_complete_bounded_requests() {
    let mut input = &b"capture\ncapture\r\n"[..];
    assert!(request(&mut input).unwrap());
    assert!(request(&mut input).unwrap());
    assert!(!request(&mut input).unwrap());
    for bad in ["capture", "capture x\n", "raw\n", "capture --no-qr\n"] {
        assert!(request(&mut bad.as_bytes()).is_err());
    }
}
