//! Live controls and drag-to-mask monitor. The OBS window has no controls.
use gpui::{
    App, Bounds, Context, MouseButton, MouseMoveEvent, Pixels, Point, Render, Window, canvas, div,
    prelude::*, px, rgb, surface,
};
use kakusu_core::BBox;
use std::{cell::Cell, rc::Rc};

use super::{Action, Live, Preferences, edit, handle, refresh};
use crate::{KakusuRuntime, theme::Palette};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Tab {
    #[default]
    Source,
    Block,
    Trigger,
}

#[derive(Default)]
pub(super) struct Controls {
    tab: Tab,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}

fn button(
    id: impl Into<gpui::ElementId>,
    text: impl Into<gpui::SharedString>,
    selected: bool,
    p: &Palette,
    click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let hover = if selected { p.accent_hover } else { p.bg_hover };
    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.))
        .px_3()
        .rounded(px(6.))
        .bg(if selected { p.accent } else { p.bg_elevated })
        .text_color(if selected {
            p.accent_text
        } else {
            p.text_primary
        })
        .hover(move |s| s.bg(hover))
        .on_click(move |_, _, cx| click(cx))
        .child(text.into())
}

// Coordinates on the contained video, excluding any letterboxing.
fn region(
    bounds: Bounds<Pixels>,
    size: (u32, u32),
    start: Point<Pixels>,
    end: Point<Pixels>,
) -> Option<BBox> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (w / size.0 as f32).min(h / size.1 as f32);
    if scale <= 0. {
        return None;
    }
    let axis = |a: Pixels, b: Pixels, origin: Pixels, total: f32, span: u32| {
        let length = span as f32 * scale;
        let offset = f32::from(origin) + (total - length) * 0.5;
        let unit = |x: Pixels| (f32::from(x) - offset).clamp(0., length);
        let start = unit(a.min(b));
        let end = unit(a.max(b));
        if end - start < 4. {
            return None;
        }
        let lo = (start / length * 10000.).floor() as u32;
        Some((lo, (end / length * 10000.).ceil() as u32 - lo))
    };
    let (x, w) = axis(start.x, end.x, bounds.origin.x, w, size.0)?;
    let (y, h) = axis(start.y, end.y, bounds.origin.y, h, size.1)?;
    Some(BBox::new(x, y, w, h))
}

