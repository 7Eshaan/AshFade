//! Interactive macOS `⌘⇧4`-style crosshair region-selection screen capture overlay.
//!
//! Renders the frozen desktop screenshot inside a borderless full-display `WindowKind::PopUp`
//! window with a Sumi obsidian veil, Hanko Vermilion crosshair guides, live `W × H px`
//! resolution readout, `Enter` for full-screen capture, and `Esc` / right-click to cancel.
//! Zero temp files — everything stays strictly in RAM.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderImage, Window, div, img, prelude::*, px, rgb, rgba,
};
use image::RgbImage;
use kakusu_core::BBox;

use crate::theme::Palette;
use crate::worker::rgb_to_render_image;
use crate::workspace::LaunchAction;
use crate::{KakusuRuntime, close_other_capture_overlays, open_or_focus_window};

/// Full-display interactive region-selection overlay view.
pub(crate) struct CaptureOverlayView {
    focus_handle: FocusHandle,
    captured: RgbImage,
    render_image: Option<Arc<RenderImage>>,
    cursor: Option<Point<Pixels>>,
    drag_start: Option<Point<Pixels>>,
    drag_current: Option<Point<Pixels>>,
    restore_on_cancel: bool,
    finished: bool,
}

impl CaptureOverlayView {
    pub(crate) fn new(
        focus_handle: FocusHandle,
        captured: RgbImage,
        restore_on_cancel: bool,
    ) -> Self {
        let render_image = rgb_to_render_image(&captured);
        Self {
            focus_handle,
            captured,
            render_image: Some(render_image),
            cursor: None,
            drag_start: None,
            drag_current: None,
            restore_on_cancel,
            finished: false,
        }
    }

