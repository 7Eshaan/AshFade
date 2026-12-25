//! Working screenshot canvas, double-contrast monochrome overlays, floating HUD, and inspector strip.

use std::rc::Rc;
use std::sync::Arc;

use ashfade_core::{BBox, Detection, SecretKind};
use gpui::{
    AnimationExt, AnyElement, Bounds, BoxShadow, Context, MouseButton, MouseDownEvent, ScrollEvent,
    SpringAnimation, Window, canvas, div, fill, img, linear_color_stop, linear_gradient, point,
    prelude::*, px, rgb, rgba, size,
};

use super::{AshFadeWorkspace, LoadedImage, ViewMode};
use crate::icons::{icon, paths as icon_paths};
use crate::motion::{SPRING_POP, render_rolling_readout};
use crate::theme::Palette;

fn paint_stage_rulers(
    bounds: Bounds<gpui::Pixels>,
    tick_minor: gpui::Hsla,
    tick_major: gpui::Hsla,
    window: &mut Window,
) {
    let origin_x = f32::from(bounds.origin.x);
    let origin_y = f32::from(bounds.origin.y);
    let stage_w = f32::from(bounds.size.width).max(1.0);
    let stage_h = f32::from(bounds.size.height).max(1.0);
    let step = 24.0_f32;

    let mut col = 1usize;
    let mut pos_x = origin_x + step;
    while pos_x < origin_x + stage_w - 12.0 {
        let is_major = col.is_multiple_of(4);
        let len = if is_major { 7.0 } else { 3.5 };
        let color = if is_major { tick_major } else { tick_minor };
        window.paint_quad(fill(
            Bounds::new(point(px(pos_x), px(origin_y)), size(px(1.0), px(len))),
            color,
        ));
        pos_x += step;
        col += 1;
    }

    let mut row = 1usize;
    let mut pos_y = origin_y + step;
    while pos_y < origin_y + stage_h - 12.0 {
        let is_major = row.is_multiple_of(4);
        let len = if is_major { 7.0 } else { 3.5 };
        let color = if is_major { tick_major } else { tick_minor };
        window.paint_quad(fill(
            Bounds::new(point(px(origin_x), px(pos_y)), size(px(len), px(1.0))),
            color,
        ));
        pos_y += step;
        row += 1;
    }
}

fn paint_stage_frame_marks(
    frame: Bounds<gpui::Pixels>,
    crop_mark: gpui::Hsla,
    window: &mut Window,
) {
    let frame_left = f32::from(frame.left());
    let frame_top = f32::from(frame.top());
    let frame_w = f32::from(frame.size.width);
    let frame_h = f32::from(frame.size.height);

    let gap = 7.0_f32;
    let arm = 9.0_f32;
    let left = frame_left - gap;
    let right = frame_left + frame_w + gap;
    let top = frame_top - gap;
    let bottom = frame_top + frame_h + gap;

    let segs = [
        (left, top, arm, 1.0),
        (left, top, 1.0, arm),
        (right - arm, top, arm, 1.0),
        (right - 1.0, top, 1.0, arm),
        (left, bottom - 1.0, arm, 1.0),
        (left, bottom - arm, 1.0, arm),
        (right - arm, bottom - 1.0, arm, 1.0),
        (right - 1.0, bottom - arm, 1.0, arm),
    ];
    for (seg_x, seg_y, seg_w, seg_h) in segs {
        window.paint_quad(fill(
            Bounds::new(point(px(seg_x), px(seg_y)), size(px(seg_w), px(seg_h))),
            crop_mark,
        ));
    }
}

