use super::*;
use analysis::Analysis;
use image::RgbImage;
use kakusu_core::{OcrOutput, TextLine, Word};

fn rules() -> Rules {
    Rules::new(&[], &[], 8, false).unwrap()
}
#[allow(clippy::unnecessary_wraps)] // matches the scanner callback
fn doc(lines: &[(u32, &str)]) -> Option<OcrOutput> {
    Some(OcrOutput {
        lines: lines
            .iter()
            .map(|&(y, text)| {
                let bbox = BBox::new(20, y, 400, 20);
                TextLine {
                    bbox,
                    words: vec![Word::new(text, bbox)],
                }
            })
            .collect(),
    })
}
fn covered(masks: &[BBox], x: u32, y: u32) -> bool {
    masks
        .iter()
        .any(|b| b.x <= x && x < b.right() && b.y <= y && y < b.bottom())
}

#[test]
fn manual_masks_round_outward_on_different_monitors() {
    assert_eq!(
        permanent(BBox::new(1, 1, 5000, 5000), 1920, 1080),
        BBox::new(0, 0, 961, 541)
    );
    assert_eq!(
        permanent(BBox::new(9999, 9999, 1, 1), 300, 400),
        BBox::new(299, 399, 1, 1)
    );
    assert_eq!(
        permanent(BBox::new(u32::MAX, 0, 1, 2), 2, 2),
        BBox::new(0, 0, 2, 2)
    );
}

#[test]
fn single_padding_pixel_does_not_retire_a_secret_on_ocr_miss() {
    let mut a = Analysis::default();
    let mut f = RgbImage::new(640, 720);
    f[(310, 110)].0 = [222; 3];
    let b = a
        .scan(&mut f.clone(), &rules(), |_| {
            doc(&[(110, "API_KEY=FakeFakeFakeFake")])
        })
        .unwrap()[0];
    f[(b.x, b.y)].0 = [2; 3];
    assert!(covered(
        a.scan(&mut f.clone(), &rules(), |_| doc(&[])).unwrap(),
        310,
        110
    ));
    let empty = a
        .scan(&mut RgbImage::new(640, 720), &rules(), |_| doc(&[]))
        .unwrap();
    assert_eq!(empty, []);
}

#[test]
fn changed_assignment_recognizes_distant_value_and_failure_never_commits() {
    let mut a = Analysis::default();
    let mut f = RgbImage::new(1920, 1080);
    let r = rules();
    assert_eq!(
        a.scan(&mut f.clone(), &r, |_| doc(&[(
            110,
            "DISPLAY=FakeFakeFakeFake"
        )]))
        .unwrap(),
        []
    );
    for x in 20..150 {
        f[(x, 110)].0 = [12; 3];
    }
    assert!(a.scan(&mut f.clone(), &r, |_| None).is_none());
    let b = a
        .scan(&mut f.clone(), &r, |_| {
            doc(&[(110, "API_KEY=FakeFakeFakeFake")])
        })
        .unwrap();
    assert!(covered(b, 324, 110));
    assert!(covered(
        a.scan(&mut f, &r, |_| panic!("unchanged")).unwrap(),
        324,
        110
    ));
}

#[test]
fn edited_pem_body_requires_global_context_and_survives_empty_read() {
    let mut a = Analysis::default();
    let mut f = RgbImage::new(640, 1080);
    let lines = [
        (20, "-----BEGIN PRIVATE KEY-----"),
        (500, "FakeFakeFakeFake0000"),
        (800, "-----END PRIVATE KEY-----"),
    ];
    let r = rules();
    assert!(covered(
        a.scan(&mut f.clone(), &r, |_| doc(&lines)).unwrap(),
        145,
        510
    ));
    f[(148, 510)].0 = [255; 3];
    let b = a
        .scan(&mut f, &r, |img| {
            assert_eq!(img.height(), 1080);
            doc(&[])
        })
        .unwrap();
    assert!(covered(b, 145, 510));
}

#[test]
fn distant_new_marker_reclassifies_cached_multiline_content() {
    let mut a = Analysis::default();
    let mut f = RgbImage::new(700, 1080);
    let r = rules();
    a.scan(&mut f.clone(), &r, |_| {
        doc(&[
            (500, "FakeFakeFakeFake0000"),
            (800, "-----END PRIVATE KEY-----"),
        ])
    })
    .unwrap();
    f[(20, 20)].0 = [255; 3];
    let b = a
        .scan(&mut f, &r, |crop| {
            assert!(crop.height() < 400);
            doc(&[(20, "-----BEGIN PRIVATE KEY-----")])
        })
        .unwrap();
    assert!(covered(b, 145, 510));
}

#[test]
fn sparse_updates_are_bounded_and_atomic_even_if_second_read_fails() {
    let mut a = Analysis::default();
    let mut f = RgbImage::new(1920, 1080);
    let r = rules();
    assert!(a.scan(&mut f.clone(), &r, |_| None).is_none());
    a.scan(&mut f.clone(), &r, |_| doc(&[])).unwrap();
    f[(0, 0)].0 = [1; 3];
    f[(1919, 1079)].0 = [2; 3];
    for fail in [true, false] {
        let mut heights = Vec::new();
        let found = a.scan(&mut f.clone(), &r, |crop| {
            heights.push(crop.height());
            if heights.len() == 2 && fail {
                None
            } else {
                doc(&[(
                    if heights.len() == 2 { 160 } else { 20 },
                    "API_KEY=FakeFakeFakeFake",
                )])
            }
        });
        assert_eq!(heights, [240, 200]);
        if fail {
            assert!(found.is_none());
        } else {
            let b = found.unwrap();
            assert!(covered(b, 324, 20) && covered(b, 324, 1040));
        }
    }
}

#[test]
fn new_source_or_geometry_requires_a_successful_first_scan() {
    let mut a = Analysis::default();
    let r = rules();
    a.scan(&mut RgbImage::new(30, 100), &r, |_| doc(&[]))
        .unwrap();
    for mut other in [a, Analysis::default()] {
        assert!(
            other
                .scan(&mut RgbImage::new(20, 50), &r, |_| None)
                .is_none()
        );
    }
}

#[test]
fn malformed_pins_and_application_ids_never_authorize_capture() {
    let mut p = Policy::default();
    assert!(p.valid());
    p.only = "\n".into();
    assert!(!p.valid());
    p.only.clear();
    p.regions.push(BBox::new(4, 20, 10000, 400));
    assert!(!p.valid());
}

#[test]
fn explicit_display_pins_extend_global_masks_even_when_main_changes() {
    let mut policy = Policy::default();
    let global = BBox::new(0, 0, 10000, 500);
    let scoped = BBox::new(50, 100, 5000, 5000);
    policy.pin(global);
    policy.display = 7;
    policy.pin(scoped);
    policy.display = 0;
    assert_eq!(policy.pins(7), [global, scoped]);
    assert_eq!(policy.pins(9), [global]);
}