    pub(crate) fn drop_texture_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finished = true;
        if let Some(tex) = self.render_image.take() {
            cx.drop_image(tex, Some(window));
        }
        window.remove_window();
    }

    fn cleanup_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let my_id = window.window_handle().window_id();
        if let Some(tex) = self.render_image.take() {
            cx.drop_image(tex, Some(window));
        }
        close_other_capture_overlays(my_id, cx);
        window.remove_window();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        self.finished = true;
        let restore = self.restore_on_cancel;
        self.cleanup_and_close(window, cx);
        if restore {
            open_or_focus_window(LaunchAction::None, cx);
        }
    }

    fn commit_image(&mut self, image: RgbImage, window: &mut Window, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.cleanup_and_close(window, cx);
        open_or_focus_window(LaunchAction::LoadedImage(image), cx);
    }

    fn commit_full_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        let full = std::mem::take(&mut self.captured);
        self.commit_image(full, window, cx);
    }

    fn handle_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.cursor = Some(event.position);
        self.drag_start = Some(event.position);
        self.drag_current = Some(event.position);
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first_enter = self.cursor.is_none();
        self.cursor = Some(event.position);
        if first_enter && !window.is_window_active() {
            window.activate_window();
            self.focus_handle.focus(window, cx);
        }
        if self.drag_start.is_some() {
            self.drag_current = Some(event.position);
        }
        cx.notify();
    }

    fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag_start.take().is_some() {
            self.drag_current = None;
            cx.notify();
        }
    }

    fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(start) = self.drag_start.take() else {
            return;
        };
        self.drag_current = None;

        let vp = window.viewport_size();
        let vw = f32::from(vp.width);
        let vh = f32::from(vp.height);

        if let Some(crop_box) = crop_selection_pixels(
            self.captured.width(),
            self.captured.height(),
            vw,
            vh,
            f32::from(start.x),
            f32::from(start.y),
            f32::from(event.position.x),
            f32::from(event.position.y),
        ) {
            let cropped = image::imageops::crop_imm(
                &self.captured,
                crop_box.x,
                crop_box.y,
                crop_box.width,
                crop_box.height,
            )
            .to_image();
            self.commit_image(cropped, window, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "escape" => self.cancel(window, cx),
            "enter" | "return" => self.commit_full_screen(window, cx),
            _ => {}
        }
    }

    fn render_hud_kbd(label: &'static str) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(18.0))
            .px(px(5.0))
            .rounded(px(3.5))
            .bg(rgb(0x001e_1e1a))
            .border_1()
            .border_color(rgb(0x003a_3a33))
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(0x00cf_cbc0))
            .child(label)
    }

    fn render_hud_pill(&self, cx: &Context<Self>) -> impl IntoElement {
        let pal = Palette::for_mode(cx.global::<KakusuRuntime>().config.theme);
        let (w, h) = self.captured.dimensions();

        div()
            .absolute()
            // Clear the macOS menu bar & MacBook Pro camera notch (`~38px`).
            .top(px(48.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .px_4()
                    .py_2()
                    .rounded(px(9.0))
                    .bg(rgba(0x1616_14ee))
                    .border_1()
                    .border_color(rgb(0x003c_3c35))
                    .shadow(pal.stage_shadows())
                    .text_size(px(12.0))
                    .text_color(rgb(0x00f3_f1ec))
                    .child(
                        div()
                            .w(px(7.0))
                            .h(px(7.0))
                            .rounded_full()
                            .bg(rgb(0x00e5_482b)),
                    )
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Drag to capture region"),
                    )
                    .child(
                        div()
                            .text_color(rgb(0x0072_6e65))
                            .child(format!("· {w}×{h} ·")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(rgb(0x00a8_a499))
                            .child(Self::render_hud_kbd("⏎"))
                            .child("Full screen"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(rgb(0x00a8_a499))
                            .child(Self::render_hud_kbd("Esc"))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("capture-full-screen-btn")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.commit_full_screen(window, cx);
                            }))
                            .ml_1()
                            .px_2p5()
                            .py_1()
                            .rounded(px(5.0))
                            .bg(rgb(0x00e5_482b))
                            .hover(|s| s.bg(rgb(0x00f0_573a)))
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0x00fa_f9f5))
                            .child("Full screen"),
                    ),
            )
    }

    fn render_idle_crosshair(&self, vw: f32, vh: f32) -> Vec<AnyElement> {
        let mut layers = vec![
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x0c0c_0a42))
                .into_any_element(),
        ];
        if let Some(pos) = self.cursor {
            let cross_x = f32::from(pos.x).clamp(0.0, vw);
            let cross_y = f32::from(pos.y).clamp(0.0, vh);
            layers.push(
                div()
                    .absolute()
                    .left(px(cross_x))
                    .top_0()
                    .w(px(1.0))
                    .h(px(vh))
                    .bg(rgba(0xe548_2b99))
                    .into_any_element(),
            );
            layers.push(
                div()
                    .absolute()
                    .left_0()
                    .top(px(cross_y))
                    .w(px(vw))
                    .h(px(1.0))
                    .bg(rgba(0xe548_2b99))
                    .into_any_element(),
            );
        }
        layers
    }

    fn render_corner_brackets() -> Vec<AnyElement> {
        let ivory = rgb(0x00fa_f9f5);
        let corners = [(true, true), (true, false), (false, true), (false, false)];
        let mut marks = Vec::with_capacity(8);
        for (is_top, is_left) in corners {
            let mut h_bar = div().absolute().w(px(13.0)).h(px(2.5)).bg(ivory);
            let mut v_bar = div().absolute().w(px(2.5)).h(px(13.0)).bg(ivory);
            h_bar = if is_top {
                h_bar.top(px(-2.0))
            } else {
                h_bar.bottom(px(-2.0))
            };
            h_bar = if is_left {
                h_bar.left(px(-2.0))
            } else {
                h_bar.right(px(-2.0))
            };
            v_bar = if is_top {
                v_bar.top(px(-2.0))
            } else {
                v_bar.bottom(px(-2.0))
            };
            v_bar = if is_left {
                v_bar.left(px(-2.0))
            } else {
                v_bar.right(px(-2.0))
            };
            marks.push(h_bar.into_any_element());
            marks.push(v_bar.into_any_element());
        }
        marks
    }

    fn render_selection_layers(&self, vw: f32, vh: f32) -> Vec<AnyElement> {
        let Some((start, current)) = self.drag_start.zip(self.drag_current) else {
            return self.render_idle_crosshair(vw, vh);
        };

        let left = f32::from(start.x).min(f32::from(current.x)).clamp(0.0, vw);
        let right = f32::from(start.x).max(f32::from(current.x)).clamp(0.0, vw);
        let top = f32::from(start.y).min(f32::from(current.y)).clamp(0.0, vh);
        let bottom = f32::from(start.y).max(f32::from(current.y)).clamp(0.0, vh);
        let sel_w = (right - left).max(1.0);
        let sel_h = (bottom - top).max(1.0);

        let veil = rgba(0x0c0c_0a92);

        // Compute real output pixel dimensions for the live readout badge.
        let (img_w, img_h) = self.captured.dimensions();
        let px_w = ((sel_w / vw.max(1.0)) * img_w as f32).round() as u32;
        let px_h = ((sel_h / vh.max(1.0)) * img_h as f32).round() as u32;
        let badge_top = if bottom + 30.0 < vh {
            bottom + 8.0
        } else {
            (top - 28.0).max(8.0)
        };
        let badge_left = left.min((vw - 118.0).max(8.0));

        vec![
            // Top veil
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(vw))
                .h(px(top))
                .bg(veil)
                .into_any_element(),
            // Bottom veil
            div()
                .absolute()
                .left_0()
                .top(px(bottom))
                .w(px(vw))
                .h(px((vh - bottom).max(0.0)))
                .bg(veil)
                .into_any_element(),
            // Left veil
            div()
                .absolute()
                .left_0()
                .top(px(top))
                .w(px(left))
                .h(px(sel_h))
                .bg(veil)
                .into_any_element(),
            // Right veil
            div()
                .absolute()
                .left(px(right))
                .top(px(top))
                .w(px((vw - right).max(0.0)))
                .h(px(sel_h))
                .bg(veil)
                .into_any_element(),
            // Crisp vermilion selection frame with L-shaped ivory viewfinder corner brackets
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(sel_w))
                .h(px(sel_h))
                .border_2()
                .border_color(rgb(0x00e5_482b))
                .when(sel_w >= 28.0 && sel_h >= 28.0, |this| {
                    this.children(Self::render_corner_brackets())
                })
                .into_any_element(),
            // Live pixel dimension readout badge
            div()
                .absolute()
                .left(px(badge_left))
                .top(px(badge_top))
                .flex()
                .items_center()
                .gap_1p5()
                .px_2p5()
                .py_1()
                .rounded(px(5.0))
                .bg(rgba(0x1616_14f2))
                .border_1()
                .border_color(rgb(0x00e5_482b))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0x00f3_f1ec))
                .whitespace_nowrap()
                .child(format!("{px_w} × {px_h} px"))
                .when((img_w as f32 / vw.max(1.0)) > 1.05, |this| {
                    this.child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(gpui::FontWeight::NORMAL)
                            .text_color(rgb(0x00a8_a499))
                            .child("· HiDPI"),
                    )
                })
                .into_any_element(),
        ]
    }
}

