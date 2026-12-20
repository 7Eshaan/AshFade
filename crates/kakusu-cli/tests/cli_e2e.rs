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

#[test]
fn debug_ocr_logs_do_not_contain_recognized_words() {
    for engine in [
        "ocrs",
        #[cfg(target_os = "macos")]
        "vision",
    ] {
        let result = Command::new(kakusu_bin())
            .env("RUST_LOG", "kakusu_ocr=debug")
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
    let path = std::env::temp_dir().join(format!("kakusu-invalid-{}.toml", std::process::id()));
    fs::File::create_new(&path)
        .unwrap()
        .write_all(b"[allowlist]\nexact = [\"FAKE_CANARY\", ?]\n")
        .unwrap();
    let result = Command::new(kakusu_bin())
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
    use kakusu_core::{Detection, Pipeline, PipelineConfig, SecretKind};
    use kakusu_ocr::OcrsBackend;

    let input = fixture_path().with_file_name("twofa_qr_modal_fake.png");
    let image = image::open(&input).unwrap().into_rgb8();
    let pipeline = Pipeline::with_defaults(OcrsBackend::from_embedded().unwrap(), &[]);
    for (qr, padding_px) in [(true, 12), (false, 4)] {
        let mut config = PipelineConfig {
            padding_px,
            detect_qr_codes: qr,
            ..Default::default()
        };
        let mut command = Command::new(kakusu_bin());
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
    let path = std::env::temp_dir().join(format!("kakusu-bad-group-{}.toml", std::process::id()));
    fs::File::create_new(&path)
        .unwrap()
        .write_all(b"[[custom_rules]]\nname='demo'\npattern='Ref: ([0-9]+)'\ncapture_group=2\n")
        .unwrap();
    let result = Command::new(kakusu_bin())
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
fn barcode_opt_in_controls_file_reports_and_check_independently_of_qr() {
    let input = fixture_path().with_file_name("barcode_fake.png");
    let profile = std::env::temp_dir().join(format!("kakusu_bars_{}.toml", std::process::id()));
    fs::write(
        &profile,
        "detect_barcodes = true\ndetect_qr_codes = false\n",
    )
    .unwrap();
    let configured = Command::new(kakusu_bin())
        .arg(&input)
        .args(["--json", "--config"])
        .arg(&profile)
        .output()
        .unwrap();
    fs::remove_file(&profile).unwrap();
    assert!(configured.status.success());
    let report: serde_json::Value = serde_json::from_slice(&configured.stdout).unwrap();
    assert_eq!(report["detections"][0]["kind"], "barcode");
    for on in [false, true] {
        let mut command = Command::new(kakusu_bin());
        command.args(["check", "--json", "--no-qr"]);
        if on {
            command.arg("--barcodes");
        }
        let result = command.arg(&input).output().unwrap();
        assert_eq!(result.status.code(), Some(i32::from(on)));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["total_detections"], u32::from(on));
    }
}

#[test]
fn capture_requires_explicit_protection_and_exactly_one_output_mode() {
    for args in [
        vec!["capture"],
        vec!["capture", "--stdout"],
        vec!["capture", "--shield"],
        vec!["capture", "--shield", "--stdout", "--stdio"],
        vec!["capture", "--shield", "--stdout", "--no-qr"],
        vec!["capture", "--shield", "--stdout", "--clipboard"],
    ] {
        let out = Command::new(kakusu_bin()).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(out.stdout, Vec::<u8>::new());
    }
}

#[test]
fn agent_rejects_invalid_input_without_screenshot_or_config_echo() {
    let root = std::env::temp_dir().join(format!("shield-invalid-{}", std::process::id()));
    let dir = root.join("kakusu");
    fs::create_dir_all(&dir).unwrap();
    for raw in [
        "",
        "live = 'FakeSensitiveValue'",
        "[live]\nonly='FakeSensitiveValue'",
    ] {
        fs::write(dir.join("config.toml"), raw).unwrap();
        let out = Command::new(kakusu_bin())
            .args(["capture", "--shield", "--stdout"])
            .env("XDG_CONFIG_HOME", &root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(out.stdout.len(), 0);
        assert!(!String::from_utf8_lossy(&out.stderr).contains("FakeSensitiveValue"));
    }
    fs::remove_file(dir.join("config.toml")).unwrap();
    fs::remove_dir(dir).unwrap();
    fs::remove_dir(root).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the synthetic source launched by smoke.sh"]
fn shield_hardware() {
    use std::io::{BufRead, BufReader, Read};
    let root = std::env::temp_dir().join(format!("shield-synthetic-{}", std::process::id()));
    let dir = root.join("kakusu");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let prefs = r#"
regions=[]
padding_px=8
detect_barcodes=false
custom_rules=[]
ocr_engine="apple_vision"

[live]
display=0
only="org.kakusu.SyntheticMotion"
blocked=[]
regions=[]
trigger=""
"#;
    fs::write(&path, prefs).unwrap();
    let client = |mode: &str| {
        let mut cmd = Command::new(kakusu_bin());
        cmd.args(["capture", "--shield", mode])
            .env("XDG_CONFIG_HOME", &root);
        cmd
    };
    let check = |png: &[u8]| {
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.ends_with(b"IEND\xaeB`\x82"));
        let img = image::load_from_memory(png).unwrap().into_rgb8();
        assert_eq!(img.dimensions(), (1920, 1080));
        let (x, y, _) = img
            .enumerate_pixels()
            .find(|(_, _, p)| p.0[0] > 245 && p.0[1] > 245 && p.0[2] > 245)
            .expect("synthetic control visible");
        let right = (x..1920).rev().find(|&i| img[(i, y)].0[0] > 245).unwrap();
        let edge = (y..1080)
            .take_while(|&j| img[(right - 4, j)].0[0] > 245)
            .count() as u32;
        assert!(edge > 15);
        for j in y + edge / 2 - 3..y + edge / 2 + 3 {
            for i in right - edge * 5..right - edge * 3 {
                assert_eq!(img[(i, j)].0, [0; 3]);
            }
        }
    };
    let out = client("--stdout").output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    check(&out.stdout);
    let mut proc = client("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = BufReader::new(proc.stdout.take().unwrap());
    for _ in 0..2 {
        proc.stdin
            .as_mut()
            .unwrap()
            .write_all(b"capture\n")
            .unwrap();
        let mut header = String::new();
        pipe.read_line(&mut header).unwrap();
        let v: serde_json::Value = serde_json::from_str(&header).unwrap();
        assert_eq!(v["version"], 1);
        assert!(v["content"]["width"].as_u64().unwrap() <= 1920);
        assert!(v["display_points"][2].as_f64().unwrap() > 0.);
        let mut png = vec![0; v["bytes"].as_u64().unwrap() as usize];
        pipe.read_exact(&mut png).unwrap();
        check(&png);
    }
    fs::write(
        &path,
        prefs.replace("trigger=\"\"", "trigger=\"\"\nreview_required=true"),
    )
    .unwrap();
    proc.stdin.take().unwrap().write_all(b"capture\n").unwrap();
    assert_eq!(proc.wait().unwrap().code(), Some(2));
    assert_eq!(pipe.fill_buf().unwrap().len(), 0);
    let denied = client("--stdout").output().unwrap();
    assert_eq!(denied.status.code(), Some(2));
    assert_eq!(denied.stdout.len(), 0);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn batch_rejects_colliding_png_paths_before_any_write() {
    let root = std::env::temp_dir().join(format!("kakusu-collision-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for name in ["shot.jpg", "shot.png"] {
        fs::copy(fixture_path(), root.join(name)).unwrap();
    }
    let dest = root.join("clean");
    let output = Command::new(kakusu_bin())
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
    let root = std::env::temp_dir().join(format!("kakusu-cycle-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(&root, root.join("again")).unwrap();
    fs::copy(fixture_path(), root.join("shot.png")).unwrap();
    let dest = root.join("clean");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("old.png"), b"invalid").unwrap();
    let mut cmd = Command::new(kakusu_bin());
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
    let root = std::env::temp_dir().join(format!("kakusu-regex-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join(".kakusu.toml"),
        "[[custom_rules]]\nname='fakePrivateName'\npattern='fakePrivatePattern('",
    )
    .unwrap();
    let output = Command::new(kakusu_bin())
        .current_dir(&root)
        .arg("check")
        .arg(fixture_path())
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("fakePrivate"));
}
