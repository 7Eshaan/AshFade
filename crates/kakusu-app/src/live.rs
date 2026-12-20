//! Live Shield has its own lifetime, source policy, output and windows.
//! The screenshot editor never owns or receives its capture buffers.
mod controls;

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Global, MouseButton, Render, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, div, prelude::*, px, rgb, size, surface,
};
#[cfg(test)]
use kakusu_core::BBox;
pub(crate) use kakusu_live::Policy as Preferences;
use kakusu_live::{Output, Protected, Rules, Session, Sources};

use crate::KakusuRuntime;
use controls::Controls;

const TITLE: &str = "Kakusu — Protected Preview";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Show,
    Toggle,
    Blackout,
    Preview,
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)]
struct Live {
    controls: Option<WindowHandle<Controls>>,
    last_controls: Option<std::time::Instant>,
    preview: Option<WindowHandle<Preview>>,
    opening_controls: bool,
    opening_preview: bool,
    session: Option<Session>,
    frame: Option<Protected>,
    status: &'static str,
    sources: Sources,
    loading: bool,
    has_permission: bool,
    trigger_present: bool,
    overlay: bool,
    unsaved: bool,
    closing: bool,
    restart: bool,
    generation: u64,
    blackout: bool,
}
impl Global for Live {}

pub(crate) fn active(cx: &App) -> bool {
    cx.global::<Live>().session.is_some()
}

// After an emergency, only the explicit controls button can release the latch.
// Queued OS events carry no timestamp and cannot prove fresh intent.
fn resume(cx: &mut App) {
    if !cx.global::<Live>().closing {
        cx.global_mut::<Live>().blackout = false;
        handle(Action::Toggle, cx);
    }
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Live {
        status: "Stopped",
        ..Live::default()
    });
    cx.on_window_closed(|cx, id| {
        let live = cx.global_mut::<Live>();
        if live.controls.is_some_and(|h| h.window_id() == id) {
            live.controls = None;
        }
        if live.preview.is_some_and(|h| h.window_id() == id) {
            live.preview = None;
            stop("Preview closed", cx);
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        kakusu_live::overlay(0, None);
        let session = cx.global_mut::<Live>().session.take();
        let cleanup = cx.background_executor().spawn(async move {
            if let Some(s) = session {
                s.shutdown();
            }
        });
        async move {
            cleanup.await;
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            cx.update(|cx| {
                let config = &cx.global::<KakusuRuntime>().config;
                if config.invalid_file || config.live.review_required {
                    return;
                }
                let trigger = &config.live.trigger;
                if trigger.is_empty() {
                    return;
                }
                let present = kakusu_live::running(trigger);
                let live = cx.global_mut::<Live>();
                let launch = trigger_edge(&mut live.trigger_present, present);
                if launch
                    && live.session.is_none()
                    && !live.blackout
                    && kakusu_live::permitted(false)
                {
                    start(cx);
                }
            });
        }
    })
    .detach();
}

fn trigger_edge(previous: &mut bool, present: bool) -> bool {
    let launch = present && !*previous;
    *previous = present;
    launch
}

pub(crate) fn handle(action: Action, cx: &mut App) {
    match action {
        Action::Show => show(cx),
        Action::Preview => preview(cx),
        Action::Blackout => {
            cx.global_mut::<Live>().blackout = true;
            stop("Blackout", cx);
        }
        Action::Toggle => {
            let live = cx.global::<Live>();
            if live.blackout {
                show(cx);
                return;
            }
            if live.session.is_some() || live.restart {
                stop("Stopped", cx);
            } else if kakusu_live::permitted(true) {
                if !cx.global::<Live>().has_permission && cx.global::<Live>().controls.is_some() {
                    refresh(cx);
                }
                start(cx);
            } else {
                cx.global_mut::<Live>().status =
                    "Allow Screen Recording in System Settings, then reopen Kakusu";
                show(cx);
            }
        }
    }
}

fn stop(reason: &'static str, cx: &mut App) {
    let live = cx.global_mut::<Live>();
    live.frame = None;
    live.status = reason;
    live.restart = false;
    kakusu_live::overlay(0, None);
    if let Some(session) = live.session.take() {
        live.closing = true;
        cx.spawn(async move |cx| {
            cx.background_executor()
                .spawn(async move {
                    session.shutdown();
                })
                .await;
            cx.update(|cx| {
                let live = cx.global_mut::<Live>();
                live.closing = false;
                if live.restart && !live.blackout {
                    start(cx);
                }
            });
        })
        .detach();
    }
    cx.refresh_windows();
}