impl Render for CaptureOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let vw = f32::from(vp.width).max(1.0);
        let vh = f32::from(vp.height).max(1.0);
        let layers = self.render_selection_layers(vw, vh);

        div()
            .id("capture-overlay-root")
            .track_focus(&self.focus_handle)
            .cursor_crosshair()
            .relative()
            .size_full()
            .bg(rgb(0x0011_1110))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.handle_mouse_down(event, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.cancel(window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.handle_mouse_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.handle_mouse_up(event, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cancel_drag(cx);
                }),
            )
            .when_some(self.render_image.as_ref().map(Arc::clone), |this, image| {
                this.child(img(image).w(px(vw)).h(px(vh)))
            })
            .children(layers)
            .when(self.drag_start.is_none(), |this| {
                this.child(self.render_hud_pill(cx))
            })
    }
}

/// Maps a logical drag rectangle inside the overlay viewport into exact clamped full-resolution
/// image pixel coordinates (`BBox`). Returns `None` for accidental clicks smaller than 8×8 pt.
#[allow(clippy::too_many_arguments)]
pub(crate) fn crop_selection_pixels(
    img_w: u32,
    img_h: u32,
    view_w: f32,
    view_h: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
) -> Option<BBox> {
    if img_w == 0 || img_h == 0 || view_w <= 1.0 || view_h <= 1.0 {
        return None;
    }

    let left = x1.min(x2).clamp(0.0, view_w);
    let right = x1.max(x2).clamp(0.0, view_w);
    let top = y1.min(y2).clamp(0.0, view_h);
    let bottom = y1.max(y2).clamp(0.0, view_h);

    if (right - left) < 8.0 || (bottom - top) < 8.0 {
        return None;
    }

    let sx = img_w as f32 / view_w;
    let sy = img_h as f32 / view_h;

    let ix = (left * sx).floor().clamp(0.0, img_w as f32) as u32;
    let iy = (top * sy).floor().clamp(0.0, img_h as f32) as u32;
    let ix2 = (right * sx).ceil().clamp(0.0, img_w as f32) as u32;
    let iy2 = (bottom * sy).ceil().clamp(0.0, img_h as f32) as u32;

    let iw = ix2.saturating_sub(ix);
    let ih = iy2.saturating_sub(iy);
    (iw >= 8 && ih >= 8).then_some(BBox::new(ix, iy, iw, ih))
}

#[cfg(test)]
mod tests {
    use kakusu_core::BBox;

    use super::crop_selection_pixels;

    #[test]
    fn crop_selection_maps_retina_2x_coordinates_accurately() {
        // 2880x1800 Retina capture displayed in 1440x900 logical overlay
        let rect = crop_selection_pixels(2880, 1800, 1440.0, 900.0, 100.0, 50.0, 400.0, 250.0)
            .expect("valid selection");
        assert_eq!(rect, BBox::new(200, 100, 600, 400));

        // Reversed drag direction yields identical BBox
        let rev = crop_selection_pixels(2880, 1800, 1440.0, 900.0, 400.0, 250.0, 100.0, 50.0)
            .expect("valid reversed selection");
        assert_eq!(rev, rect);

        // Tiny accidental click returns None
        assert_eq!(
            crop_selection_pixels(2880, 1800, 1440.0, 900.0, 100.0, 100.0, 104.0, 104.0),
            None
        );
    }
}
