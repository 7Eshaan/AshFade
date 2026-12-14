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