impl AshFadeWorkspace {
    /// Calm optical darkroom / proofing-bench backdrop behind the loaded screenshot:
    /// deep matte neutral surface, subtle perimeter ruler hairlines, and precision
    /// viewfinder corner crop marks hugging `image_bounds`.
    fn render_stage_backdrop(&self, pal: &Palette) -> impl IntoElement {
        let is_dark = pal.is_dark();
        let stage_bg: gpui::Hsla = if is_dark {
            rgb(0x0000_0000).into()
        } else {
            rgb(0x00ea_ecef).into()
        };
        let tick_minor: gpui::Hsla = if is_dark {
            rgba(0xffff_ff0d).into()
        } else {
            rgba(0x0000_0010).into()
        };
        let tick_major: gpui::Hsla = if is_dark {
            rgba(0xffff_ff1a).into()
        } else {
            rgba(0x0000_001c).into()
        };
        let crop_mark: gpui::Hsla = if is_dark {
            rgba(0xffff_ff2c).into()
        } else {
            rgba(0x0000_002e).into()
        };
        let frame_bounds = Rc::clone(&self.image_bounds);

        div().absolute().inset_0().bg(stage_bg).child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    paint_stage_rulers(bounds, tick_minor, tick_major, window);
                    if let Some(frame) = frame_bounds.get() {
                        paint_stage_frame_marks(frame, crop_mark, window);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    /// Crisp Ember Orange optical scanline with a translucent trailing veil.
    fn render_scanline_overlay(&self, display_h: f32, pal: &Palette) -> Option<AnyElement> {
        let progress = self.scan_anim_progress?;
        let y = (display_h * progress).clamp(0.0, display_h);
        let trail_h = 48.0_f32.min(y);
        let transparent = gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.0);
        let veil = gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.28);

        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px((y - trail_h).max(0.0)))
                .h(px(trail_h.max(2.0)))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(transparent, 0.0),
                    linear_color_stop(veil, 1.0),
                ))
                .border_b_2()
                .border_color(pal.accent)
                .shadow(vec![BoxShadow {
                    color: gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.45),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(8.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .into_any_element(),
        )
    }

    fn decorate_split_stage(
        stage: gpui::Stateful<gpui::Div>,
        percent: f64,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let increment = cx.weak_entity();
        let decrement = cx.weak_entity();
        let focus_ring = pal.accent;
        stage
            .cursor_col_resize()
            .tab_index(0)
            .focus_visible(move |s| {
                s.shadow(vec![
                    BoxShadow::new(px(0.0), px(0.0), focus_ring).spread_radius(px(2.0)),
                ])
            })
            .role(gpui::Role::Slider)
            .aria_label("Image comparison")
            .aria_description(
                "Before on the left, after on the right. Use the left and right arrow keys.",
            )
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_numeric_value(percent)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(100.0)
            .aria_numeric_value_step(10.0)
            .on_a11y_action(gpui::AccessibleAction::Increment, move |_, _, cx| {
                let _ = increment.update(cx, |this, cx| this.nudge_split(0.1, cx));
            })
            .on_a11y_action(gpui::AccessibleAction::Decrement, move |_, _, cx| {
                let _ = decrement.update(cx, |this, cx| this.nudge_split(-0.1, cx));
            })
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.compare.hovered = *over;
                cx.notify();
            }))
    }

    fn render_screenshot_stage(
        &self,
        session: &LoadedImage,
        display_w: f32,
        display_h: f32,
        scale: f32,
        pal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let base_image = match self.view_mode {
            ViewMode::Original => session
                .original_render
                .as_ref()
                .or(session.redacted_render.as_ref())
                .map(Arc::clone),
            ViewMode::Redacted | ViewMode::Split => session
                .redacted_render
                .as_ref()
                .or(session.original_render.as_ref())
                .map(Arc::clone),
        };

        let bounds_cell = Rc::clone(&self.image_bounds);
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                bounds_cell.set(Some(bounds));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let overlays: Vec<_> = if self.view_mode == ViewMode::Split || !self.show_overlays {
            Vec::new()
        } else {
            session
                .detections
                .iter()
                .enumerate()
                .map(|(idx, det)| self.render_detection_box(idx, det, scale, display_h, pal, cx))
                .collect()
        };

        let split = self.view_mode == ViewMode::Split
            && session.redacted_render.is_some()
            && session.original_render.is_some();
        let scanline = self.render_scanline_overlay(display_h, pal);
        let drag_preview = self.render_drag_preview(pal);

        div()
            .id("screenshot-stage")
            .ml(px(self.pan.0))
            .mt(px(self.pan.1))
            .mr(px(-self.pan.0))
            .mb(px(-self.pan.1))
            .when(split, |stage| {
                Self::decorate_split_stage(stage, self.compare.percent(), pal, cx)
            })
            .when(
                self.view_mode != ViewMode::Split,
                gpui::Styled::cursor_crosshair,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.handle_canvas_mouse_down(event, cx);
                }),
            )
            .relative()
            .flex_shrink_0()
            .w(px(display_w))
            .h(px(display_h))
            .rounded(px(8.0))
            .border_1()
            .border_color(pal.border_default)
            .shadow(pal.stage_shadows())
            .map(|stage| {
                if split
                    && let (Some(orig), Some(after)) = (
                        session.original_render.as_ref().map(Arc::clone),
                        base_image.clone(),
                    )
                {
                    stage.child(self.compare.overlay(orig, after, display_w, display_h, pal))
                } else if let Some(image) = base_image {
                    stage.child(
                        div()
                            .size_full()
                            .rounded(px(8.0))
                            .overflow_hidden()
                            .child(img(image).w(px(display_w)).h(px(display_h))),
                    )
                } else {
                    stage
                }
            })
            .child(bounds_tracker)
            .children(overlays)
            .when_some(self.check_overlay(scale, pal), gpui::ParentElement::child)
            .when_some(scanline, gpui::ParentElement::child)
            .when_some(drag_preview, gpui::ParentElement::child)
    }

    pub(super) fn render_working_canvas(
        &self,
        session: &LoadedImage,
        pal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (fit_w, fit_h, base_scale) =
            Self::compute_fit_rect(session.original.width(), session.original.height(), window);
        let display_w = fit_w * self.zoom;
        let display_h = fit_h * self.zoom;
        let scale = base_scale * self.zoom;

        div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.handle_canvas_scroll(event, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if this.zoom > 1.01 {
                        this.pan_drag = Some((event.position, this.pan));
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .px_6()
                    .py_5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(self.render_stage_backdrop(pal))
                    .child(
                        self.render_screenshot_stage(session, display_w, display_h, scale, pal, cx),
                    )
                    .child(self.render_canvas_hud(pal, cx)),
            )
            .child(self.render_review(session, pal, cx))
            .child(self.render_unified_inspector_bar(session, pal, cx))
    }

    /// Compact floating monochrome canvas HUD (bottom-right): Overlays Eye toggle (`H`) + Zoom pill.
    fn render_canvas_hud(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let overlays_on = self.show_overlays;

        div()
            .absolute()
            .right_5()
            .bottom_4()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .flex()
            .items_center()
            .gap_1p5()
            .when(self.view_mode != ViewMode::Split, |this| {
                this.child(
                    div()
                        .id("overlays-toggle-btn")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.handle_toggle_overlays(cx)))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .h(px(30.0))
                        .px_2p5()
                        .rounded(px(8.0))
                        .bg(if overlays_on {
                            pal.bg_hud
                        } else {
                            pal.accent_bg
                        })
                        .hover(move |s| {
                            if overlays_on {
                                s.bg(pal.bg_hover).border_color(pal.border_strong)
                            } else {
                                s.bg(pal.accent_bg).border_color(pal.accent)
                            }
                        })
                        .border_1()
                        .border_color(if overlays_on {
                            pal.border_default
                        } else {
                            pal.accent_border
                        })
                        .shadow(pal.hud_shadows())
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if overlays_on {
                            pal.text_secondary
                        } else {
                            pal.accent_text
                        })
                        .child(icon(
                            if overlays_on {
                                icon_paths::EYE
                            } else {
                                icon_paths::EYE_OFF
                            },
                            13.0,
                            if overlays_on {
                                pal.text_secondary
                            } else {
                                pal.accent_text
                            },
                        ))
                        .child(if overlays_on { "Overlays" } else { "Hidden" })
                        .child(Self::render_kbd("H", pal)),
                )
            })
            .child(self.render_zoom_pill(pal, cx))
    }

    fn render_zoom_pill(&self, pal: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let pct = (self.zoom * 100.0).round() as u32;
        let is_zoomed = (self.zoom - 1.0).abs() > 0.01;
        let zoom_gen = self.zoom_generation as usize;

        div()
            .flex()
            .items_center()
            .h(px(30.0))
            .rounded(px(8.0))
            .bg(pal.bg_hud)
            .border_1()
            .border_color(pal.border_default)
            .shadow(pal.hud_shadows())
            .overflow_hidden()
            .text_size(px(11.0))
            .child(
                div()
                    .id("zoom-out-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_out(cx)))
                    .w(px(28.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .active(|s| s.bg(pal.bg_active))
                    .child(icon(icon_paths::MINUS, 11.5, pal.text_secondary)),
            )
            .child(
                div()
                    .id("zoom-reset-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_reset(cx)))
                    .min_w(px(46.0))
                    .px_2()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_r_1()
                    .border_color(pal.border_subtle)
                    .hover(|s| s.bg(pal.bg_hover))
                    .child(render_rolling_readout(
                        "zoom-pct",
                        zoom_gen,
                        format!("{pct}%"),
                        Self::monospace_font(),
                        if is_zoomed {
                            pal.text_primary
                        } else {
                            pal.text_secondary
                        },
                        11.0,
                    )),
            )
            .child(
                div()
                    .id("zoom-in-btn")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_in(cx)))
                    .w(px(28.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(pal.bg_hover))
                    .active(|s| s.bg(pal.bg_active))
                    .child(icon(icon_paths::PLUS, 11.5, pal.text_secondary)),
            )
            .when(is_zoomed, |this| {
                this.child(
                    div()
                        .id("zoom-fit-btn")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.handle_zoom_reset(cx)))
                        .px_2p5()
                        .h_full()
                        .flex()
                        .items_center()
                        .border_l_1()
                        .border_color(pal.border_subtle)
                        .hover(|s| s.bg(pal.bg_hover))
                        .text_size(px(11.0))
                        .text_color(pal.accent_text)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Fit"),
                )
            })
    }

    /// Unified 36px monochrome Inspector + Category filter strip above the bottom bar.
    fn render_unified_inspector_bar(
        &self,
        session: &LoadedImage,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let show_cats = self.view_mode != ViewMode::Split && !session.detections.is_empty();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .h(px(36.0))
            .overflow_hidden()
            .px_5()
            .bg(pal.bg_chrome)
            .border_t_1()
            .border_color(pal.border_subtle)
            .child(self.render_explanation_strip(session, pal))
            .when(show_cats, |this| {
                this.child(Self::render_category_bar(session, pal, cx))
            })
    }

    fn render_category_bar(session: &LoadedImage, pal: &Palette, cx: &Context<Self>) -> AnyElement {
        const ORDER: &[SecretKind] = &[
            SecretKind::ApiKey,
            SecretKind::PrivateKey,
            SecretKind::Token,
            SecretKind::EnvSecret,
            SecretKind::Financial,
            SecretKind::GovernmentId,
            SecretKind::Email,
            SecretKind::Phone,
            SecretKind::NetworkAddress,
            SecretKind::QrCode,
            SecretKind::HostPath,
            SecretKind::HighEntropy,
            SecretKind::Manual,
        ];

        let mut groups: Vec<(SecretKind, usize, usize)> = Vec::new();
        for &kind in ORDER {
            let total = session.detections.iter().filter(|d| d.kind == kind).count();
            if total > 0 {
                let enabled = session
                    .detections
                    .iter()
                    .filter(|d| d.kind == kind && d.enabled)
                    .count();
                groups.push((kind, enabled, total));
            }
        }

        div()
            .relative()
            .flex()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .overflow_hidden()
            .gap_3p5()
            .children(
                groups
                    .into_iter()
                    .enumerate()
                    .map(|(i, (kind, enabled, total))| {
                        let (_stroke, _fill, _chip_bg, _chip_border, chip_text) =
                            pal.kind_colors(kind);
                        let active = enabled > 0;
                        let hover_muted = pal.text_secondary;
                        div()
                            .id(("cat-pill", i))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_toggle_category(kind, window, cx);
                            }))
                            .flex()
                            .items_center()
                            .gap_1()
                            .py_0p5()
                            .font_family(Self::monospace_font())
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if active { chip_text } else { pal.text_muted })
                            .when(!active, |el| el.opacity(0.55))
                            .hover(move |s| {
                                if active {
                                    s.opacity(0.78)
                                } else {
                                    s.opacity(0.9).text_color(hover_muted)
                                }
                            })
                            .child(format!("-{}", kind.chip_label()))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::NORMAL)
                                    .opacity(0.72)
                                    .child(if enabled == total {
                                        format!("{total}")
                                    } else {
                                        format!("{enabled}/{total}")
                                    }),
                            )
                    }),
            )
            .into_any_element()
    }

    fn drag_rect(&self, idx: usize) -> Option<BBox> {
        self.edit_drag.filter(|d| d.index == idx).map(|d| d.rect)
    }

    fn detection_opacity(&self, top: f32, display_h: f32, is_hovered: bool) -> f32 {
        let any_hovered = self.hovered_detection.is_some() || self.review.selected.is_some();
        // Progressive scanline reveal: boxes light up smoothly as the optical beam sweeps past.
        let reveal_opacity = match self.scan_anim_progress {
            Some(progress) => {
                let norm_y = (top / display_h.max(1.0)).clamp(0.0, 1.0);
                ((progress - norm_y + 0.08) / 0.14).clamp(0.0, 1.0)
            }
            None => 1.0,
        };
        // Hover-Spotlight: dim sibling boxes gently so the inspected secret stands out cleanly.
        if any_hovered && !is_hovered {
            reveal_opacity * 0.28
        } else {
            reveal_opacity
        }
    }

    fn render_detection_box(
        &self,
        idx: usize,
        det: &Detection,
        scale: f32,
        display_h: f32,
        pal: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let selected = self.review.selected == Some(idx);
        let manual = self
            .session
            .as_ref()
            .is_some_and(|s| idx >= s.automatic_len);
        let rect = self.drag_rect(idx).unwrap_or(det.rect);
        let left = rect.x as f32 * scale;
        let top = rect.y as f32 * scale;
        let width = (rect.width as f32 * scale).max(8.0);
        let height = (rect.height as f32 * scale).max(8.0);
        let is_hovered = self.hovered_detection == Some(idx) || selected;

        let box_opacity = self.detection_opacity(top, display_h, is_hovered);
        let (border, fill_color, _chip_bg, _chip_border, chip_text) = if det.enabled {
            pal.kind_colors(det.kind)
        } else {
            (
                pal.disabled_box_border,
                pal.disabled_box_fill,
                pal.bg_hud,
                pal.border_default,
                pal.text_muted,
            )
        };

        let chip_top = if top >= 23.0 { -22.0 } else { height + 4.0 };

        div()
            .id(("detection-box", idx))
            .cursor(if manual {
                gpui::CursorStyle::OpenHand
            } else {
                gpui::CursorStyle::PointingHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if manual {
                        this.begin_edit(idx, None, event.position, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.handle_right_click_detection(idx, window, cx);
                }),
            )
            .when(!manual, |el| {
                el.on_click(cx.listener(move |this, _, window, cx| {
                    this.handle_toggle_detection(idx, window, cx);
                }))
            })
            .on_hover(cx.listener(move |this, &hovered, _, cx| {
                if hovered {
                    this.hovered_detection = Some(idx);
                    cx.notify();
                } else if this.hovered_detection == Some(idx) {
                    this.hovered_detection = None;
                    cx.notify();
                }
            }))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .rounded(px(4.0))
            .opacity(box_opacity)
            // Quiet-at-rest: crisp double-contrast outline at rest, subtle spotlight + floating badge on hover
            .when(is_hovered || !det.enabled, |this| this.bg(fill_color))
            .when(is_hovered, gpui::Styled::border_2)
            .when(!is_hovered, gpui::Styled::border_1)
            .when(!det.enabled, gpui::Styled::border_dashed)
            .border_color(if selected { pal.accent } else { border })
            .when(det.enabled, |el| {
                el.shadow(Palette::detection_box_shadows(is_hovered || selected))
            })
            .when(
                manual && (is_hovered || self.edit_drag.is_some_and(|d| d.index == idx)),
                |el| el.children(Self::resize_handles(idx, width, height, pal, cx)),
            )
            .when(is_hovered, |this| {
                this.child(Self::render_detection_chip(
                    idx, det, chip_top, chip_text, pal,
                ))
            })
    }

    fn render_detection_chip(
        idx: usize,
        det: &Detection,
        chip_top: f32,
        chip_text: gpui::Hsla,
        pal: &Palette,
    ) -> impl IntoElement {
        div()
            .absolute()
            .left(px(0.0))
            .top(px(chip_top))
            .px_1p5()
            .py_0p5()
            .rounded(px(4.0))
            .bg(pal.bg_hud)
            .shadow(pal.hud_shadows())
            .font_family(Self::monospace_font())
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(chip_text)
            .whitespace_nowrap()
            .child(if det.enabled {
                det.kind.chip_label()
            } else {
                "SKIPPED"
            })
            .with_spring(
                ("det-chip-pop", idx),
                SpringAnimation::new(SPRING_POP).to(1.0_f32).from(0.0_f32),
                |el, t| el.opacity(t.clamp(0.0, 1.0)).mt(px((1.0 - t) * 3.0)),
            )
    }

    fn render_drag_preview(&self, pal: &Palette) -> Option<AnyElement> {
        let drag = self.drag_selection?;
        let bounds = self.image_bounds.get()?;
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);

        let x1 = (f32::from(drag.start.x) - ox).clamp(0.0, bw);
        let y1 = (f32::from(drag.start.y) - oy).clamp(0.0, bh);
        let x2 = (f32::from(drag.current.x) - ox).clamp(0.0, bw);
        let y2 = (f32::from(drag.current.y) - oy).clamp(0.0, bh);

        let left = x1.min(x2);
        let top = y1.min(y2);
        let width = (x1 - x2).abs().max(2.0);
        let height = (y1 - y2).abs().max(2.0);

        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .rounded(px(4.0))
                .bg(gpui::hsla(pal.accent.h, pal.accent.s, pal.accent.l, 0.16))
                .border_2()
                .border_dashed()
                .border_color(pal.accent)
                .shadow(Palette::detection_box_shadows(true))
                .into_any_element(),
        )
    }

    fn render_explanation_strip(&self, session: &LoadedImage, pal: &Palette) -> impl IntoElement {
        let base = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(px(11.5));

        if self.view_mode == ViewMode::Split {
            return base
                .text_color(pal.text_secondary)
                .child("Drag or click to compare · Arrow keys adjust (⇧ 10%) ·")
                .child(Self::render_kbd("B", pal))
                .child("Exit Split");
        }

        if let Some(item) = self.review.residual() {
            return base
                .text_color(pal.text_secondary)
                .child(if item.skipped.is_some() {
                    "Skipped on the source image · Check whether this area should stay visible."
                } else {
                    "PNG recheck · Inspect this area before adding a box. OCR can miss text."
                });
        }

        if let Some(idx) = self.review.selected.or(self.hovered_detection)
            && let Some(det) = session.detections.get(idx)
        {
            let (_stroke, _fill, _chip_bg, _chip_border, chip_text) = pal.kind_colors(det.kind);
            let action_hint = if idx >= session.automatic_len {
                if det.enabled {
                    "Drag to move · Drag a corner to resize · Right-click to remove"
                } else {
                    "Click to hide · Drag to move or resize"
                }
            } else if det.kind.is_visual_code() {
                if det.enabled {
                    "Click to keep visible"
                } else {
                    "Skipped · Click to re-hide"
                }
            } else if det.enabled {
                "Click to skip · Right-click for exceptions"
            } else {
                "Skipped · Click to re-hide · Right-click for exceptions"
            };

            return base
                .gap_2()
                .child(
                    div()
                        .font_family(Self::monospace_font())
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if det.enabled {
                            chip_text
                        } else {
                            pal.text_muted
                        })
                        .child(det.kind.chip_label()),
                )
                .child(
                    div()
                        .font_family(Self::monospace_font())
                        .text_size(px(10.5))
                        .text_color(pal.text_muted)
                        .child(Self::confidence_label(det.confidence)),
                )
                .child(div().text_color(pal.text_primary).child(det.reason.clone()))
                .child(
                    div()
                        .text_color(pal.text_muted)
                        .child(format!("· {action_hint}")),
                );
        }

        base.text_color(pal.text_muted)
            .child("Hover to inspect · Click to toggle · Drag to redact ·")
            .child(Self::render_kbd("B", pal))
            .child("Split")
            .child("·")
            .child(Self::render_kbd("J", pal))
            .child("Review")
    }
}