fn scan_changed(a: &crate::config::AppConfig, b: &crate::config::AppConfig) -> bool {
    a.ocr_engine != b.ocr_engine
        || a.regions != b.regions
        || a.custom_rules != b.custom_rules
        || a.padding_px.max(8) != b.padding_px.max(8)
        || a.detect_barcodes != b.detect_barcodes
}

// A running session owns compiled rules and cached OCR. Never continue
// publishing with stale settings or silently refresh app inclusion.
pub(crate) fn check_scan_preferences(next: &crate::config::AppConfig, cx: &mut App) {
    if (active(cx) || cx.global::<Live>().restart)
        && scan_changed(&cx.global::<KakusuRuntime>().config, next)
    {
        stop("Scan settings changed · restart Shield", cx);
    }
}

fn strict_session(
    config: crate::config::AppConfig,
    engine: crate::worker::OcrEngineHandle,
) -> Option<Session> {
    let rules = Rules::new(
        &config.regions,
        &config.custom_rules,
        config.padding_px,
        config.detect_barcodes,
    )?;
    let kind = config.ocr_engine;
    Some(Session::start(config.live, rules, move |image| {
        engine
            .recognize_with_preference(image, kind)
            .ok()
            .map(|v| v.0)
    }))
}

fn start(cx: &mut App) {
    if cx.global::<Live>().blackout {
        return;
    }
    let config = &cx.global::<KakusuRuntime>().config;
    if config.invalid_file {
        stop("Repair config.toml and reopen Kakusu", cx);
        show(cx);
        return;
    }
    if config.live.review_required {
        show(cx);
    }
    let live = cx.global_mut::<Live>();
    if live.closing {
        live.restart = true;
        live.status = "Restarting";
        return;
    }
    if live.session.is_some() {
        return;
    }
    live.restart = false;
    let runtime = cx.global::<KakusuRuntime>();
    let config = runtime.config.clone();
    let engine = runtime.engine.clone();
    let Some(session) = strict_session(config, engine) else {
        stop("Invalid custom rule · preview held black", cx);
        show(cx);
        return;
    };
    let live = cx.global_mut::<Live>();
    live.generation += 1;
    let generation = live.generation;
    live.session = Some(session);
    live.status = "Starting";
    if live.preview.is_none() {
        preview(cx);
    }
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            if !cx.update(|cx| cx.global::<Live>().generation == generation && tick(cx)) {
                break;
            }
        }
    })
    .detach();
}

fn tick(cx: &mut App) -> bool {
    let Some(session) = cx.global::<Live>().session.as_ref() else {
        return false;
    };
    let last = cx.global::<Live>().frame.as_ref().map(|f| f.stats.composed);
    let Some(output) = session.output_after(last) else {
        return true;
    };
    match output {
        Output::Starting => {}
        Output::Failed(reason) => {
            stop(reason, cx);
            show(cx);
            return false;
        }
        Output::Ready(frame) => {
            let prefs = &cx.global::<KakusuRuntime>().config.live;
            let display = prefs.display;
            let reviewing = prefs.review_required;
            let live = cx.global_mut::<Live>();
            live.status = if frame.stats.retrying {
                "OCR failed · holding masks"
            } else if reviewing {
                "Local review · output black"
            } else {
                "Live · Strict"
            };
            if live.overlay {
                kakusu_live::overlay(display, Some(&frame));
            }
            let frame_changed = live
                .frame
                .as_ref()
                .is_none_or(|f| f.stats.retrying != frame.stats.retrying);
            live.frame = Some(frame);
            let now = std::time::Instant::now();
            let controls = live.controls.filter(|_| {
                live.last_controls
                    .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(150))
                    || frame_changed
            });
            if controls.is_some() {
                live.last_controls = Some(now);
            }
            if let Some(h) = live.preview.filter(|_| !reviewing) {
                let _ = h.update(cx, |_, _, cx| cx.notify());
            }
            if let Some(h) = controls {
                let _ = h.update(cx, |_, _, cx| cx.notify());
            }
        }
    }
    true
}

fn source_changed(a: &Preferences, b: &Preferences) -> bool {
    a.display != b.display || a.only != b.only || a.blocked != b.blocked
}

