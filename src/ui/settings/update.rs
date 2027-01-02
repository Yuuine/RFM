//! Settings → 关于与更新 update card UI.
//!
//! The background update controller/runtime lives in `crate::app::updates`.

use std::sync::atomic::Ordering;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::UpdateSettingsAction;
use crate::app::AppShell;
use crate::transfer::format_bytes;
use crate::ui::components::{BtnKind, btn, settings_icon_tile, spinner, surface_card, yang_btn};
use crate::ui::icons::UiIcon;
use crate::ui::shell::time::{format_local_minute, local_offset_secs};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;
use crate::update::{InstallMode, UpdateState};

impl AppShell {
    /// Settings → 关于与更新: software update card.
    pub(crate) fn render_settings_update_card(
        &self,
        view: &Entity<AppShell>,
        footer: AnyElement,
    ) -> Stateful<Div> {
        let portable = self.update_install_mode == InstallMode::Portable;
        let state = &self.update_state;

        let (headline, detail) = match state {
            UpdateState::Idle => ("更新".to_string(), "检查并安装新版本".to_string()),
            UpdateState::Checking => (
                "正在检查更新".to_string(),
                "正在连接 GitHub Releases…".to_string(),
            ),
            UpdateState::UpToDate => (
                "已是最新版本".to_string(),
                format!("当前版本 v{}", env!("CARGO_PKG_VERSION")),
            ),
            UpdateState::Available(manifest) => (
                format!("发现新版本 v{}", manifest.version),
                if portable {
                    "当前为绿色版，请前往 GitHub Releases 下载新版 RFM.exe".to_string()
                } else {
                    format!(
                        "安装包大小 {}",
                        format_bytes(manifest.assets.installer.size)
                    )
                },
            ),
            UpdateState::Downloading {
                manifest,
                received,
                total,
            } => {
                let percent = if *total == 0 {
                    0
                } else {
                    ((*received).min(*total) as f64 / *total as f64 * 100.0).floor() as u8
                };
                (
                    format!("正在下载 v{}", manifest.version),
                    format!(
                        "{} / {}（{percent}%）",
                        format_bytes(*received),
                        format_bytes(*total)
                    ),
                )
            }
            UpdateState::Verifying(manifest) => (
                format!("正在校验 v{}", manifest.version),
                "正在校验安装包完整性…".to_string(),
            ),
            UpdateState::Ready { manifest, .. } => (
                format!("v{} 已准备就绪", manifest.version),
                if portable {
                    "当前为绿色版，请前往 GitHub Releases 下载新版 RFM.exe".to_string()
                } else {
                    "安装程序已下载并校验通过".to_string()
                },
            ),
            UpdateState::Error { message, .. } => ("更新失败".to_string(), message.clone()),
        };

        let action: AnyElement = match state {
            UpdateState::Checking => h_flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("settings-update-spinner", 16., rgb(PRIMARY)))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("检查中…"),
                )
                .into_any_element(),
            UpdateState::Verifying(_) => h_flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("settings-update-spinner", 16., rgb(PRIMARY)))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("校验中…"),
                )
                .into_any_element(),
            UpdateState::Available(_) => {
                let view_details = view.clone();
                let focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::Details)
                    .clone();
                let focus_click = focus.clone();
                btn("update-details", "查看更新", BtnKind::Primary, 32., 16.)
                    .track_focus(&focus)
                    .tab_stop(true)
                    .focus_visible(|s| s.bg(rgb(PRIMARY_HOVER)))
                    .on_click(move |_, window, cx| {
                        window.focus(&focus_click, cx);
                        view_details.update(cx, |this, cx| this.open_update_dialog(cx));
                    })
                    .into_any_element()
            }
            UpdateState::Downloading { .. } => {
                if self.update_cancel.load(Ordering::Relaxed) {
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(spinner("settings-update-spinner", 16., rgb(PRIMARY)))
                        .child(
                            div()
                                .text_size(font_px(13.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child("正在取消…"),
                        )
                        .into_any_element()
                } else {
                    let view_cancel = view.clone();
                    let focus = self
                        .settings_focus
                        .update(UpdateSettingsAction::Cancel)
                        .clone();
                    let focus_click = focus.clone();
                    yang_btn("update-cancel", "取消", 32., 16.)
                        .track_focus(&focus)
                        .tab_stop(true)
                        .focus_visible(|s| s.bg(rgb(0xF2F7FC)).border_color(rgb(PRIMARY_BORDER)))
                        .on_click(move |_, window, cx| {
                            window.focus(&focus_click, cx);
                            view_cancel.update(cx, |this, cx| this.cancel_update_download(cx));
                        })
                        .into_any_element()
                }
            }
            UpdateState::Ready { .. } if portable => {
                let view_open = view.clone();
                let focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::OpenReleases)
                    .clone();
                let focus_click = focus.clone();
                btn(
                    "update-open-releases",
                    "前往下载",
                    BtnKind::Primary,
                    32.,
                    16.,
                )
                .track_focus(&focus)
                .tab_stop(true)
                .focus_visible(|s| s.bg(rgb(PRIMARY_HOVER)))
                .on_click(move |_, window, cx| {
                    window.focus(&focus_click, cx);
                    view_open.update(cx, |this, cx| this.open_release_page(cx));
                })
                .into_any_element()
            }
            UpdateState::Ready { .. } => {
                let view_install = view.clone();
                let focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::Install)
                    .clone();
                let focus_click = focus.clone();
                btn("update-install", "安装并重启", BtnKind::Primary, 32., 16.)
                    .track_focus(&focus)
                    .tab_stop(true)
                    .focus_visible(|s| s.bg(rgb(PRIMARY_HOVER)))
                    .on_click(move |_, window, cx| {
                        window.focus(&focus_click, cx);
                        view_install.update(cx, |this, cx| this.request_install_update(cx));
                    })
                    .into_any_element()
            }
            UpdateState::Error {
                manifest: Some(_), ..
            } => {
                let view_retry = view.clone();
                let view_check = view.clone();
                let retry_focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::RetryDownload)
                    .clone();
                let retry_focus_click = retry_focus.clone();
                let check_focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::Check)
                    .clone();
                let check_focus_click = check_focus.clone();
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        btn(
                            "update-retry-download",
                            "重试下载",
                            BtnKind::Primary,
                            32.,
                            16.,
                        )
                        .track_focus(&retry_focus)
                        .tab_stop(true)
                        .focus_visible(|s| s.bg(rgb(PRIMARY_HOVER)))
                        .on_click(move |_, window, cx| {
                            window.focus(&retry_focus_click, cx);
                            view_retry.update(cx, |this, cx| this.start_update_download(cx));
                        }),
                    )
                    .child(
                        yang_btn("update-check", "检查更新", 32., 16.)
                            .track_focus(&check_focus)
                            .tab_stop(true)
                            .focus_visible(|s| {
                                s.bg(rgb(0xF2F7FC)).border_color(rgb(PRIMARY_BORDER))
                            })
                            .on_click(move |_, window, cx| {
                                window.focus(&check_focus_click, cx);
                                view_check.update(cx, |this, cx| this.start_update_check(cx));
                            }),
                    )
                    .into_any_element()
            }
            _ => {
                let view_check = view.clone();
                let focus = self
                    .settings_focus
                    .update(UpdateSettingsAction::Check)
                    .clone();
                let focus_click = focus.clone();
                yang_btn("update-check", "检查更新", 32., 16.)
                    .track_focus(&focus)
                    .tab_stop(true)
                    .focus_visible(|s| s.bg(rgb(0xF2F7FC)).border_color(rgb(PRIMARY_BORDER)))
                    .on_click(move |_, window, cx| {
                        window.focus(&focus_click, cx);
                        view_check.update(cx, |this, cx| this.start_update_check(cx));
                    })
                    .into_any_element()
            }
        };

        let mut card = surface_card("settings-card-update").child(
            h_flex()
                .w_full()
                .min_h(px(72.))
                .py(px(14.))
                .px(px(20.))
                .items_center()
                .child(settings_icon_tile(UiIcon::Download))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .ml(px(14.))
                        .mr(px(14.))
                        .child(
                            div()
                                .text_size(font_px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(font_px(20.))
                                .text_color(rgb(TEXT))
                                .child(headline),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(font_px(13.))
                                .line_height(font_px(18.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(detail),
                        ),
                )
                .child(action),
        );

        let show_progress = matches!(state, UpdateState::Downloading { .. });
        let show_ready_hint = matches!(state, UpdateState::Ready { .. }) && !portable;
        if show_progress || show_ready_hint {
            card = card.child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)));
            let mut body = v_flex().w_full().px(px(20.)).py(px(16.)).gap(px(10.));
            if let UpdateState::Downloading {
                received, total, ..
            } = state
            {
                let fraction = if *total == 0 {
                    0.0
                } else {
                    (*received).min(*total) as f32 / *total as f32
                };
                body = body.child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded(px(3.))
                        .bg(rgb(PRIMARY_SOFT))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded(px(3.))
                                .bg(rgb(PRIMARY))
                                .w(relative(fraction)),
                        ),
                );
            }
            if show_ready_hint {
                body = body.child(
                    div()
                        .text_size(font_px(12.5))
                        .line_height(font_px(18.))
                        .text_color(rgb(TEXT_MUTED))
                        .child(
                            "点击「安装并重启」后当前程序将退出，安装完成后会自动重新启动 RFM。",
                        ),
                );
            }
            card = card.child(body);
        }
        let last_success = self
            .settings
            .settings()
            .update_schedule
            .last_success_at
            .map(|secs| format_local_minute(secs.min(i64::MAX as u64) as i64, local_offset_secs()))
            .unwrap_or_else(|| "尚未检查".to_string());
        let mut schedule_row = h_flex()
            .w_full()
            .min_h(px(52.))
            .py(px(10.))
            .px(px(20.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(13.))
                    .line_height(font_px(18.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("上次成功检查：{last_success}")),
            );
        if matches!(state, UpdateState::Available(_)) {
            let view_check = view.clone();
            let focus = self
                .settings_focus
                .update(UpdateSettingsAction::ManualCheck)
                .clone();
            let focus_click = focus.clone();
            schedule_row = schedule_row.child(
                yang_btn("update-manual-check", "检查更新", 30., 12.)
                    .flex_shrink_0()
                    .track_focus(&focus)
                    .tab_stop(true)
                    .focus_visible(|s| s.bg(rgb(0xF2F7FC)).border_color(rgb(PRIMARY_BORDER)))
                    .on_click(move |_, window, cx| {
                        window.focus(&focus_click, cx);
                        view_check.update(cx, |this, cx| this.start_update_check(cx));
                    }),
            );
        }
        card.child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(schedule_row)
            .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(footer)
    }
}