impl Controls {
    fn header(p: &Palette, live: &Live, review_required: bool) -> impl IntoElement {
        let active = live.session.is_some() || live.restart;
        let status_color = if active && !live.frame.as_ref().is_some_and(|f| f.stats.retrying) {
            p.jade_text
        } else {
            p.warn_text
        };
        div()
            .h(px(62.))
            .px_5()
            .flex()
            .items_center()
            .gap_3()
            .bg(p.bg_chrome)
            .border_b_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Live Shield"),
            )
            .child(div().flex_1().text_color(status_color).child(live.status))
            .child(button(
                "toggle",
                if active {
                    "Stop"
                } else if live.blackout {
                    "Resume Shield"
                } else if review_required {
                    "Check locally"
                } else {
                    "Start Shield"
                },
                !active,
                p,
                |cx| {
                    if cx.global::<Live>().blackout {
                        super::resume(cx);
                    } else {
                        handle(Action::Toggle, cx);
                    }
                },
            ))
            .child(button("blackout", "Blackout", active, p, |cx| {
                handle(Action::Blackout, cx);
            }))
            .when_some(live.preview.filter(|_| !active), |row, h| {
                row.child(button(
                    "close-preview",
                    "Close preview",
                    false,
                    p,
                    move |cx| {
                        let _ = h.update(cx, |_, window, _| window.remove_window());
                    },
                ))
            })
            .when(active || live.preview.is_none(), |row| {
                row.child(button("preview", "Show preview", false, p, |cx| {
                    handle(Action::Preview, cx);
                }))
            })
    }
    fn monitor(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        let live = cx.global::<Live>();
        div()
            .id("mask-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .bg(rgb(0))
            .overflow_hidden()
            .cursor_crosshair()
            .flex()
            .items_center()
            .justify_center()
            .when_some(live.frame.as_ref(), |d, f| {
                d.child(surface(f.surface()).size_full())
            })
            .when(live.frame.is_none(), |d| {
                d.child(
                    div()
                        .text_color(rgb(0x00ab_abaa))
                        .child("Protected Preview is black"),
                )
            })
            .child(
                canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .when_some(self.drag.zip(self.bounds.get()), |d, ((a, b), bounds)| {
                d.child(
                    div()
                        .absolute()
                        .left(a.x.min(b.x) - bounds.origin.x)
                        .top(a.y.min(b.y) - bounds.origin.y)
                        .w((a.x - b.x).abs())
                        .h((a.y - b.y).abs())
                        .border_2()
                        .border_color(p.accent)
                        .bg(p.accent_fill),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    if cx.global::<Live>().frame.is_some() {
                        this.drag = Some((e.position, e.position));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some((_, b)) = &mut this.drag {
                    *b = e.position;
                    cx.notify();
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, _, cx| {
                    if let Some((a, _)) = this.drag.take()
                        && let Some(bounds) = this.bounds.get()
                        && let Some(frame) = &cx.global::<Live>().frame
                        && let Some(b) = region(bounds, frame.size, a, e.position)
                    {
                        edit(cx, |prefs| prefs.pin(b));
                    }
                    cx.notify();
                }),
            )
    }

    fn tabs(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let mut row = div().flex().gap_1();
        for (label, tab) in [
            ("Source", Tab::Source),
            ("Blocklist", Tab::Block),
            ("Auto-start", Tab::Trigger),
        ] {
            row = row.child(
                div()
                    .id(label)
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(28.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if self.tab == tab {
                        p.accent
                    } else {
                        p.text_secondary
                    })
                    .bg(if self.tab == tab {
                        p.accent_fill
                    } else {
                        p.bg_track
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn apps(&self, p: &Palette, prefs: &Preferences, live: &Live) -> impl IntoElement {
        let tab = self.tab;
        let hover = p.bg_hover;
        let mut apps = live.sources.apps.clone();
        let extra = match tab {
            Tab::Source => std::slice::from_ref(&prefs.only),
            Tab::Trigger => std::slice::from_ref(&prefs.trigger),
            Tab::Block => prefs.blocked.as_slice(),
        };
        for id in extra {
            if !id.is_empty() && !apps.iter().any(|(bid, _)| bid == id) {
                apps.insert(0, (id.clone(), id.clone()));
            }
        }
        if tab != Tab::Block {
            apps.insert(
                0,
                (
                    String::new(),
                    if tab == Tab::Source {
                        "All allowed apps"
                    } else {
                        "Manual start only"
                    }
                    .into(),
                ),
            );
        }
        div()
            .id(("apps", tab as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(apps.into_iter().enumerate().map(move |(i, (id, name))| {
                let blocked = prefs.blocked.contains(&id);
                let selected = match tab {
                    Tab::Source => prefs.only == id,
                    Tab::Trigger => prefs.trigger == id,
                    Tab::Block => blocked,
                };
                let mark = if selected {
                    "✓"
                } else if blocked && tab == Tab::Source {
                    "Blocked"
                } else {
                    ""
                };
                div()
                    .id(("live-app", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded(px(5.))
                    .hover(move |s| s.bg(hover))
                    .text_color(if selected { p.accent } else { p.text_primary })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(name))
                            .when(!id.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.))
                                        .truncate()
                                        .text_color(p.text_muted)
                                        .child(id.clone()),
                                )
                            }),
                    )
                    .child(mark)
                    .when(!(blocked && tab == Tab::Source), |d| {
                        d.cursor_pointer().on_click(move |_, _, cx| {
                            edit(cx, |cfg| match tab {
                                Tab::Source => cfg.only.clone_from(&id),
                                Tab::Trigger => cfg.trigger.clone_from(&id),
                                Tab::Block if blocked => cfg.blocked.retain(|x| x != &id),
                                Tab::Block => cfg.blocked.push(id.clone()),
                            });
                        })
                    })
            }))
    }

    fn sidebar(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let prefs = &cx.global::<KakusuRuntime>().config.live;
        let live = cx.global::<Live>();
        let displays = &live.sources.displays;
        let selector = div()
            .id("display-list")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(98.))
            .overflow_y_scroll()
            .children(
                std::iter::once((0, "Main display".to_owned()))
                    .chain(displays.iter().cloned())
                    .map(|(id, name)| {
                        button(
                            ("display", id as usize),
                            name,
                            prefs.display == id,
                            p,
                            move |cx| edit(cx, |cfg| cfg.display = id),
                        )
                    }),
            );
        let help = match self.tab {
            Tab::Source => "Choose a source on this display. Restart to include newly opened apps.",
            Tab::Block => "Checked apps stay out of the preview. Click an app to change its rule.",
            Tab::Trigger => {
                "Start when this app opens or is running at Kakusu launch. Recording activity is unknown."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(300.))
            .p_4()
            .bg(p.bg_chrome)
            .border_l_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child("Capture display")
                    .child(button(
                        "refresh",
                        if !live.has_permission {
                            "Allow access"
                        } else if live.loading {
                            "Loading…"
                        } else {
                            "Refresh"
                        },
                        false,
                        p,
                        |cx| {
                            if !kakusu_live::permitted(true) {
                                cx.global_mut::<Live>().status =
                                    "Allow Screen Recording in System Settings, then reopen Kakusu";
                            }
                            refresh(cx);
                            cx.refresh_windows();
                        },
                    )),
            )
            .child(selector)
            .when(
                prefs.display != 0 && !displays.iter().any(|d| d.0 == prefs.display),
                |d| d.child(div().text_color(p.warn_text).child("Display unavailable")),
            )
            .child(self.tabs(p, cx))
            .child(div().text_color(p.text_secondary).child(help))
            .child(self.apps(p, prefs, live))
            .child(button(
                "overlay",
                if live.overlay {
                    "Desktop boxes on"
                } else {
                    "Desktop boxes off"
                },
                live.overlay,
                p,
                |cx| {
                    let display = cx.global::<KakusuRuntime>().config.live.display;
                    let live = cx.global_mut::<Live>();
                    live.overlay = !live.overlay;
                    kakusu_live::overlay(display, live.frame.as_ref().filter(|_| live.overlay));
                    cx.refresh_windows();
                },
            ))
            .child(div().text_color(p.warn_text).child(
                "Desktop boxes can lag or be bypassed. App exclusions apply only to the preview.",
            ))
    }
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = &cx.global::<KakusuRuntime>().config;
        let p = &Palette::for_mode(config.theme);
        let live = cx.global::<Live>();

        let display = config.live.display;
        let (count, scope) = if display == 0 {
            (config.live.regions.len(), "all displays")
        } else {
            (
                config
                    .live
                    .display_regions
                    .iter()
                    .filter(|p| p.display == display)
                    .count(),
                "this display",
            )
        };
        let metrics = live.frame.as_ref().map_or_else(
            || "Waiting for protected video".to_owned(),
            |frame| {
                let stats = frame.stats;
                format!(
                    "{} captured  ·  {} protected  ·  {} skipped  ·  {} ms delay  ·  {}% masked",
                    stats.received,
                    stats.composed,
                    stats.skipped,
                    stats.latency_ms,
                    stats.masked_bps / 100
                )
            },
        );
        let regions = div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(format!("Drag to mask on {scope}  ·  {count} pins")),
            )
            .when(count > 0, |row| {
                row.child(button("remove", "Remove last", false, p, |cx| {
                    edit(cx, |cfg| {
                        if cfg.display == 0 {
                            cfg.regions.pop();
                        } else if let Some(i) = cfg
                            .display_regions
                            .iter()
                            .rposition(|p| p.display == cfg.display)
                        {
                            cfg.display_regions.remove(i);
                        }
                    });
                }))
            });
        let monitor = div()
            .flex().flex_col().flex_1().min_w_0().gap_3().p_5()
            .child(div().text_color(p.text_secondary).child("In OBS, capture only the Kakusu — Protected Preview window."))
            .child(self.monitor(p,cx))
            .child(div().text_color(p.text_secondary).child(metrics))
            .child(regions)
            .when(config.live.review_required, |d|d.child(div().flex().gap_2().items_center()
                 .child("Verify this source locally. Shared output stays black.")
                 .when(live.frame.as_ref().is_some_and(|f|!f.stats.retrying),|d|d.child(button("confirm","Share source",true,p,super::confirm)))))
            .when(config.invalid_file,|d|d.child(div().text_color(p.warn_text).child("Repair config.toml and reopen Kakusu. Saving and Shield disabled.")))
            .when(live.unsaved,|d|d.child(div().text_color(p.warn_text)
                .child("Could not save changes. Settings last only for this session.")))
            .child(div().text_color(p.text_secondary)
                .child("The upper right stays covered for notifications. OCR may miss secrets. Block private apps before sharing."));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg_canvas)
            .text_color(p.text_primary)
            .text_size(px(12.))
            .child(Self::header(p, live, config.live.review_required))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(monitor)
                    .child(self.sidebar(p, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn drag_ignores_letterbox_and_handles_reverse_direction() {
        let bounds = Bounds::new(point(px(10.), px(10.)), size(px(400.), px(400.)));
        let corner = point(px(10.), px(10.));
        let mid = point(px(210.), px(210.));
        let video = (1920, 1080);
        assert_eq!(
            region(bounds, video, mid, corner),
            Some(BBox::new(0, 0, 5000, 5000))
        );
        assert_eq!(
            region(bounds, video, corner, point(px(180.), px(50.))),
            None
        );
        assert_eq!(region(bounds, video, mid, mid), None);
    }
}