fn edit(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    let previous = cx.global::<KakusuRuntime>().config.live.clone();
    let mut prefs = previous.clone();
    change(&mut prefs);
    if previous == prefs {
        return;
    }
    let source = source_changed(&previous, &prefs);
    let running = active(cx) || cx.global::<Live>().restart;
    if source {
        // Invalidate the public output before disk I/O or new enumeration.
        prefs.review_required = true;
        stop("Check source before sharing", cx);
    } else if previous.regions != prefs.regions || previous.display_regions != prefs.display_regions
    {
        let live = cx.global_mut::<Live>();
        if let Some(session) = &live.session {
            live.frame = None;
            kakusu_live::overlay(0, None);
            session.set_regions(&prefs);
        }
    }
    let runtime = cx.global_mut::<KakusuRuntime>();
    runtime.config.live = prefs.clone();
    let saved = runtime.config.save();
    if let Some(h) = runtime.active_window {
        let _ = h.update(cx, |view, _, _| view.sync_live(prefs.clone()));
    }
    let live = cx.global_mut::<Live>();
    live.unsaved = !saved;
    if previous.trigger != prefs.trigger {
        live.trigger_present = !prefs.trigger.is_empty() && kakusu_live::running(&prefs.trigger);
    }
    if source && running {
        start(cx);
    }
    cx.refresh_windows();
}

fn confirm(cx: &mut App) {
    let live = cx.global::<Live>();
    if live.blackout
        || live.session.is_none()
        || live.frame.as_ref().is_none_or(|f| f.stats.retrying)
    {
        return;
    }
    edit(cx, |prefs| prefs.review_required = false);
    cx.global_mut::<Live>().status = "Live · Strict";
}

