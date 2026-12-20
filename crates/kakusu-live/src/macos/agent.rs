//! Request-driven redaction. No raw frame or OCR text crosses this boundary.
use super::{
    Analysis, BBox, Buffer, CAPTURE, Policy, RgbImage, Rules, Stats, Stream, fixed_masks, open,
};
use kakusu_core::{OcrBackend, encode_clean_png};
use std::time::{Duration, Instant};

/// An encoded, opaque frame and the geometry needed to map it to display points.
pub struct Observation {
    /// Metadata-free RGB PNG on the same 1920 by 1080 canvas as Live Shield.
    pub png: Vec<u8>,
    /// Active image in output pixels, excluding black letterboxing.
    pub content: BBox,
    /// Core Graphics display origin and size in points (x, y, width, height).
    pub display: [f64; 4],
}

/// One fixed application snapshot per local client. Drop to end capture.
pub struct Agent {
    stream: Stream,
    content: BBox,
    fixed: Vec<BBox>,
    current: Option<Buffer>,
    scratch: RgbImage,
    analysis: Analysis,
    rules: Rules,
}

impl Agent {
    /// Explicit capture only. Never request permission from a background client.
    pub fn start(policy: &Policy, rules: Rules) -> Result<Self, &'static str> {
        if policy.review_required {
            return Err("Confirm the source in Live Shield first");
        }
        let (stream, w, h) = open(policy)?;
        let content = BBox::new((1920 - w) / 2, (1080 - h) / 2, w, h);
        let pins = policy.pins(stream.display());
        Ok(Self {
            stream,
            content,
            fixed: fixed_masks(content, &pins, 1920, 1080),
            current: None,
            scratch: RgbImage::new(1920, 1080),
            analysis: Analysis::default(),
            rules,
        })
    }

    /// A failed read, permission change or stalled source has no image response.
    pub fn observe(&mut self, backend: &dyn OcrBackend) -> Result<Observation, &'static str> {
        let start = Instant::now();
        let mut stats = Stats::default();
        loop {
            if let Some(frame) = self.stream.latest(&mut stats)? {
                self.current = Some(frame);
            }
            self.stream.validate()?;
            if self.current.is_some() {
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                return Err(CAPTURE);
            }
        }
        if self.scratch.dimensions() != (1920, 1080) {
            self.scratch = RgbImage::new(1920, 1080);
        }
        Stream::read(self.current.as_ref().ok_or(CAPTURE)?, &mut self.scratch)?;
        let mut masks = self
            .analysis
            .scan(&mut self.scratch, &self.rules, |img| {
                backend.recognize(img).ok()
            })
            .ok_or("Shield analysis failed")?
            .to_vec();
        masks.extend_from_slice(&self.fixed);
        let png = encode_clean_png(&solid(self.analysis.analyzed(), &masks))
            .map_err(|_| "Cannot encode protected image")?;
        let display = self.stream.validate()?;
        if start.elapsed() > Duration::from_secs(8) {
            return Err("Shield processing timed out");
        }
        Ok(Observation {
            png,
            content: self.content,
            display,
        })
    }
}

// Hard, square edges. Never synthesize replacement colors from the source.
fn solid(image: &RgbImage, masks: &[BBox]) -> RgbImage {
    let mut result = image.clone();
    for b in masks {
        for y in b.y..b.bottom().min(image.height()) {
            for x in b.x..b.right().min(image.width()) {
                result[(x, y)].0 = [0; 3];
            }
        }
    }
    result
}

#[test]
fn agent_pixels_are_opaque_and_independent_across_the_whole_union() {
    let masks = [BBox::new(1, 1, 4, 3), BBox::new(3, 2, 6, 3)];
    let a = RgbImage::from_pixel(8, 6, image::Rgb([255; 3]));
    let mut b = a.clone();
    for (x, y, p) in b.enumerate_pixels_mut() {
        if masks
            .iter()
            .any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        {
            p.0 = [123; 3];
        }
    }
    let out = solid(&a, &masks);
    assert_eq!(out, solid(&b, &masks));
    for (x, y, p) in out.enumerate_pixels() {
        assert_eq!(
            p.0,
            if a[(x, y)] == b[(x, y)] {
                [255; 3]
            } else {
                [0; 3]
            }
        );
    }
}
