//! Criterion micro-benchmarks for `kakusu-core` detection, irreversible redaction,
//! and metadata-free PNG encoding.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use image::{Rgb, RgbImage};
use kakusu_core::{
    BBox, Confidence, Detection, Preset, RedactionStyle, Region, SecretKind, default_detectors,
    encode_clean_png, redact_in_place,
};

const SAMPLE_DOC: &str = "\
$ cat .env.production
AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE
STRIPE_SECRET=sk_live_51FakeStripeKey000000000000
GITHUB_TOKEN=ghp_1234567890abcdefghijklmnopqrstuvwx12
DATABASE_URL=postgres://admin:fakePass99@db.internal:5432/app
ADMIN_EMAIL=alice.dev@acme-corp.io
SERVER_IP=203.0.113.42
LOCAL_BIND=127.0.0.1
CARD=4242 4242 4242 4242
HOME=/Users/jdoe/Developer/secret-service
";

fn sample_detections_1080p() -> Vec<Detection> {
    vec![
        Detection {
            kind: SecretKind::ApiKey,
            confidence: Confidence::High,
            rect: BBox::new(320, 140, 340, 28),
            reason: "AWS key".into(),
            enabled: true,
        },
        Detection {
            kind: SecretKind::ApiKey,
            confidence: Confidence::High,
            rect: BBox::new(260, 196, 480, 28),
            reason: "Stripe key".into(),
            enabled: true,
        },
        Detection {
            kind: SecretKind::EnvSecret,
            confidence: Confidence::High,
            rect: BBox::new(390, 252, 420, 28),
            reason: "DB credentials".into(),
            enabled: true,
        },
        Detection {
            kind: SecretKind::Email,
            confidence: Confidence::High,
            rect: BBox::new(240, 308, 310, 28),
            reason: "Email".into(),
            enabled: true,
        },
        Detection {
            kind: SecretKind::NetworkAddress,
            confidence: Confidence::Medium,
            rect: BBox::new(210, 364, 190, 28),
            reason: "IPv4".into(),
            enabled: true,
        },
    ]
}

fn bench_detectors(c: &mut Criterion) {
    let detectors = default_detectors(&[Region::India, Region::Us, Region::Eu]);

    c.bench_function("detect/balanced_10_lines", |b| {
        b.iter(|| {
            let mut count = 0usize;
            for det in &detectors {
                count += det.detect(black_box(SAMPLE_DOC), Preset::Balanced).len();
            }
            black_box(count)
        });
    });

    c.bench_function("detect/paranoid_10_lines", |b| {
        b.iter(|| {
            let mut count = 0usize;
            for det in &detectors {
                count += det.detect(black_box(SAMPLE_DOC), Preset::Paranoid).len();
            }
            black_box(count)
        });
    });
}

fn bench_redaction_and_png(c: &mut Criterion) {
    let base_1080p = RgbImage::from_pixel(1920, 1080, Rgb([17, 20, 26]));
    let detections = sample_detections_1080p();

    for (name, style) in [
        ("redact/blur_1080p_5_boxes", RedactionStyle::Blur),
        ("redact/pixelate_1080p_5_boxes", RedactionStyle::Pixelate),
        ("redact/solid_1080p_5_boxes", RedactionStyle::Solid),
        ("redact/label_1080p_5_boxes", RedactionStyle::Label),
    ] {
        c.bench_function(name, |b| {
            let mut buf = base_1080p.clone();
            b.iter(|| {
                redact_in_place(black_box(&mut buf), black_box(&detections), style);
            });
        });
    }

    c.bench_function("encode/clean_png_1080p", |b| {
        b.iter(|| {
            let png = encode_clean_png(black_box(&base_1080p)).expect("encode PNG");
            black_box(png.len())
        });
    });
}

criterion_group!(benches, bench_detectors, bench_redaction_and_png);
criterion_main!(benches);
