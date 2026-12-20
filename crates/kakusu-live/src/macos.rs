//! The stream owner retains one immutable sample through recognition and composition.
#![allow(unsafe_code)]
mod agent;
pub use agent::{Agent, Observation};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{self, NonNull},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{BBox, Policy, Rules, analysis::Analysis, permanent};
use image::RgbImage;
use kakusu_core::OcrOutput;
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;

type Buffer = CFRetained<CVPixelBuffer>;
type Handle = *mut c_void;

unsafe extern "C" {
    fn kk_permission(request: i32) -> i32;
    fn kk_sources(
        ctx: Handle,
        add: extern "C" fn(Handle, u32, *const c_char, *const c_char),
    ) -> i32;
    fn kk_running(bundle: *const c_char) -> i32;
    fn kk_start(
        display: u32,
        only: *const c_char,
        excluded: *const c_char,
        width: *mut u32,
        height: *mut u32,
    ) -> Handle;
    fn kk_take(
        ptr: Handle,
        frame: *mut *mut CVPixelBuffer,
        received: *mut u64,
        skipped: *mut u64,
        age: *mut u64,
    ) -> i32;
    fn kk_display(ptr: Handle) -> u32;
    fn kk_healthy(ptr: Handle, bounds: *mut f64) -> i32;
    fn kk_stop(ptr: Handle);
    fn kk_read(frame: &CVPixelBuffer, w: u32, h: u32, out: *mut u8) -> i32;
    fn kk_gpu(shader: *const c_char, w: u32, h: u32) -> Handle;
    fn kk_gpu_release(ptr: Handle);
    fn kk_render(ptr: Handle, input: &CVPixelBuffer, mask: *const u8) -> *mut CVPixelBuffer;
}

/// Check Screen Recording permission. Request only following explicit user input.
pub fn permitted(request: bool) -> bool {
    // SAFETY: No borrowed data.
    unsafe { kk_permission(i32::from(request)) != 0 }
}

/// Whether a selected application is running, independent of recording activity.
pub fn running(bundle: &str) -> bool {
    // SAFETY: The synchronous call borrows the NUL-terminated string.
    CString::new(bundle).is_ok_and(|id| unsafe { kk_running(id.as_ptr()) != 0 })
}

/// Available sources, without window titles.
#[derive(Default, Clone)]
pub struct Sources {
    /// Stable display identifiers and labels.
    pub displays: Vec<(u32, String)>,
    /// Bundle identifiers and localized names.
    pub apps: Vec<(String, String)>,
}

/// Enumerate sources off the main thread. Failure never selects a fallback display.
pub fn sources() -> Option<Sources> {
    extern "C" fn add(ctx: Handle, id: u32, name: *const c_char, bundle: *const c_char) {
        if name.is_null() || bundle.is_null() {
            return;
        }
        // SAFETY: kk_sources calls serially before returning, strings live for the call.
        let (list, name, bundle) = unsafe {
            (
                &mut *ctx.cast::<Sources>(),
                CStr::from_ptr(name).to_string_lossy().into_owned(),
                CStr::from_ptr(bundle).to_string_lossy().into_owned(),
            )
        };
        if id == 0 {
            list.apps.push((bundle, name));
        } else {
            list.displays.push((id, name));
        }
    }
    let mut list = Sources::default();
    // SAFETY: Synchronous callback contract above.
    if unsafe { kk_sources(ptr::from_mut(&mut list).cast(), add) } == 0 {
        return None;
    }
    list.apps.sort();
    list.apps.dedup_by(|a, b| a.0 == b.0);
    list.apps.sort_by_cached_key(|a| a.1.to_lowercase());
    Some(list)
}

struct Stream(NonNull<c_void>);
struct Metal(NonNull<c_void>, u32, u32, Vec<u8>);

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: Sole owner of a retained KKStream, consumed exactly once.
        unsafe { kk_stop(self.0.as_ptr()) }
    }
}
impl Drop for Metal {
    fn drop(&mut self) {
        // SAFETY: Sole owner of a retained KKMetal.
        unsafe { kk_gpu_release(self.0.as_ptr()) }
    }
}

