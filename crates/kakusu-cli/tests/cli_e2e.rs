//! End-to-end integration tests for the `kakusu` CLI binary:
//! file I/O, JSON report, stdin/stdout pipe, `kakusu check` CI linter, and custom TOML rules.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn kakusu_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kakusu")
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .join("kakusu-ocr")
        .join("tests")
        .join("fixtures")
        .join("terminal_env_fake.png")
}

#[test]
fn cli_json_report_detects_all_five_fixture_secrets() {
    let output = Command::new(kakusu_bin())
        .arg("--json")
        .arg(fixture_path())
        .output()
        .expect("run kakusu --json");

    assert!(
        output.status.success(),
        "kakusu --json failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid JSON stdout");
    assert_eq!(report["backend"], "ocrs-0.14");
    assert_eq!(
        report["detections"].as_array().map(Vec::len),
        Some(5),
        "report={report}"
    );
}

#[test]
fn cli_pipe_stdin_to_stdout_produces_clean_png() {
    let input_bytes = fs::read(fixture_path()).expect("read fixture PNG");

    let mut child = Command::new(kakusu_bin())
        .args(["-", "-o", "-", "--style", "pixelate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn kakusu pipe");

    child
        .stdin
        .take()
        .expect("stdin handle")
        .write_all(&input_bytes)
        .expect("write stdin");

    let output = child.wait_with_output().expect("wait for kakusu pipe");
    assert!(
        output.status.success(),
        "kakusu pipe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.starts_with(b"\x89PNG\r\n\x1a\n"));
    for forbidden in [b"eXIf", b"tEXt", b"iTXt", b"zTXt"] {
        assert!(!output.stdout.windows(4).any(|w| w == forbidden));
    }
}

#[test]
fn cli_check_fails_on_leaked_screenshot_and_passes_after_redaction() {
    // 1. Dirty fixture must exit with code 1.
    let dirty = Command::new(kakusu_bin())
        .args(["check", "--json"])
        .arg(fixture_path())
        .output()
        .expect("run kakusu check on dirty fixture");
    assert_eq!(dirty.status.code(), Some(1));
    let report: serde_json::Value =
        serde_json::from_slice(&dirty.stdout).expect("valid check JSON");
    assert_eq!(report["files_with_secrets"], 1);
    assert_eq!(report["total_detections"], 5);

    // 2. Redact the fixture to a temporary PNG, then `kakusu check` must pass with exit code 0!
    let tmp_clean =
        std::env::temp_dir().join(format!("kakusu_check_clean_{}.png", std::process::id()));
    let redact = Command::new(kakusu_bin())
        .arg(fixture_path())
        .arg("-o")
        .arg(&tmp_clean)
        .output()
        .expect("redact fixture");
    assert!(redact.status.success());

    let clean = Command::new(kakusu_bin())
        .args(["check", "--json"])
        .arg(&tmp_clean)
        .output()
        .expect("run kakusu check on clean image");
    let _ = fs::remove_file(&tmp_clean);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "expected clean redacted image to pass `kakusu check`, got stdout={} stderr={}",
        String::from_utf8_lossy(&clean.stdout),
        String::from_utf8_lossy(&clean.stderr)
    );
}

#[test]
fn cli_batch_directory_redaction_produces_clean_pngs() {
    let base = std::env::temp_dir().join(format!("kakusu_batch_e2e_{}", std::process::id()));
    let in_dir = base.join("in").join("nested");
    let out_dir = base.join("out");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&in_dir).expect("create batch input dir");
    fs::copy(fixture_path(), in_dir.join("shot.png")).expect("copy fixture");

    let redact = Command::new(kakusu_bin())
        .arg(base.join("in"))
        .arg("-o")
        .arg(&out_dir)
        .args(["--style", "label"])
        .output()
        .expect("run kakusu batch directory");
    assert!(
        redact.status.success(),
        "batch redact failed: {}",
        String::from_utf8_lossy(&redact.stderr)
    );
    assert!(out_dir.join("nested").join("shot.png").is_file());

    let check = Command::new(kakusu_bin())
        .arg("check")
        .arg(&out_dir)
        .output()
        .expect("run kakusu check on batch output");
    let _ = fs::remove_dir_all(&base);
    assert_eq!(
        check.status.code(),
        Some(0),
        "expected batch redacted directory to pass check: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn cli_apple_vision_engine_detects_all_five_fixture_secrets() {
    let output = Command::new(kakusu_bin())
        .args(["--engine", "vision", "--json"])
        .arg(fixture_path())
        .output()
        .expect("run kakusu --engine vision --json");

    assert!(
        output.status.success(),
        "kakusu --engine vision failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid JSON stdout");
    assert_eq!(report["backend"], "apple-vision");
    assert_eq!(
        report["detections"].as_array().map(Vec::len),
        Some(5),
        "report={report}"
    );
}
