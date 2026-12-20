//! Pixel-level regressions for the synthetic corpus. Run with --nocapture to see metrics.
//! Ground truth is the visible ink extent, independent of OCR or detector coordinates.
//! Coordinates are (left, top, right exclusive, bottom exclusive). A wrapped value
//! gets one region per visible line. Keep-out areas guard nearby harmless content.

#[cfg(target_os = "windows")]
#[path = "coverage/windows.rs"]
mod native_windows;

use std::path::Path;
use std::time::{Duration, Instant};

use kakusu_core::{BBox, OcrBackend, Pipeline, PipelineConfig, SecretKind};
use kakusu_ocr::OcrsBackend;

type Bounds = (u32, u32, u32, u32);

struct Sample {
    file: &'static str,
    sensitive: &'static [Bounds],
    keep: &'static [Bounds],
}

const DASHBOARD: &[Bounds] = &[
    (154, 107, 476, 127),
    (139, 175, 451, 200),
    (151, 244, 313, 263),
];
const CORPUS: &[Sample] = &[
    Sample {
        file: "terminal_env_fake.png",
        sensitive: &[
            (257, 87, 510, 104),
            (207, 138, 650, 159),
            (334, 189, 535, 207),
            (181, 241, 459, 263),
            (156, 293, 306, 310),
        ],
        keep: &[(28, 30, 296, 60), (565, 188, 800, 210)],
    },
    Sample {
        file: "dashboard_light_fake.png",
        sensitive: DASHBOARD,
        keep: &[(32, 308, 407, 334)],
    },
    Sample {
        file: "browser_url_devtools_fake.png",
        sensitive: &[
            (554, 57, 780, 76),
            (976, 57, 1158, 73),
            (323, 170, 743, 191),
            (177, 220, 571, 242),
        ],
        keep: &[(30, 273, 465, 296), (805, 57, 952, 73)],
    },
    Sample {
        file: "curl_cli_terminal_fake.png",
        sensitive: &[
            (29, 61, 256, 80),
            (440, 61, 621, 77),
            (727, 61, 942, 80),
            (228, 123, 279, 146),
            (135, 258, 186, 280),
            (308, 258, 504, 280),
        ],
        keep: &[(28, 188, 358, 213)],
    },
    Sample {
        file: "modern_keys_json_fake.png",
        sensitive: &[
            (212, 101, 724, 120),
            (188, 157, 633, 176),
            (142, 213, 633, 232),
            (154, 269, 656, 288),
        ],
        keep: &[(50, 322, 415, 347)],
    },
    Sample {
        file: "twofa_qr_modal_fake.png",
        sensitive: &[(160, 167, 396, 190), (546, 92, 774, 320)],
        keep: &[(40, 220, 285, 240)],
    },
    Sample {
        file: "scaled_terminal_fake.png",
        sensitive: &[
            (192, 65, 383, 78),
            (156, 103, 487, 120),
            (250, 142, 402, 155),
            (136, 180, 345, 197),
            (117, 219, 230, 233),
        ],
        keep: &[(21, 23, 222, 45), (424, 141, 600, 157)],
    },
    Sample {
        file: "compressed_dashboard_fake.jpg",
        sensitive: DASHBOARD,
        keep: &[(32, 308, 407, 334)],
    },
    Sample {
        file: "muted_logs_fake.png",
        sensitive: &[(131, 67, 309, 87), (96, 108, 249, 123)],
        keep: &[(22, 147, 226, 164)],
    },
    Sample {
        file: "dense_config_fake.png",
        sensitive: &[
            (108, 27, 250, 44),
            (107, 83, 250, 100),
            (132, 111, 274, 128),
            (96, 167, 238, 184),
        ],
        keep: &[(22, 56, 262, 73), (22, 140, 130, 155), (22, 196, 203, 211)],
    },
    Sample {
        file: "cropped_keys_fake.png",
        sensitive: &[
            (82, 67, 225, 84),
            (155, 107, 238, 124),
            (288, 147, 371, 164),
        ],
        keep: &[(22, 187, 226, 204)],
    },
    Sample {
        file: "wrapped_header_fake.png",
        sensitive: &[(288, 67, 503, 84), (23, 107, 262, 124)],
        keep: &[(22, 147, 382, 164), (22, 187, 190, 204)],
    },
    Sample {
        file: "auth_context_fake.png",
        sensitive: &[(311, 33, 635, 54), (188, 80, 390, 98), (324, 127, 512, 150)],
        keep: &[
            (25, 33, 290, 54),
            (425, 80, 545, 98),
            (546, 127, 615, 150),
            (25, 175, 349, 198),
        ],
    },
    Sample {
        file: "recovery_fake.png",
        sensitive: &[(25, 80, 145, 98), (25, 128, 145, 146)],
        keep: &[(25, 32, 185, 53), (25, 175, 131, 198), (25, 224, 145, 242)],
    },
    Sample {
        file: "wrapped_config_fake.png",
        sensitive: &[(162, 32, 363, 50), (26, 80, 240, 98), (160, 175, 376, 197)],
        keep: &[(26, 128, 240, 149), (25, 175, 138, 197)],
    },
    Sample {
        file: "faint_text_fake.png",
        sensitive: &[(147, 32, 336, 50), (188, 80, 375, 99)],
        keep: &[(26, 128, 145, 146)],
    },
    Sample {
        file: "barcode_fake.png",
        sensitive: &[(40, 20, 230, 92)],
        keep: &[(0, 0, 30, 112), (240, 0, 270, 112)],
    },
    Sample {
        file: "safe_settings_fake.png",
        sensitive: &[],
        keep: &[(0, 0, 850, 410)],
    },
];