impl Metal {
    fn new(w: u32, h: u32) -> Option<Self> {
        let shader = CString::new(include_str!("shield.metal")).ok()?;
        // SAFETY: String copied synchronously. Dimensions checked by the caller.
        NonNull::new(unsafe { kk_gpu(shader.as_ptr(), w, h) })
            .map(|p| Self(p, w, h, vec![0; (w * h / 4) as usize]))
    }

    fn compose(
        &mut self,
        input: &CVPixelBuffer,
        masks: &[BBox],
        stats: &mut Stats,
    ) -> Result<Buffer, &'static str> {
        let compose = Instant::now();
        let full = [BBox::new(0, 0, self.1, self.2)];
        let buffer = self
            .render(input, if stats.retrying { &full } else { masks })
            .ok_or(GPU)?;
        stats.compose_us = compose.elapsed().as_micros() as u64;
        stats.masked_bps =
            (self.3.iter().map(|&b| usize::from(b)).sum::<usize>() * 10000 / self.3.len()) as u32;
        Ok(buffer)
    }
    fn render(&mut self, input: &CVPixelBuffer, masks: &[BBox]) -> Option<Buffer> {
        let (w, h) = (self.1, self.2);
        let map = &mut self.3;
        map.fill(0);
        for b in masks {
            for y in b.y / 2..b.bottom().min(h).div_ceil(2) {
                let row = y * w / 2;
                map[(row + b.x.min(w) / 2) as usize..(row + b.right().min(w).div_ceil(2)) as usize]
                    .fill(1);
            }
        }
        // SAFETY: map has w*h/4 bytes. GPU work is complete before return.
        // The create-rule result is a distinct, retained 420f surface.
        unsafe {
            NonNull::new(kk_render(self.0.as_ptr(), input, map.as_ptr()))
                .map(|p| CFRetained::from_raw(p))
        }
    }
}

/// Aggregate telemetry only. No OCR strings, window titles, screenshots or timings on disk.
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    /// Complete samples from the OS.
    pub received: u64,
    /// Input frames superseded before consumption.
    pub skipped: u64,
    /// Distinct frames composed, including revisions after analysis.
    pub composed: u64,
    /// Age in the native replacement slot.
    pub queue_ms: u64,
    /// Capture callback to protected mailbox, excluding downstream presentation.
    pub latency_ms: u64,
    /// Most recent scan time.
    pub scan_ms: u64,
    /// Number of failed scans.
    pub errors: u64,
    /// Whether the last analysis failed.
    pub retrying: bool,
    /// Fraction of chroma groups covered, in basis points.
    pub masked_bps: u32,
    /// Time to build the mask and complete GPU work.
    pub compose_us: u64,
}

/// Only completed, protected frames can cross into the presentation layer.
#[derive(Clone)]
pub struct Protected {
    buffer: Buffer,
    /// Frame size in pixels.
    pub size: (u32, u32),
    content: BBox,
    /// Opaque rectangles for the optional desktop overlay.
    pub masks: Arc<[BBox]>,
    /// Current aggregate metrics.
    pub stats: Stats,
}

// SAFETY: No writer exists after command completion. The retained IOSurface
// cannot return to the pool until every reader (including GPUI) releases it.
unsafe impl Send for Protected {}

impl Protected {
    /// Retain the protected 420f surface for display by GPUI.
    pub fn surface(&self) -> CFRetained<CVPixelBuffer> {
        self.buffer.clone()
    }
}

/// One latest-only mailbox. Starting, failure and shutdown all mean black.
#[derive(Default, Clone)]
pub enum Output {
    /// No input accepted yet.
    #[default]
    Starting,
    /// A sanitized surface, possibly entirely covered pending OCR.
    Ready(Protected),
    /// Capture, permission or GPU failure. Restart explicitly.
    Failed(&'static str),
}

struct Mailbox {
    output: Output,
    policy: Policy,
    revision: u64,
    progress: Instant,
}

struct Shared {
    stop: AtomicBool,
    state: Mutex<Mailbox>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Dropping a session cuts access to its mailbox and signals immediate teardown.
pub struct Session {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Session {
    /// Serialize recognition and composition on the same retained surface.
    /// `ScreenCaptureKit` continues receiving into its single replacement slot.
    pub fn start(
        policy: Policy,
        rules: Rules,
        read: impl Fn(&RgbImage) -> Option<OcrOutput> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            state: Mutex::new(Mailbox {
                output: Output::Starting,
                policy: policy.clone(),
                revision: 0,
                progress: Instant::now(),
            }),
        });
        let state = shared.clone();
        let worker = thread::spawn(move || {
            if let Err(reason) = run(&state, &policy, &rules, read) {
                state.lock().output = Output::Failed(reason);
            }
        });
        Self {
            shared,
            worker: Some(worker),
        }
    }

