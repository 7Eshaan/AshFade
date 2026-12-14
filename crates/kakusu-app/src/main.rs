//! **Kakusu** (隠す) desktop application powered by GPUI 0.3.

mod theme;

use gpui::{
    App, Bounds, Context, FocusHandle, KeyBinding, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, div, prelude::*, px, size,
};
use gpui_platform::application;
use kakusu_core::SecretKind;

use crate::theme::Theme;

#[allow(missing_docs)]
mod app_actions {
    use super::actions;
    actions!(kakusu, [Quit]);
}

use app_actions::Quit;

struct KakusuShell {
    focus_handle: FocusHandle,
}

impl KakusuShell {
    const fn new(focus_handle: FocusHandle) -> Self {
        Self { focus_handle }
    }

    const fn paste_shortcut_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘V"
        } else {
            "Ctrl+V"
        }
    }

    const fn quit_shortcut_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌘Q"
        } else {
            "Ctrl+Q"
        }
    }

    fn render_header() -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_4()
            .border_b_1()
            .border_color(Theme::border_subtle())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("隠す  Kakusu"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(Theme::bg_elevated())
                            .border_1()
                            .border_color(Theme::border_subtle())
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .child(format!("v{} · M0", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(Theme::offline_badge_bg())
                    .border_1()
                    .border_color(Theme::offline_badge_border())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(Theme::offline_badge_text())
                    .child("● 100% OFFLINE · 0 NETWORK CRATES"),
            )
    }

    fn render_empty_state() -> impl IntoElement {
        let sample_chips = [
            SecretKind::ApiKey,
            SecretKind::Token,
            SecretKind::Email,
            SecretKind::NetworkAddress,
            SecretKind::EnvSecret,
        ];

        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p_8()
            .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .w(px(560.0))
                .h(px(300.0))
                .rounded_xl()
                .bg(Theme::bg_surface())
                .border_2()
                .border_dashed()
                .border_color(Theme::border_dashed())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Press")
                        .child(
                            div()
                                .px_2p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(Theme::bg_elevated())
                                .border_1()
                                .border_color(Theme::accent())
                                .text_color(Theme::accent())
                                .child(Self::paste_shortcut_label()),
                        )
                        .child("to paste a screenshot"),
                )
                .child(div().text_sm().text_color(Theme::text_secondary()).child(
                    "Secrets are detected locally and irreversibly destroyed before copying back.",
                ))
                .child(div().flex().items_center().gap_2().pt_2().children(
                    sample_chips.into_iter().map(|kind| {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(Theme::bg_elevated())
                            .border_1()
                            .border_color(Theme::border_subtle())
                            .text_xs()
                            .text_color(Theme::text_muted())
                            .child(kind.chip_label())
                    }),
                )),
        )
    }

    fn render_footer() -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(Theme::border_subtle())
            .bg(Theme::bg_surface())
            .text_xs()
            .text_color(Theme::text_muted())
            .child("GPUI 0.3.0 · Rust 2024 · Ready for M1 OCR pipeline")
            .child(format!(
                "Press Esc or {} to quit",
                Self::quit_shortcut_label()
            ))
    }
}

impl Render for KakusuShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .on_action(cx.listener(|_, _: &Quit, _, cx| {
                cx.quit();
            }))
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_canvas())
            .text_color(Theme::text_primary())
            .child(Self::render_header())
            .child(Self::render_empty_state())
            .child(Self::render_footer())
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Kakusu");

    application().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("escape", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(920.0), px(600.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Kakusu — 隠す".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    KakusuShell::new(focus_handle)
                })
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