fn intersects((left, top, right, bottom): Bounds, d: BBox) -> bool {
    left < d.right() && d.x < right && top < d.bottom() && d.y < bottom
}

// Check the union, including holes between adjacent boxes.
fn fully_covered((left, top, right, bottom): Bounds, boxes: &[BBox]) -> bool {
    (top..bottom).all(|y| {
        let mut x = left;
        while x < right {
            let Some(end) = boxes
                .iter()
                .filter(|d| d.y <= y && y < d.bottom() && d.x <= x && x < d.right())
                .map(|d| d.right())
                .max()
            else {
                return false;
            };
            x = end;
        }
        true
    })
}

#[test]
fn coverage_requires_every_pixel_and_allows_multiple_boxes() {
    let area = (1, 1, 11, 11);
    let left = BBox::new(0, 0, 6, 12);
    assert!(fully_covered(area, &[left, BBox::new(6, 1, 5, 10)]));
    assert!(!fully_covered(area, &[left, BBox::new(7, 1, 4, 10)]));
    assert!(!fully_covered(area, &[left, BBox::new(6, 1, 5, 9)]));
    assert!(!intersects(area, BBox::new(11, 1, 10, 10)));
}

// Use common expected kinds so both engines must classify the new fixtures
// consistently even when their transcription or box geometry differs.
fn expected_kinds(file: &str) -> Option<&'static [SecretKind]> {
    use SecretKind::{Barcode, Email, EnvSecret, Token};
    match file {
        "auth_context_fake.png" => Some(&[Token, Token, Token]),
        "recovery_fake.png" => Some(&[Token, Token]),
        "wrapped_config_fake.png" => Some(&[EnvSecret, EnvSecret, EnvSecret]),
        "faint_text_fake.png" => Some(&[EnvSecret, Email]),
        "barcode_fake.png" => Some(&[Barcode]),
        _ => None,
    }
}

