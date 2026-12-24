//! End-to-end integration tests for the `ashfade` CLI binary:
//! file I/O, JSON report, stdin/stdout pipe, `ashfade check` CI linter, and custom TOML rules.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn ashfade_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ashfade")
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .join("ashfade-ocr")
        .join("tests")
        .join("fixtures")
        .join("terminal_env_fake.png")
}

#[test]
fn cli_json_report_detects_all_five_fixture_secrets() {
    let output = Command::new(ashfade_bin())
        .arg("--json")
        .arg(fixture_path())
        .output()
        .expect("run ashfade --json");

    assert!(
        output.status.success(),
        "ashfade --json failed: {}",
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

    let mut child = Command::new(ashfade_bin())
        .args(["-", "-o", "-", "--style", "pixelate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ashfade pipe");

    child
        .stdin
        .take()
        .expect("stdin handle")
        .write_all(&input_bytes)
        .expect("write stdin");

    let output = child.wait_with_output().expect("wait for ashfade pipe");
    assert!(
        output.status.success(),
        "ashfade pipe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.starts_with(b"\x89PNG\r\n\x1a\n"));
    let mut chunks = &output.stdout[8..];
    while !chunks.is_empty() {
        let len = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        assert!(matches!(&chunks[4..8], b"IHDR" | b"IDAT" | b"IEND"));
        chunks = &chunks[len + 12..];
    }
    image::load_from_memory(&output.stdout).expect("decodable PNG");
}

#[test]
fn cli_check_fails_on_leaked_screenshot_and_passes_after_redaction() {
    // 1. Dirty fixture must exit with code 1.
    let dirty = Command::new(ashfade_bin())
        .args(["check", "--json"])
        .arg(fixture_path())
        .output()
        .expect("run ashfade check on dirty fixture");
    assert_eq!(dirty.status.code(), Some(1));
    let report: serde_json::Value =
        serde_json::from_slice(&dirty.stdout).expect("valid check JSON");
    assert_eq!(report["files_with_secrets"], 1);
    assert_eq!(report["total_detections"], 5);

    // 2. Redact the fixture to a temporary PNG, then `ashfade check` must pass with exit code 0!
    let tmp_clean =
        std::env::temp_dir().join(format!("ashfade_check_clean_{}.png", std::process::id()));
    let redact = Command::new(ashfade_bin())
        .arg(fixture_path())
        .arg("-o")
        .arg(&tmp_clean)
        .output()
        .expect("redact fixture");
    assert!(redact.status.success());

    let clean = Command::new(ashfade_bin())
        .args(["check", "--json"])
        .arg(&tmp_clean)
        .output()
        .expect("run ashfade check on clean image");
    let _ = fs::remove_file(&tmp_clean);
    assert_eq!(
        clean.status.code(),
        Some(0),
        "expected clean redacted image to pass `ashfade check`, got stdout={} stderr={}",
        String::from_utf8_lossy(&clean.stdout),
        String::from_utf8_lossy(&clean.stderr)
    );
}

#[test]
fn cli_batch_directory_redaction_produces_clean_pngs() {
    let base = std::env::temp_dir().join(format!("ashfade_batch_e2e_{}", std::process::id()));
    let in_dir = base.join("in").join("nested");
    let out_dir = base.join("out");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&in_dir).expect("create batch input dir");
    fs::copy(fixture_path(), in_dir.join("shot.png")).expect("copy fixture");

    let redact = Command::new(ashfade_bin())
        .arg(base.join("in"))
        .arg("-o")
        .arg(&out_dir)
        .args(["--style", "label"])
        .output()
        .expect("run ashfade batch directory");
    assert!(
        redact.status.success(),
        "batch redact failed: {}",
        String::from_utf8_lossy(&redact.stderr)
    );
    assert!(out_dir.join("nested").join("shot.png").is_file());

    let check = Command::new(ashfade_bin())
        .arg("check")
        .arg(&out_dir)
        .output()
        .expect("run ashfade check on batch output");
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
    let output = Command::new(ashfade_bin())
        .args(["--engine", "vision", "--json"])
        .arg(fixture_path())
        .output()
        .expect("run ashfade --engine vision --json");

    assert!(
        output.status.success(),
        "ashfade --engine vision failed: {}",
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

#[test]
fn debug_ocr_logs_do_not_contain_recognized_words() {
    for engine in [
        "ocrs",
        #[cfg(target_os = "macos")]
        "vision",
    ] {
        let result = Command::new(ashfade_bin())
            .env("RUST_LOG", "ashfade_ocr=debug")
            .args(["--engine", engine, "--json"])
            .arg(fixture_path())
            .output()
            .unwrap();
        assert!(result.status.success());
        let log = String::from_utf8(result.stderr).unwrap();
        assert!(
            log.contains("OCR complete"),
            "debug logging must actually run"
        );
        for canary in [
            "AKIA",
            "EXAMPLE",
            "postgres",
            "203.0.113",
            "127.0.0.1",
            "words=",
        ] {
            assert!(!log.contains(canary), "{engine} printed recognized text");
        }
    }
}

#[test]
fn invalid_project_config_does_not_echo_allowlisted_values() {
    let path = std::env::temp_dir().join(format!("ashfade-invalid-{}.toml", std::process::id()));
    fs::File::create_new(&path)
        .unwrap()
        .write_all(b"[allowlist]\nexact = [\"FAKE_CANARY\", ?]\n")
        .unwrap();
    let result = Command::new(ashfade_bin())
        .arg("--config")
        .arg(&path)
        .arg("--json")
        .arg(fixture_path())
        .output();
    fs::remove_file(path).unwrap();
    let output = result.unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("near line 2"));
    assert!(!error.contains("FAKE_CANARY"));
}

#[test]
fn cli_flags_and_json_match_pipeline_on_real_qr_fixture() {
    use ashfade_core::{Detection, Pipeline, PipelineConfig, SecretKind};
    use ashfade_ocr::OcrsBackend;

    let input = fixture_path().with_file_name("twofa_qr_modal_fake.png");
    let image = image::open(&input).unwrap().into_rgb8();
    let pipeline = Pipeline::with_defaults(OcrsBackend::from_embedded().unwrap(), &[]);
    for (qr, padding_px) in [(true, 12), (false, 4)] {
        let mut config = PipelineConfig {
            padding_px,
            detect_qr_codes: qr,
            ..Default::default()
        };
        let mut command = Command::new(ashfade_bin());
        command
            .arg(&input)
            .args(["--json", "--padding", &padding_px.to_string()]);
        if qr {
            command.args(["--allow", "alice@acme-corp.io"]);
            config.allowlist.allow_exact("alice@acme-corp.io");
        } else {
            command.arg("--no-qr");
        }
        let result = command.output().unwrap();
        assert!(result.status.success());
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let actual: Vec<Detection> = serde_json::from_value(report["detections"].clone()).unwrap();
        let (_, expected) = pipeline.detect(&image, &config).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 1);
        assert_eq!(
            actual[0].kind,
            if qr {
                SecretKind::QrCode
            } else {
                SecretKind::Email
            }
        );
    }
}

#[test]
fn cli_rejects_nonexistent_capture_groups() {
    let path = std::env::temp_dir().join(format!("ashfade-bad-group-{}.toml", std::process::id()));
    fs::File::create_new(&path)
        .unwrap()
        .write_all(b"[[custom_rules]]\nname='demo'\npattern='Ref: ([0-9]+)'\ncapture_group=2\n")
        .unwrap();
    let result = Command::new(ashfade_bin())
        .arg("--config")
        .arg(&path)
        .arg("--json")
        .arg(fixture_path())
        .output();
    fs::remove_file(path).unwrap();
    let output = result.unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("missing capture group 2")
    );
}

#[test]
fn batch_rejects_colliding_png_paths_before_any_write() {
    let root = std::env::temp_dir().join(format!("ashfade-collision-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for name in ["shot.jpg", "shot.png"] {
        fs::copy(fixture_path(), root.join(name)).unwrap();
    }
    let dest = root.join("clean");
    let output = Command::new(ashfade_bin())
        .arg(&root)
        .arg("-o")
        .arg(&dest)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("multiple inputs"));
    assert!(!dest.exists());
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn batch_skips_cycles_and_existing_nested_output_and_refuses_output_links() {
    let root = std::env::temp_dir().join(format!("ashfade-cycle-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(&root, root.join("again")).unwrap();
    fs::copy(fixture_path(), root.join("shot.png")).unwrap();
    let dest = root.join("clean");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("old.png"), b"invalid").unwrap();
    let mut cmd = Command::new(ashfade_bin());
    cmd.arg(&root).arg("-o").arg(&dest);
    assert!(cmd.output().unwrap().status.success());
    assert!(dest.join("shot.png").is_file());
    assert!(!dest.join("clean").exists());
    fs::remove_file(dest.join("shot.png")).unwrap();
    std::os::unix::fs::symlink(dest.join("old.png"), dest.join("shot.png")).unwrap();
    assert_eq!(cmd.output().unwrap().status.code(), Some(2));
    assert_eq!(fs::read(dest.join("old.png")).unwrap(), b"invalid");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_regex_never_echoes_the_pattern_or_rule_name() {
    let root = std::env::temp_dir().join(format!("ashfade-regex-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join(".ashfade.toml"),
        "[[custom_rules]]\nname='fakePrivateName'\npattern='fakePrivatePattern('",
    )
    .unwrap();
    let output = Command::new(ashfade_bin())
        .current_dir(&root)
        .arg("check")
        .arg(fixture_path())
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("fakePrivate"));
}

#[test]
fn batch_never_writes_into_its_own_inputs() {
    let root = std::env::temp_dir().join(format!("ashfade-alias-{}", std::process::id()));
    let input = root.join("screens");
    fs::create_dir_all(&input).unwrap();
    let original = input.join("shot.png");
    fs::copy(fixture_path(), &original).unwrap();
    // Writing to a parent is safe until another job maps back onto an input.
    let output = Command::new(ashfade_bin())
        .arg(&input)
        .arg("-o")
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success());
    let nested = input.join("screens");
    fs::create_dir(&nested).unwrap();
    fs::copy(fixture_path(), nested.join("shot.png")).unwrap();
    for dest in [&root, &input] {
        let output = Command::new(ashfade_bin())
            .arg(&input)
            .arg("-o")
            .arg(dest)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("batch output"));
    }
    #[cfg(unix)]
    {
        let dest = root.join("shared");
        fs::create_dir(&dest).unwrap();
        fs::hard_link(&original, dest.join("shot.png")).unwrap();
        let output = Command::new(ashfade_bin())
            .arg(&input)
            .arg("-o")
            .arg(&dest)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("hard links"));
        let external = dest.join("alias.png");
        fs::copy(fixture_path(), &external).unwrap();
        std::os::unix::fs::symlink(&external, input.join("alias.png")).unwrap();
        fs::remove_file(dest.join("shot.png")).unwrap();
        let output = Command::new(ashfade_bin())
            .arg(&input)
            .arg("-o")
            .arg(&dest)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("overwrite an input"));
        assert_eq!(
            fs::read(external).unwrap(),
            fs::read(fixture_path()).unwrap()
        );
    }
    assert_eq!(
        fs::read(original).unwrap(),
        fs::read(fixture_path()).unwrap()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_applies_project_rules_and_explicit_domain_exceptions() {
    let root = std::env::temp_dir().join(format!("ashfade-profile-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join(".ashfade.toml"),
        r#"
preset = "minimal"
[[custom_rules]]
name = "demo"
pattern = '(127[.]0[.]0[.]1)'
capture_group = 1
[allowlist]
exact = []
"#,
    )
    .unwrap();
    let input = fixture_path().with_file_name("safe_settings_fake.png");
    let output = Command::new(ashfade_bin())
        .current_dir(&root)
        .args(["check", "--json"])
        .arg(input)
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["total_detections"], 1);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("127.0.0.1"));
    let output = Command::new(ashfade_bin())
        .args(["check", "--no-qr", "--allow-domain", "acme-corp.io"])
        .arg(fixture_path().with_file_name("twofa_qr_modal_fake.png"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
}
