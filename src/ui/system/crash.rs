//! Full-window crash error page (M4-5, US-605 AC2/AC3, design 14).
//!
//! Rendered by the crash guard process after a non-zero exit of the main
//! process, and by the `crash-error` automation scenario inside the main
//! window (same view, no real crash). Shows the error type, occurrence time
//! and log file path, with four actions: 打开日志文件夹 / 复制错误信息 /
//! 退出程序 / 重新启动.

use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use super::recovery::abbreviate_path;
use crate::crash_guard::{CrashReport, open_log_directory, restart_main_process};
use crate::theme::APP_NAME;
use crate::ui::components::{BtnKind, btn};
use crate::ui::icons::{IconSlot, UiIcon, app_logo, icon as render_icon};
use crate::ui::shell::notifications::{ToastKind, ToastQueue};
use crate::ui::shell::time::{format_local_datetime, local_offset_secs};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

const TOP_BAR_HEIGHT: f32 = 56.0;
const CARD_WIDTH: f32 = 600.0;

/// Full-window error page view.
pub struct CrashView {
    report: CrashReport,
    toasts: ToastQueue,
}

impl CrashView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, report: CrashReport) -> Self {
        if let Some(ms) = report.exit_after_ms {
            cx.spawn_in(window, async move |_this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = cx.update(|_window, cx| cx.quit());
            })
            .detach();
        }
        // Toast expiry loop (copy feedback); cheap and stops with the view.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this
                    .update_in(cx, |this, _window, cx| {
                        if this.toasts.expire(Instant::now()) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            report,
            toasts: ToastQueue::new(),
        }
    }

    fn occurred_at_text(&self) -> String {
        format_local_datetime(self.report.occurred_at, local_offset_secs())
    }

    fn log_path_text(&self) -> String {
        let appdata = std::env::var("APPDATA").ok();
        let local = std::env::var("LOCALAPPDATA").ok();
        let profile = std::env::var("USERPROFILE").ok();
        abbreviate_path(
            &self.report.log_path.display().to_string(),
            appdata.as_deref(),
            local.as_deref(),
            profile.as_deref(),
        )
    }

    /// Text copied by 「复制错误信息」: error type, time and log path.
    pub fn copy_text(&self) -> String {
        format!(
            "错误类型：{}\n发生时间：{}\n日志文件：{}",
            self.report.error_type,
            self.occurred_at_text(),
            self.report.log_path.display()
        )
    }

    fn open_logs(&mut self, _cx: &mut Context<Self>) {
        open_log_directory(&self.report.log_path);
    }

    fn copy_info(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.copy_text()));
        self.toasts
            .push(ToastKind::Success, "已复制错误信息", Instant::now());
        cx.notify();
    }

    fn quit(&mut self, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        match restart_main_process(&self.report.restart_args) {
            Ok(()) => cx.quit(),
            Err(message) => {
                self.toasts.push(ToastKind::Error, message, Instant::now());
                cx.notify();
            }
        }
    }
}

fn toast_layer(toasts: &ToastQueue) -> AnyElement {
    if toasts.is_empty() {
        return div().into_any_element();
    }
    let items = toasts.items().iter().map(|toast| {
        let (icon, color) = match toast.kind {
            ToastKind::Success => (UiIcon::Success, SUCCESS),
            ToastKind::Info => (UiIcon::Info, PRIMARY),
            ToastKind::Warning => (UiIcon::Warning, WARNING),
            ToastKind::Error => (UiIcon::Error, DANGER),
        };
        h_flex()
            .id(format!("crash-toast-{}", toast.id))
            .min_h(px(44.))
            .py(px(8.))
            .px(px(16.))
            .gap(px(10.))
            .items_center()
            .rounded(px(12.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(DIVIDER))
            .shadow_md()
            .occlude()
            .child(render_icon(icon, IconSlot::Navigation).text_color(rgb(color)))
            .child(
                div()
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT))
                    .child(toast.message.clone()),
            )
            .into_any_element()
    });
    div()
        .absolute()
        .bottom(px(24.))
        .left_0()
        .right_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .children(items)
        .into_any_element()
}