    /// Change pins without re-enumerating applications. Invalidate the
    /// mailbox before returning so in-flight renders cannot undo this edit.
    pub fn set_regions(&self, prefs: &Policy) {
        let mut state = self.shared.lock();
        state.policy.regions.clone_from(&prefs.regions);
        state
            .policy
            .display_regions
            .clone_from(&prefs.display_regions);
        state.revision += 1;
        state.output = Output::Starting;
    }

    /// Snapshot the latest protected output. A blocked worker cannot keep
    /// reporting a healthy stream through the previous frame.
    pub fn output(&self) -> Output {
        self.output_after(None).unwrap_or_default()
    }

    /// Poll health without retaining a duplicate surface on every GPUI tick.
    pub fn output_after(&self, previous: Option<u64>) -> Option<Output> {
        let state = self.shared.lock();
        if let Output::Failed(reason) = state.output {
            return Some(Output::Failed(reason));
        }
        if self.shared.stop.load(Ordering::Acquire)
            || self
                .worker
                .as_ref()
                .is_none_or(thread::JoinHandle::is_finished)
            || state.progress.elapsed() > Duration::from_secs(8)
        {
            self.shared.stop.store(true, Ordering::Release);
            return Some(Output::Failed("Capture or processing stalled"));
        }
        if let Output::Ready(frame) = &state.output
            && previous == Some(frame.stats.composed)
        {
            return None;
        }
        Some(state.output.clone())
    }

    /// Stop publication, then join off the presentation thread.
    pub fn shutdown(mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

const CAPTURE: &str = "Capture unavailable · check permission, source and app exclusions";
const GPU: &str = "Metal unavailable · preview held black";

fn open(policy: &Policy) -> Result<(Stream, u32, u32), &'static str> {
    if !policy.valid() || !permitted(false) {
        return Err(CAPTURE);
    }
    let only = CString::new(policy.only.as_str()).map_err(|_| CAPTURE)?;
    let blocked = CString::new(policy.blocked.join("\n")).map_err(|_| CAPTURE)?;
    let (mut w, mut h) = (0, 0);
    // SAFETY: No argument is retained. The owned stream transfers to Stream::drop.
    let handle = unsafe {
        kk_start(
            policy.display,
            only.as_ptr(),
            blocked.as_ptr(),
            &raw mut w,
            &raw mut h,
        )
    };
    let stream = Stream(NonNull::new(handle).ok_or(CAPTURE)?);
    if !(2..=1920).contains(&w) || !(2..=1080).contains(&h) || (w | h) % 2 != 0 {
        return Err(CAPTURE);
    }
    Ok((stream, w, h))
}

impl Stream {
    fn display(&self) -> u32 {
        // SAFETY: immutable source ID on the owned stream.
        unsafe { kk_display(self.0.as_ptr()) }
    }
    fn validate(&self) -> Result<[f64; 4], &'static str> {
        let mut bounds = [0.; 4];
        // SAFETY: handle lives for the call and the array holds four doubles.
        if !permitted(false) || unsafe { kk_healthy(self.0.as_ptr(), bounds.as_mut_ptr()) } == 0 {
            return Err(CAPTURE);
        }
        Ok(bounds)
    }
    fn read(input: &CVPixelBuffer, out: &mut RgbImage) -> Result<(), &'static str> {
        // SAFETY: the bridge checks input dimensions and writes 3*w*h bytes.
        if unsafe { kk_read(input, out.width(), out.height(), out.as_mut_ptr()) } == 0 {
            return Err(CAPTURE);
        }
        Ok(())
    }

