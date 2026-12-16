//! End-to-end recall test suite exercising the real embedded `ocrs 0.14` engine
//! through `kakusu_core::Pipeline` on synthetic dark-terminal and light-dashboard screenshots.
//!
//! All fixture images use clearly fake, documented test values (`AKIAIOSFODNN7EXAMPLE`,
//! RFC 5737 TEST-NET IPs `203.0.113.42` / `198.51.100.77`, and obviously-fake strings)
//! so secret scanners never flag the repository.

use std::path::Path;

use kakusu_core::{Pipeline, PipelineConfig, Preset, RedactionStyle, SecretKind, encode_clean_png};
use kakusu_ocr::OcrsBackend;

fn load_fixture(name: &str) -> image::RgbImage {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    image::open(&path)
        .unwrap_or_else(|err| panic!("failed to open fixture {}: {err}", path.display()))
        .into_rgb8()
}

#[test]
fn recall_dark_terminal_env_fixture() {
    let img = load_fixture("terminal_env_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Blur,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let kinds: Vec<SecretKind> = output.detections.iter().map(|d| d.kind).collect();

    assert!(
        kinds.iter().filter(|&&k| k == SecretKind::ApiKey).count() >= 2,
        "expected both AWS + Stripe API keys detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::EnvSecret),
        "expected postgres credentials detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::Email),
        "expected email detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::NetworkAddress),
        "expected public IPv4 detected, got {:?}",
        output.detections
    );
    // 5 secrets detected; `127.0.0.1` must stay allowlisted.
    assert_eq!(
        output.detections.len(),
        5,
        "expected exactly 5 detections (127.0.0.1 allowlisted), got {:?}",
        output.detections
    );

    let png = encode_clean_png(&output.redacted).expect("clean PNG encodes");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn recall_light_dashboard_fixture() {
    let img = load_fixture("dashboard_light_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Label,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let kinds: Vec<SecretKind> = output.detections.iter().map(|d| d.kind).collect();

    assert!(
        kinds.contains(&SecretKind::ApiKey),
        "expected AWS key detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::Email),
        "expected email detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::NetworkAddress),
        "expected public IP detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert_eq!(
        output.detections.len(),
        3,
        "expected exactly 3 detections (127.0.0.1 allowlisted), got {:?}",
        output.detections
    );
}

#[test]
fn recall_browser_url_and_devtools_headers_fixture() {
    let img = load_fixture("browser_url_devtools_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Blur,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let kinds: Vec<SecretKind> = output.detections.iter().map(|d| d.kind).collect();

    assert!(
        kinds
            .iter()
            .filter(|&&k| k == SecretKind::EnvSecret)
            .count()
            >= 2,
        "expected both URL query secrets (`api_key` & `X-Amz-Signature`), got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::Token),
        "expected `Authorization: Bearer` token detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::ApiKey),
        "expected `X-API-Key` header value detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert_eq!(
        output.detections.len(),
        4,
        "expected exactly 4 detections (localhost allowlisted), got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
}

#[test]
fn recall_curl_cli_flags_and_identity_consistency_fixture() {
    let img = load_fixture("curl_cli_terminal_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Blur,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let env_count = output
        .detections
        .iter()
        .filter(|d| d.kind == SecretKind::EnvSecret)
        .count();
    let host_count = output
        .detections
        .iter()
        .filter(|d| d.kind == SecretKind::HostPath)
        .count();

    assert!(
        env_count >= 2,
        "expected both `curl -u admin:fakePass42` and `--token cli_secret_tok_7788`, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    // Verify underscore-reconstructed `--token cli_secret_tok_7788` is covered in full (not truncated).
    assert!(
        output
            .detections
            .iter()
            .any(|d| d.kind == SecretKind::EnvSecret && d.rect.x >= 700 && d.rect.width >= 200),
        "expected full `--token cli_secret_tok_7788` box (width >= 200px), got {:?}",
        output.detections
    );
    // Prompt identity, `/Users/jdoe/`, and consistent `prod-bastion-07` propagation
    assert!(
        host_count >= 3,
        "expected prompt + path + consistent identity propagation (>= 3 HostPath boxes), got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    // Benign `git push -u origin main` must not produce any false positives on that line
    assert!(
        !output
            .detections
            .iter()
            .any(|d| d.reason.contains("-u") && d.rect.y > 160),
        "unexpected false positive on `git push -u origin`: {:?}",
        output.detections
    );
}

#[test]
fn recall_modern_keys_json_fixture() {
    let img = load_fixture("modern_keys_json_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Label,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let kinds: Vec<SecretKind> = output.detections.iter().map(|d| d.kind).collect();

    assert!(
        kinds.iter().filter(|&&k| k == SecretKind::ApiKey).count() >= 3,
        "expected Anthropic + xAI + Groq API keys detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert!(
        kinds.contains(&SecretKind::Token),
        "expected Stripe `whsec_` webhook secret detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    // `dev@example.com` must stay allowlisted
    assert_eq!(
        output.detections.len(),
        4,
        "expected exactly 4 detections (`dev@example.com` allowlisted), got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
}

#[test]
fn recall_twofa_qr_modal_and_post_redaction_clean_check() {
    let img = load_fixture("twofa_qr_modal_fake.png");
    let backend = OcrsBackend::from_embedded().expect("embedded ocrs loads");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Blur,
        ..Default::default()
    };

    let output = pipeline.run(&img, &config).expect("pipeline succeeds");
    let kinds: Vec<SecretKind> = output.detections.iter().map(|d| d.kind).collect();

    assert!(
        kinds.contains(&SecretKind::QrCode),
        "expected 2FA TOTP QR code detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::Email),
        "expected account email detected, got {:?} (ocr={:?})",
        output.detections,
        output.ocr.lines
    );
    assert_eq!(
        output.detections.len(),
        2,
        "expected exactly 2 detections (QR + email), got {:?}",
        output.detections
    );

    // Re-scanning the redacted output must find 0 remaining secrets and 0 surviving QR codes!
    let (_ocr2, remaining) = pipeline
        .detect(&output.redacted, &config)
        .expect("re-scan succeeds");
    assert_eq!(
        remaining,
        Vec::new(),
        "secrets or QR code survived redaction: {remaining:?}"
    );
}
