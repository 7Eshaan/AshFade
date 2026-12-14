//! End-to-end integration tests for the `kakusu` CLI binary (file I/O, JSON report, stdin/stdout pipe).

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
    // Verify clean PNG contains no metadata chunks.
    for forbidden in [b"eXIf", b"tEXt", b"iTXt", b"zTXt"] {
        assert!(!output.stdout.windows(4).any(|w| w == forbidden));
    }
}