    fn latest(&self, stats: &mut Stats) -> Result<Option<Buffer>, &'static str> {
        let mut next = ptr::null_mut();
        // SAFETY: kk_take moves a retained buffer out under the producer lock.
        unsafe {
            if kk_take(
                self.0.as_ptr(),
                &raw mut next,
                &raw mut stats.received,
                &raw mut stats.skipped,
                &raw mut stats.queue_ms,
            ) == 0
            {
                return Err(CAPTURE);
            }
            Ok(NonNull::new(next).map(|p| CFRetained::from_raw(p)))
        }
    }
}

fn fixed_masks(content: BBox, regions: &[BBox], w: u32, h: u32) -> Vec<BBox> {
    let (cw, ch) = (content.width, content.height);
    let mut fixed = vec![BBox::new(
        content.x + cw * 2 / 3,
        content.y,
        cw - cw * 2 / 3,
        ch.div_ceil(4),
    )];
    fixed.extend(regions.iter().map(|&r| permanent(r, w, h)));
    fixed
}

fn run(
    shared: &Shared,
    policy: &Policy,
    rules: &Rules,
    read: impl Fn(&RgbImage) -> Option<OcrOutput>,
) -> Result<(), &'static str> {
    let (w, h) = (1920, 1080);
    let mut gpu = Metal::new(w, h).ok_or(GPU)?;
    let (stream, cw, ch) = open(policy)?;
    let content = BBox::new((w - cw) / 2, (h - ch) / 2, cw, ch);
    let mut analysis = Analysis::default();
    let mut scratch = RgbImage::new(w, h);
    let mut stats = Stats::default();
    let mut current = None;
    let mut last_revision = None;
    let started = Instant::now();
    let mut retry = None;
    let mut captured = started;
    let mut check = started;
    while !shared.stop.load(Ordering::Acquire) {
        let sample = stream.latest(&mut stats)?;
        let now = Instant::now();
        if now >= check {
            stream.validate()?;
            if current.is_none() && sample.is_none() && started.elapsed() > Duration::from_secs(5) {
                return Err(CAPTURE);
            }
            check = now + Duration::from_secs(1);
        }
        let fresh = sample.is_some();
        if let Some(buffer) = sample {
            current = Some(buffer);
            captured = now
                .checked_sub(Duration::from_millis(stats.queue_ms))
                .unwrap_or(now);
        }
        let revision = {
            let mut mailbox = shared.lock();
            mailbox.progress = now;
            mailbox.revision
        };
        let Some(input) = current.as_ref() else {
            continue;
        };
        if retry.is_some_and(|at| now < at)
            || (!fresh && retry.is_none() && last_revision == Some(revision))
        {
            continue;
        }
        if scratch.dimensions() != (w, h) {
            scratch = RgbImage::new(w, h);
        }
        Stream::read(input, &mut scratch)?;
        let scan = Instant::now();
        let findings = analysis.scan(&mut scratch, rules, &read);
        stats.scan_ms = scan.elapsed().as_millis() as u64;
        stats.retrying = findings.is_none();
        retry = if stats.retrying {
            stats.errors += 1;
            Some(Instant::now() + Duration::from_secs(1))
        } else {
            None
        };
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let mut masks = findings.unwrap_or_default().to_vec();
        {
            let mailbox = shared.lock();
            if mailbox.revision != revision {
                continue;
            }
            masks.extend(fixed_masks(
                content,
                &mailbox.policy.pins(stream.display()),
                w,
                h,
            ));
        }
        let buffer = gpu.compose(input, &masks, &mut stats)?;
        stats.latency_ms = captured.elapsed().as_millis() as u64;
        stream.validate()?;
        let mut mailbox = shared.lock();
        if mailbox.revision != revision || shared.stop.load(Ordering::Acquire) {
            continue;
        }
        if now.elapsed() > Duration::from_secs(8) {
            return Err("Processing timed out");
        }
        last_revision = Some(revision);
        stats.composed += 1;
        mailbox.output = Output::Ready(Protected {
            buffer,
            size: (w, h),
            content,
            masks: masks.into(),
            stats,
        });
    }
    Ok(())
}

fn overlay_rects(area: BBox, masks: &[BBox]) -> Vec<[u32; 4]> {
    masks
        .iter()
        .filter_map(|b| {
            let x = b.x.max(area.x);
            let y = b.y.max(area.y);
            let w = b.right().min(area.right()).saturating_sub(x);
            let h = b.bottom().min(area.bottom()).saturating_sub(y);
            (w > 0 && h > 0).then_some([x - area.x, y - area.y, w, h])
        })
        .collect()
}