fn evaluate(backend: impl OcrBackend) {
    let name = backend.name();
    // Report first-use overhead separately. The desktop app primes Vision
    // with the same blank frame on a background thread.
    let start = Instant::now();
    backend.recognize(&image::RgbImage::new(64, 32)).unwrap();
    eprintln!("{name}: blank OCR warm-up {:.1?}", start.elapsed());
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let config = PipelineConfig {
        detect_barcodes: true,
        ..PipelineConfig::default()
    };
    let mut times = Vec::new();
    let mut expected = 0;
    let mut missed = 0;
    let mut false_positives = 0;
    let mut keep_hits = 0;
    let mut kind_errors = Vec::new();

    for sample in CORPUS {
        let file = sample.file;
        let image = image::open(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(file),
        )
        .unwrap()
        .into_rgb8();
        for &(l, t, r, b) in sample.sensitive.iter().chain(sample.keep) {
            assert!(
                l < r && t < b && r <= image.width() && b <= image.height(),
                "{file}: invalid annotation"
            );
        }
        let start = Instant::now();
        let (_, detections) = pipeline.detect(&image, &config).unwrap();
        times.push(start.elapsed());
        if let Some(expected) = expected_kinds(file) {
            let kinds: Vec<_> = detections.iter().map(|d| d.kind).collect();
            if kinds != expected {
                kind_errors.push((file, kinds));
            }
        }
        let boxes: Vec<_> = detections
            .iter()
            .filter(|d| d.enabled)
            .map(|d| d.rect)
            .collect();
        expected += sample.sensitive.len();
        for &region in sample.sensitive {
            if !fully_covered(region, &boxes) {
                eprintln!("{name} {file} incompletely covered {region:?}, boxes {boxes:?}");
                missed += 1;
            }
        }
        for &rect in &boxes {
            if !sample.sensitive.iter().any(|&r| intersects(r, rect)) {
                eprintln!("{name} {file} unmatched box {rect:?}");
                false_positives += 1;
            }
            if sample.keep.iter().any(|&r| intersects(r, rect)) {
                eprintln!("{name} {file} obscured safe content {rect:?}");
                keep_hits += 1;
            }
        }
    }
    times.sort_unstable();
    let percentile = |p: usize| -> Duration { times[(p * times.len()).div_ceil(100) - 1] };
    eprintln!(
        "{name}: {} images, full regions {}/{expected}, false positives/image {:.3}, keep-out hits {keep_hits}, detect p50 {:.1?} p95 {:.1?}",
        CORPUS.len(),
        expected - missed,
        f64::from(false_positives) / CORPUS.len() as f64,
        percentile(50),
        percentile(95)
    );
    assert_eq!(kind_errors, Vec::new(), "{name} category mismatch");
    assert_eq!(
        (missed, false_positives, keep_hits),
        (0, 0, 0),
        "{name} coverage regression"
    );
}

#[test]
fn coverage_ocrs() {
    evaluate(OcrsBackend::from_embedded().unwrap());
}

#[cfg(target_os = "macos")]
#[test]
fn coverage_vision() {
    evaluate(kakusu_ocr::AppleVisionBackend::new().unwrap());
}

fn sparse_4k(backend: impl OcrBackend) {
    let name = backend.name();
    let demo = image::load_from_memory(include_bytes!("../../../assets/demo/before.png"))
        .unwrap()
        .into_rgb8();
    let mut image = image::RgbImage::from_pixel(3840, 2160, image::Rgb([20, 20, 20]));
    image::imageops::replace(&mut image, &demo, 1400, 820);
    let pipeline = Pipeline::with_defaults(backend, &[]);
    let (_, detections) = pipeline.detect(&image, &PipelineConfig::default()).unwrap();
    let boxes: Vec<_> = detections.iter().map(|d| d.rect).collect();
    eprintln!("{name}: 4K {boxes:?}");
    for (l, t, r, b) in [
        (240, 134, 467, 149),
        (195, 184, 593, 204),
        (309, 236, 491, 253),
        (172, 289, 376, 308),
        (149, 342, 285, 357),
    ] {
        let region = (l + 1400, t + 820, r + 1400, b + 820);
        assert!(fully_covered(region, &boxes), "{name} missed {region:?}");
    }
    assert!(
        boxes
            .iter()
            .all(|&r| !intersects((1908, 1059, 2127, 1071), r)),
        "{name} obscured the database host"
    );
    assert!(
        boxes
            .iter()
            .all(|&r| !intersects((1561, 1214, 1660, 1229), r)),
        "loopback hidden"
    );
    assert_eq!(boxes.len(), 5);
}

#[test]
fn sparse_4k_ocrs() {
    sparse_4k(OcrsBackend::from_embedded().unwrap());
}

#[cfg(target_os = "macos")]
#[test]
fn sparse_4k_vision() {
    sparse_4k(kakusu_ocr::AppleVisionBackend::new().unwrap());
}