fn refresh(cx: &mut App) {
    let live = cx.global_mut::<Live>();
    live.has_permission = kakusu_live::permitted(false);
    if live.loading || !live.has_permission {
        return;
    }
    cx.global_mut::<Live>().loading = true;
    cx.spawn(async move |cx| {
        let sources = cx
            .background_executor()
            .spawn(async { kakusu_live::sources() })
            .await;
        cx.update(|cx| {
            let live = cx.global_mut::<Live>();
            live.loading = false;
            if let Some(s) = sources {
                live.sources = s;
            } else if live.session.is_none() {
                live.status = "Sources unavailable · check Screen Recording permission";
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn show(cx: &mut App) {
    refresh(cx);
    let live = cx.global_mut::<Live>();
    if live.opening_controls {
        return;
    }
    if let Some(h) = live.controls {
        let _ = h.update(cx, |_, window, cx| {
            cx.activate(true);
            window.activate_window();
            cx.notify();
        });
        return;
    }
    live.opening_controls = true;
    let bounds = Bounds::centered(None, size(px(1000.), px(660.)), cx);
    let open = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(840.), px(570.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Kakusu — Live Shield".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| cx.new(|_| Controls::default()),
    );
    cx.spawn(async move |cx| {
        let handle = open.await.ok();
        cx.update(|cx| {
            let live = cx.global_mut::<Live>();
            live.opening_controls = false;
            live.controls = handle;
            cx.activate(true);
        });
    })
    .detach();
}

fn preview(cx: &mut App) {
    let live = cx.global_mut::<Live>();
    if live.opening_preview {
        return;
    }
    if let Some(h) = live.preview {
        let _ = h.update(cx, |_, window, cx| {
            window.activate_window();
            cx.notify();
        });
        return;
    }
    live.opening_preview = true;
    let bounds = Bounds::centered(None, size(px(800.), px(450.)), cx);
    let open = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            app_owns_titlebar_drag: true,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(TITLE);
            cx.new(|_| Preview)
        },
    );
    cx.spawn(async move |cx| {
        let handle = open.await.ok();
        cx.update(|cx| {
            let live = cx.global_mut::<Live>();
            live.opening_preview = false;
            live.preview = handle;
            cx.refresh_windows();
            if handle.is_none() {
                stop("Cannot open protected preview", cx);
            }
        });
    })
    .detach();
}

struct Preview;
impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .when_some(
                cx.global::<Live>()
                    .frame
                    .as_ref()
                    .filter(|_| !cx.global::<KakusuRuntime>().config.live.review_required),
                |d, f| d.child(surface(f.surface()).size_full()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    #[test]
    fn only_effective_strict_scan_changes_invalidate_the_session() {
        let old = AppConfig::default();
        let mut next = old.clone();
        next.padding_px = 8;
        next.detect_qr_codes = false;
        next.auto_copy = true;
        assert!(!super::scan_changed(&old, &next));
        next.padding_px = 9;
        assert!(super::scan_changed(&old, &next));
        next.padding_px = 4;
        next.detect_barcodes = true;
        assert!(super::scan_changed(&old, &next));
    }

    #[test]
    fn trigger_fires_only_once_per_launch() {
        let mut previous = false;
        assert!(trigger_edge(&mut previous, true));
        assert!(!trigger_edge(&mut previous, true));
        assert!(!trigger_edge(&mut previous, false));
        assert!(trigger_edge(&mut previous, true));
    }

    #[test]
    fn live_preferences_are_opt_in_and_round_trip() {
        let mut config: AppConfig = toml::from_str("auto_watch = true").unwrap();
        assert_eq!(config.live.trigger, "");
        assert!(
            config
                .live
                .blocked
                .iter()
                .any(|id| id == "com.obsproject.obs-studio")
        );
        config.live.trigger = "org.kakusu.SyntheticMotion".to_owned();
        config.live.regions.push(BBox::new(100, 200, 4000, 1000));
        config.live.display = 7;
        let saved = toml::to_string(&config).unwrap();
        assert_eq!(toml::from_str::<AppConfig>(&saved).unwrap(), config);
    }

    #[test]
    fn pins_and_triggers_do_not_refresh_source_inclusion() {
        let current = Preferences::default();
        let mut changed = current.clone();
        changed.regions.push(BBox::new(1, 1, 20, 20));
        changed.trigger = "org.fake.Test".into();
        assert!(!source_changed(&current, &changed));
        changed.blocked.push("org.fake.Other".into());
        assert!(source_changed(&current, &changed));
        changed = current.clone();
        changed.display = 3;
        assert!(source_changed(&current, &changed));
        changed = current.clone();
        changed.only = "org.fake.Test".into();
        assert!(source_changed(&current, &changed));
    }

    #[allow(unsafe_code)]
    fn inspect_synthetic(frame: &Protected) -> u8 {
        use objc2_core_video::*;
        let buffer = frame.surface();
        // SAFETY: retained 420f buffer. Only borrow luma while locked.
        unsafe {
            let flags = CVPixelBufferLockFlags::empty();
            assert_eq!(CVPixelBufferLockBaseAddress(&buffer, flags), 0);
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 0).cast::<u8>();
            let row = |y: usize| std::slice::from_raw_parts(base.add(stride * y), 1920);
            // Anchor to the synthetic 56pt white square. The center of
            // the value is 215pt to its left. A solid black frame fails.
            let (x, y) = (0..1080)
                .find_map(|y| row(y).iter().rposition(|v| *v > 245).map(|x| (x, y)))
                .expect("missing white control");
            let edge = (y..1080).filter(|&r| row(r)[x - 5] > 245).count();
            assert!(edge > 15);
            let mid = y + edge / 2;
            for r in mid - 3..mid + 3 {
                assert!(
                    row(r)[x - edge * 5..x - edge * 3].iter().all(|v| *v == 0),
                    "synthetic token exposed"
                );
            }
            // The hue-changing panel is below the text, separated from
            // both the control and its shadow.
            let value = (mid + edge..1080)
                .rev()
                .find_map(|r| row(r).iter().copied().find(|v| *v > 45))
                .expect("motion missing");
            assert_eq!(CVPixelBufferUnlockBaseAddress(&buffer, flags), 0);
            value
        }
    }

    #[test]
    #[ignore = "requires an unlocked Mac and the synthetic source launched by smoke.sh"]
    fn live_smoke() {
        let mut config = AppConfig::default();
        config.live.only = "org.kakusu.SyntheticMotion".into();
        let session = strict_session(config, crate::worker::OcrEngineHandle::default()).unwrap();
        let start = std::time::Instant::now();
        let mut stats = kakusu_live::Stats::default();
        let mut times = vec![];
        let mut motion = std::collections::HashSet::new();
        let seconds_to_run = std::env::var("KAKUSU_SMOKE_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(30)
            .clamp(30, 3600);
        while start.elapsed() < Duration::from_secs(seconds_to_run) {
            std::thread::sleep(Duration::from_millis(16));
            match session.output() {
                Output::Failed(err) => panic!("{err}"),
                Output::Ready(frame) if frame.stats.composed != stats.composed => {
                    assert_eq!(frame.size, (1920, 1080));
                    assert!(!frame.stats.retrying);
                    assert!(frame.masks.len() > 1);
                    assert!(frame.stats.masked_bps > 0 && frame.stats.masked_bps < 10000);
                    motion.insert(inspect_synthetic(&frame));
                    stats = frame.stats;
                    times.push(stats.latency_ms);
                }
                Output::Starting | Output::Ready(_) => (),
            }
        }
        let seconds = start.elapsed().as_secs_f64();
        session.shutdown();
        times.sort_unstable();
        let count = times.len();
        assert!(count as f64 / seconds > 1. && motion.len() > 5);
        eprintln!(
            "input {:.2} fps, consumer {:.2} fps, latency p50/p95/p99 {}/{}/{} ms, {stats:?}",
            stats.received as f64 / seconds,
            count as f64 / seconds,
            times[count / 2],
            times[count * 95 / 100],
            times[count * 99 / 100]
        );
        assert!(stats.received as f64 / seconds > 28.);
    }
}