/// Mirror confirmed and fixed boxes on the user's desktop. This best-effort
/// hint has no privacy guarantee. Only share the protected preview window.
pub fn overlay(display: u32, frame: Option<&Protected>) {
    unsafe extern "C" {
        fn kk_overlay(display: u32, w: u32, h: u32, rects: *const [u32; 4], count: usize);
    }
    let area = frame.map_or(BBox::new(0, 0, 0, 0), |f| f.content);
    let boxes = overlay_rects(area, frame.map_or(&[][..], |f| &f.masks));
    // SAFETY: Main-thread guard in AppKit shim, synchronous copy of four-u32 rectangles.
    unsafe {
        kk_overlay(
            display,
            area.width,
            area.height,
            boxes.as_ptr(),
            boxes.len(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::{CFDictionary, CFType};
    use objc2_core_video::*;

    #[test]
    fn full_width_overlay_pins_are_clipped_to_display_content() {
        assert_eq!(
            overlay_rects(
                BBox::new(130, 0, 1660, 1080),
                &[BBox::new(0, 150, 1920, 80)]
            ),
            [[0, 150, 1660, 80]]
        );
    }

    #[test]
    fn stalled_owner_latches_failure_without_waiting_for_ocr() {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            state: Mutex::new(Mailbox {
                output: Output::Starting,
                policy: Policy::default(),
                revision: 0,
                progress: Instant::now().checked_sub(Duration::from_secs(9)).unwrap(),
            }),
        });
        let worker_state = shared.clone();
        let session = Session {
            shared: shared.clone(),
            worker: Some(thread::spawn(move || {
                while !worker_state.stop.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(1));
                }
            })),
        };
        assert!(matches!(session.output(), Output::Failed(_)));
        assert!(shared.stop.load(Ordering::Acquire));
        // A late heartbeat cannot revive the mailbox after a stall.
        shared.lock().progress = Instant::now();
        assert!(matches!(session.output(), Output::Failed(_)));
        session.shutdown();
    }

    #[test]
    fn fixed_cover_tracks_the_active_display_inside_letterboxing() {
        let mut policy = Policy::default();
        policy.regions.push(BBox::new(0, 5000, 2000, 5000));
        let masks = fixed_masks(BBox::new(150, 0, 1620, 1080), &policy.regions, 1920, 1080);
        assert_eq!(
            masks,
            [BBox::new(1230, 0, 540, 270), BBox::new(0, 540, 384, 540)]
        );
        assert_eq!(
            fixed_masks(BBox::new(0, 100, 1920, 880), &policy.regions, 1920, 1080)[0],
            BBox::new(1280, 100, 640, 220)
        );
    }

    fn input(secret: u8) -> Buffer {
        // SAFETY: allocate an owned IOSurface and initialize all visible pixels under the write lock.
        unsafe {
            let attrs = CFDictionary::from_slices(
                &[kCVPixelBufferIOSurfacePropertiesKey],
                &[&*CFDictionary::<CFType, CFType>::empty()],
            );
            let mut b = ptr::null_mut();
            assert_eq!(
                CVPixelBufferCreate(
                    None,
                    1920,
                    1080,
                    kCVPixelFormatType_32BGRA,
                    Some(attrs.as_opaque()),
                    NonNull::from(&mut b)
                ),
                0
            );
            let b = CFRetained::from_raw(NonNull::new(b).unwrap());
            let flags = CVPixelBufferLockFlags::empty();
            assert_eq!(CVPixelBufferLockBaseAddress(&b, flags), 0);
            let stride = CVPixelBufferGetBytesPerRow(&b);
            for y in 0..1080 {
                let row = std::slice::from_raw_parts_mut(
                    CVPixelBufferGetBaseAddress(&b).cast::<u8>().add(y * stride),
                    1920 * 4,
                );
                row.fill(255);
                if (7..100).contains(&y) {
                    for px in row[3 * 4..141 * 4].as_chunks_mut::<4>().0 {
                        px[2] = secret;
                    }
                }
            }
            assert_eq!(CVPixelBufferUnlockBaseAddress(&b, flags), 0);
            b
        }
    }

    fn pixels(b: &Buffer) -> Vec<u8> {
        let mut out = vec![];
        // SAFETY: copy visible bytes of each 420f plane inside one balanced lock.
        unsafe {
            let flags = CVPixelBufferLockFlags::empty();
            assert_eq!(CVPixelBufferLockBaseAddress(b, flags), 0);
            for i in 0..2 {
                let stride = CVPixelBufferGetBytesPerRowOfPlane(b, i);
                let base = CVPixelBufferGetBaseAddressOfPlane(b, i).cast::<u8>();
                for y in 0..CVPixelBufferGetHeightOfPlane(b, i) {
                    out.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), 1920));
                }
            }
            assert_eq!(CVPixelBufferUnlockBaseAddress(b, flags), 0);
        }
        out
    }

    #[test]
    #[ignore = "requires a physical Metal device"]
    fn metal_irreversibility() {
        let mut metal = Metal::new(1920, 1080).unwrap();
        let boxes = [BBox::new(3, 7, 138, 93), BBox::new(1919, 1079, 2, 4)];
        let a = pixels(&metal.render(&input(0), &boxes).unwrap());
        let b = pixels(&metal.render(&input(255), &boxes).unwrap());
        assert!(a == b);
        assert_eq!(a[0], 255);
        assert_eq!(a[6 * 1920 + 2], 0);
        assert_eq!(a[99 * 1920 + 141], 0);
        assert_eq!(a[1080 * 1920 - 1], 0);
        assert_eq!(a[1080 * 1920 + 3 * 1920 + 2], 128);
    }

    #[test]
    #[ignore = "requires the synthetic source launched by smoke.sh"]
    fn live_failure_pin_revision_beats_an_inflight_result() {
        let mut policy = Policy {
            only: "org.kakusu.SyntheticMotion".into(),
            ..Policy::default()
        };
        let (entered, wait) = std::sync::mpsc::sync_channel(1);
        let (release, gate) = std::sync::mpsc::sync_channel(1);
        let first = AtomicBool::new(true);
        let session = Session::start(
            policy.clone(),
            Rules::new(&[], &[], 8, false).unwrap(),
            move |_| {
                if first.swap(false, Ordering::AcqRel) {
                    entered.send(()).ok()?;
                    gate.recv_timeout(Duration::from_secs(3)).ok()?;
                }
                Some(OcrOutput::default())
            },
        );
        wait.recv_timeout(Duration::from_secs(6)).unwrap();
        policy.pin(BBox::new(0, 0, 10000, 10000));
        session.set_regions(&policy);
        assert!(matches!(session.output(), Output::Starting));
        release.send(()).unwrap();
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(25));
            if let Output::Ready(frame) = session.output() {
                assert_eq!(frame.stats.masked_bps, 10000);
                assert!(!frame.stats.retrying);
                assert!(pixels(&frame.buffer)[..1920 * 1080].iter().all(|v| *v == 0));
                session.shutdown();
                return;
            }
        }
        panic!("pin update did not reach consumer");
    }

    #[test]
    #[ignore = "requires the synthetic source launched by smoke.sh"]
    fn live_failure() {
        let only = String::from("org.kakusu.SyntheticMotion");
        let catalog = sources().expect("Screen Recording permission required");
        assert!(catalog.apps.iter().any(|a| a.0 == only));
        let excluded = Policy {
            only: only.clone(),
            blocked: vec![only.clone()],
            ..Policy::default()
        };
        assert!(open(&excluded).is_err());
        assert!(
            open(&Policy {
                display: u32::MAX,
                only: only.clone(),
                ..Policy::default()
            })
            .is_err()
        );
        let session = Session::start(
            Policy {
                only,
                ..Policy::default()
            },
            Rules::new(&[], &[], 8, false).unwrap(),
            |_| None,
        );
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(50));
            if let Output::Ready(frame) = session.output()
                && frame.stats.errors >= 2
            {
                let data = pixels(&frame.buffer);
                assert!(data[..1920 * 1080].iter().all(|v| *v == 0));
                assert!(data[1920 * 1080..].iter().all(|v| *v == 128));
                assert!(frame.stats.retrying);
                session.shutdown();
                return;
            }
        }
        panic!("expected two held-black retries");
    }
}