impl Render for CrashView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let corner_radii = gpui_kit::component::window_corner_radii(window, cx);

        let top_bar = h_flex()
            .id("crash-top-bar")
            .h(px(TOP_BAR_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .bg(rgb(BAR_BG))
            .border_b_1()
            .border_color(rgb(BAR_BG))
            .rounded_tl(corner_radii.top_left)
            .rounded_tr(corner_radii.top_right)
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            })
            .child(app_logo(28.))
            .child(
                div()
                    .text_size(font_px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(APP_NAME),
            );

        let header = h_flex()
            .items_center()
            .gap(px(14.))
            .child(
                h_flex()
                    .size(px(44.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(DANGER_BG))
                    .child(
                        render_icon(UiIcon::Warning, IconSlot::Custom(22.)).text_color(rgb(DANGER)),
                    ),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(font_px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("程序遇到意外错误"),
                    )
                    .child(
                        div()
                            .text_size(font_px(13.))
                            .line_height(font_px(19.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("很抱歉，程序需要重新启动。进行中的传输已停止，需要重新发起。"),
                    ),
            );

        let row = |label: &'static str, value: String, is_mono: bool| {
            h_flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .w(px(64.))
                        .flex_shrink_0()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(label),
                )
                .child({
                    let value = div()
                        .min_w_0()
                        .flex_1()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .truncate()
                        .child(value);
                    if is_mono {
                        value.font_family(mono.clone())
                    } else {
                        value
                    }
                })
        };

        let info_card = v_flex()
            .w_full()
            .mt(px(20.))
            .px(px(16.))
            .py(px(14.))
            .gap(px(8.))
            .rounded(px(12.))
            .bg(rgb(SECONDARY_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .child(row("错误类型", self.report.error_type.clone(), false))
            .child(row("发生时间", self.occurred_at_text(), false))
            .child(row("日志文件", self.log_path_text(), true));

        let hint = div()
            .mt(px(14.))
            .text_size(font_px(12.))
            .line_height(font_px(18.))
            .text_color(rgb(TEXT_SECONDARY))
            .child("已保存的连接配置和设置不受影响；传输任务不会自动恢复。");

        let view_open = view.clone();
        let open_logs = btn(
            "crash-open-logs",
            "打开日志文件夹",
            BtnKind::Secondary,
            36.,
            16.,
        )
        .on_click(move |_, _window, cx| {
            view_open.update(cx, |this, cx| this.open_logs(cx));
        });
        let view_copy = view.clone();
        let copy = btn("crash-copy", "复制错误信息", BtnKind::Secondary, 36., 16.).on_click(
            move |_, _window, cx| {
                view_copy.update(cx, |this, cx| this.copy_info(cx));
            },
        );
        let view_quit = view.clone();
        let quit = btn("crash-quit", "退出程序", BtnKind::Secondary, 36., 16.).on_click(
            move |_, _window, cx| {
                view_quit.update(cx, |this, cx| this.quit(cx));
            },
        );
        let view_restart = view.clone();
        let restart = btn("crash-restart", "重新启动", BtnKind::Primary, 36., 16.).on_click(
            move |_, _window, cx| {
                view_restart.update(cx, |this, cx| this.restart(cx));
            },
        );

        let footer = h_flex()
            .items_center()
            .justify_between()
            .w_full()
            .mt(px(16.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(open_logs)
                    .child(copy),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(quit)
                    .child(restart),
            );

        let card = v_flex()
            .w(px(CARD_WIDTH))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(20.))
            .child(header)
            .child(info_card)
            .child(hint)
            .child(div().w_full().h(px(1.)).mt(px(16.)).bg(rgb(DIVIDER)))
            .child(footer);

        let toasts = toast_layer(&self.toasts);

        v_flex()
            .id("crash-root")
            .relative()
            .size_full()
            .bg(rgb(BAR_BG))
            .rounded_tl(corner_radii.top_left)
            .rounded_tr(corner_radii.top_right)
            .rounded_bl(corner_radii.bottom_left)
            .rounded_br(corner_radii.bottom_right)
            .text_color(rgb(TEXT))
            .child(top_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .child(toasts)
    }
}

#[cfg(test)]
mod tests {
    use super::CrashView;
    use crate::crash_guard::CrashReport;
    use crate::ui::shell::notifications::ToastQueue;
    use std::path::PathBuf;

    #[test]
    fn copy_text_contains_type_time_and_log_path() {
        let report = CrashReport {
            error_type: "意外错误（UNEXPECTED_ERROR）".to_string(),
            occurred_at: 1_700_000_000,
            log_path: PathBuf::from(r"C:\logs\app.log"),
            restart_args: Vec::new(),
            exit_after_ms: None,
        };
        let view = CrashView {
            report,
            toasts: ToastQueue::new(),
        };
        let text = view.copy_text();
        assert!(
            text.contains("错误类型：意外错误（UNEXPECTED_ERROR）"),
            "{text}"
        );
        assert!(text.contains("发生时间："), "{text}");
        assert!(text.contains(r"日志文件：C:\logs\app.log"), "{text}");
        assert_eq!(text.lines().count(), 3, "{text}");
    }
}
