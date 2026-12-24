//! End-to-end recall test suite exercising the real embedded `ocrs 0.14` engine
//! through `ashfade_core::Pipeline` on synthetic dark-terminal and light-dashboard screenshots.
//!
//! All fixture images use clearly fake, documented test values (`AKIAIOSFODNN7EXAMPLE`,
//! RFC 5737 TEST-NET IPs `203.0.113.42` / `198.51.100.77`, and obviously-fake strings)
//! so secret scanners never flag the repository.

use std::path::Path;

use ashfade_core::{
    Pipeline, PipelineConfig, Preset, RedactionStyle, SecretKind, encode_clean_png,
};
use ashfade_ocr::OcrsBackend;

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
        "expected both AWS + Stripe API keys detected, got {:?}",
        output.detections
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
        "expected AWS key detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::Email),
        "expected email detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::NetworkAddress),
        "expected public IP detected, got {:?}",
        output.detections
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
        "expected both URL query secrets (`api_key` & `X-Amz-Signature`), got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::Token),
        "expected `Authorization: Bearer` token detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::ApiKey),
        "expected `X-API-Key` header value detected, got {:?}",
        output.detections
    );
    assert_eq!(
        output.detections.len(),
        4,
        "expected exactly 4 detections (localhost allowlisted), got {:?}",
        output.detections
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
        "expected both `curl -u admin:fakePass42` and `--token cli_secret_tok_7788`, got {:?}",
        output.detections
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
        "expected prompt + path + consistent identity propagation (>= 3 HostPath boxes), got {:?}",
        output.detections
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
        "expected Anthropic + xAI + Groq API keys detected, got {:?}",
        output.detections
    );
    assert!(
        kinds.contains(&SecretKind::Token),
        "expected Stripe `whsec_` webhook secret detected, got {:?}",
        output.detections
    );
    // `dev@example.com` must stay allowlisted
    assert_eq!(
        output.detections.len(),
        4,
        "expected exactly 4 detections (`dev@example.com` allowlisted), got {:?}",
        output.detections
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
        "expected account email detected, got {:?}",
        output.detections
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

#[cfg(target_os = "macos")]
fn ocr_shape_summary(ocr: &ashfade_core::OcrOutput) -> String {
    let parts: Vec<String> = ocr
        .lines
        .iter()
        .map(|line| {
            let mut chars = 0usize;
            let mut eq = 0usize;
            let mut amp = 0usize;
            let mut at = 0usize;
            let mut dot = 0usize;
            for w in &line.words {
                for c in w.text.chars() {
                    chars += 1;
                    match c {
                        '=' => eq += 1,
                        '&' => amp += 1,
                        '@' => at += 1,
                        '.' => dot += 1,
                        _ => {}
                    }
                }
            }
            let mut query_keys: Vec<(usize, usize)> = Vec::new();
            for w in &line.words {
                for part in w.text.split(['?', '&']).skip(1) {
                    if let Some((k, v)) = part.split_once('=') {
                        query_keys.push((k.chars().count(), v.chars().count()));
                    }
                }
            }
            let keys_note = if query_keys.is_empty() {
                String::new()
            } else {
                format!(" query_lengths={query_keys:?}")
            };
            format!(
                "(y={} h={} w={} words={} chars={} eq={} amp={} at={} dot={}{})",
                line.bbox.y,
                line.bbox.height,
                line.bbox.width,
                line.words.len(),
                chars,
                eq,
                amp,
                at,
                dot,
                keys_note
            )
        })
        .collect();
    format!("lines={} [{}]", ocr.lines.len(), parts.join(", "))
}

#[cfg(target_os = "macos")]
#[test]
fn recall_apple_vision_all_six_fixtures() {
    use ashfade_ocr::AppleVisionBackend;

    let backend = AppleVisionBackend::new().expect("Apple Vision available on macOS");
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        preset: Preset::Balanced,
        style: RedactionStyle::Blur,
        ..Default::default()
    };

    // 1. Dark terminal `.env` (5 secrets; 127.0.0.1 allowlisted)
    let out = pipeline
        .run(&load_fixture("terminal_env_fake.png"), &config)
        .expect("vision terminal scan");
    assert_eq!(
        out.detections.len(),
        5,
        "terminal={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );
    assert!(out.detections.iter().any(|d| d.kind == SecretKind::Email));

    // 2. Light dashboard (3 secrets; 127.0.0.1 allowlisted)
    let out = pipeline
        .run(&load_fixture("dashboard_light_fake.png"), &config)
        .expect("vision dashboard scan");
    assert_eq!(
        out.detections.len(),
        3,
        "dashboard={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );

    // 3. Browser URL query params + DevTools headers (4 secrets; localhost allowlisted)
    let out = pipeline
        .run(&load_fixture("browser_url_devtools_fake.png"), &config)
        .expect("vision browser scan");
    assert_eq!(
        out.detections.len(),
        4,
        "browser={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );

    // 4. Curl CLI + identity consistency (Apple Vision reads even muted-grey `whoami: jdoe`!)
    let out = pipeline
        .run(&load_fixture("curl_cli_terminal_fake.png"), &config)
        .expect("vision curl scan");
    let env_count = out
        .detections
        .iter()
        .filter(|d| d.kind == SecretKind::EnvSecret)
        .count();
    let host_count = out
        .detections
        .iter()
        .filter(|d| d.kind == SecretKind::HostPath)
        .count();
    assert_eq!(
        env_count,
        2,
        "curl env={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );
    assert!(
        host_count >= 4,
        "expected Apple Vision to catch prompt + path + both consistent `jdoe` & `prod-bastion-07` (>= 4 HostPath), got {:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );

    // 5. Modern AI/SaaS JSON keys (4 secrets; dev@example.com allowlisted)
    let out = pipeline
        .run(&load_fixture("modern_keys_json_fake.png"), &config)
        .expect("vision modern keys scan");
    assert_eq!(
        out.detections.len(),
        4,
        "modern={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );

    // 6. 2FA QR modal + email + post-redaction clean re-scan
    let out = pipeline
        .run(&load_fixture("twofa_qr_modal_fake.png"), &config)
        .expect("vision 2fa scan");
    assert_eq!(
        out.detections.len(),
        2,
        "twofa={:?} ocr={}",
        out.detections,
        ocr_shape_summary(&out.ocr)
    );
    let (_ocr2, remaining) = pipeline
        .detect(&out.redacted, &config)
        .expect("vision post-redaction check");
    assert_eq!(remaining, Vec::new(), "remaining={remaining:?}");
}

#[test]
fn portable_recheck_of_native_sample_exports() {
    use ashfade_core::{BBox, Confidence, Detection, redact_in_place};

    // Fixed native geometry makes the cross-engine regression portable. The
    // left edge of the credentials mask clips a slash in the database scheme.
    let image = image::load_from_memory(include_bytes!("../../../assets/demo/before.png"))
        .unwrap()
        .into_rgb8();
    assert_eq!(image.dimensions(), (980, 440));
    let boxes = [
        (SecretKind::ApiKey, BBox::new(235, 126, 240, 38)),
        (SecretKind::ApiKey, BBox::new(188, 180, 410, 34)),
        (SecretKind::EnvSecret, BBox::new(303, 230, 193, 35)),
        (SecretKind::Email, BBox::new(166, 283, 217, 34)),
        (SecretKind::NetworkAddress, BBox::new(143, 338, 147, 30)),
    ]
    .map(|(kind, rect)| Detection {
        kind,
        rect,
        confidence: Confidence::High,
        reason: String::new(),
        enabled: true,
    });
    let pipeline = Pipeline::with_defaults(OcrsBackend::from_embedded().unwrap(), &[]);
    for style in [
        RedactionStyle::Blur,
        RedactionStyle::Pixelate,
        RedactionStyle::Solid,
        RedactionStyle::Label,
    ] {
        let mut rendered = image.clone();
        redact_in_place(&mut rendered, &boxes, style);
        let (_, remaining) = pipeline
            .detect(&rendered, &PipelineConfig::default())
            .unwrap();
        assert_eq!(remaining, Vec::new(), "{style:?}");
    }
}
