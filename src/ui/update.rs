//! In-app update controller and Settings → 关于与更新 UI.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Instant;

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::logging::{LogLevel, raw_event};
use crate::transfer::format_bytes;
use crate::ui::font_scale::font_px;
use crate::ui::palette::*;
use crate::ui::settings::settings_icon_tile;
use crate::ui::state::ToastKind;
use crate::ui::widgets::*;
use crate::update::download;
use crate::update::manifest::{MANIFEST_MAX_BYTES, MANIFEST_URL};
use crate::update::{InstallMode, UpdateError, UpdateEvent, UpdateManifest, UpdateState};

impl AppShell {
    /// Starts a background manifest check. Ignored while another update
    /// operation is running.
    pub(crate) fn start_update_check(&mut self, cx: &mut Context<Self>) {
        if self.update_state.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        self.update_install_confirm = None;
        self.update_state = UpdateState::Checking;
        let fetcher = self.update_fetcher.clone();
        let spawned = std::thread::Builder::new()
            .name("rfm-update-check".to_string())
            .spawn(move || {
                let result = fetcher
                    .fetch_manifest(MANIFEST_URL, MANIFEST_MAX_BYTES, &cancel)
                    .and_then(|bytes| UpdateManifest::parse(&bytes));
                let _ = tx.send(UpdateEvent::Checked(result));
            });
        if let Err(error) = spawned {
            self.update_rx = None;
            self.update_state = UpdateState::Error {
                message: format!("无法启动更新检查：{error}"),
                manifest: None,
            };
            self.log_event(
                LogLevel::Warn,
                "update",
                raw_event("update_failed", &[("stage", "check"), ("kind", "spawn")]),
            );
        } else {
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event(
                    "update_check",
                    &[("action", "start"), ("version", env!("CARGO_PKG_VERSION"))],
                ),
            );
        }
        cx.notify();
    }

    /// Starts downloading the installer for the available update.
    pub(crate) fn start_update_download(&mut self, cx: &mut Context<Self>) {
        let manifest = match &self.update_state {
            UpdateState::Available(manifest) => manifest.clone(),
            UpdateState::Error {
                manifest: Some(manifest),
                ..
            } => manifest.clone(),
            _ => return,
        };
        if self.update_install_mode == InstallMode::Portable {
            self.open_release_page(cx);
            return;
        }
        let asset = manifest.assets.installer.clone();
        let version = manifest.version.clone();
        let version_log = version.clone();
        let root = download::updates_root_dir();
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        self.update_state = UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 0,
            total: asset.size,
        };
        let fetcher = self.update_fetcher.clone();
        let spawned = std::thread::Builder::new()
            .name("rfm-update-download".to_string())
            .spawn(move || {
                let progress_tx = tx.clone();
                let result = (|| -> Result<std::path::PathBuf, UpdateError> {
                    let downloaded = download::download_part(
                        fetcher.as_ref(),
                        &asset,
                        &version,
                        &root,
                        &cancel,
                        &mut |received, total| {
                            let _ =
                                progress_tx.send(UpdateEvent::DownloadProgress { received, total });
                        },
                    )?;
                    let _ = tx.send(UpdateEvent::DownloadVerifying);
                    download::verify_and_finalize(downloaded, &asset)
                })();
                let _ = tx.send(UpdateEvent::DownloadFinished(result));
            });
        if let Err(error) = spawned {
            self.update_rx = None;
            self.update_state = UpdateState::Error {
                message: format!("无法启动更新下载：{error}"),
                manifest: Some(manifest),
            };
            self.log_event(
                LogLevel::Warn,
                "update",
                raw_event("update_failed", &[("stage", "download"), ("kind", "spawn")]),
            );
        } else {
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event(
                    "update_download",
                    &[("action", "start"), ("version", &version_log)],
                ),
            );
        }
        cx.notify();
    }

    /// Requests cancellation of an in-flight download. The state returns to
    /// `Available` when the worker finishes cleaning up its `.part` file.
    pub(crate) fn cancel_update_download(&mut self, cx: &mut Context<Self>) {
        if matches!(self.update_state, UpdateState::Downloading { .. }) {
            self.update_cancel.store(true, Ordering::SeqCst);
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event("update_cancel", &[("stage", "download")]),
            );
            cx.notify();
        }
    }

    /// Opens the GitHub Releases page in the default browser.
    pub(crate) fn open_release_page(&mut self, cx: &mut Context<Self>) {
        cx.open_url(crate::update::RELEASES_PAGE_URL);
        self.log_event(
            LogLevel::Info,
            "update",
            raw_event("update_open_releases", &[]),
        );
    }

    /// Drains update worker events (called from the 25 ms poll loop).
    pub(crate) fn poll_update(&mut self, cx: &mut Context<Self>) -> bool {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.update_rx {
            loop {
                match rx.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            // Keep receiving any remaining events first: they were drained
            // above, so the channel can be dropped now.
            self.update_rx = None;
        }
        let mut changed = false;
        for event in events {
            changed |= self.handle_update_event(event);
        }
        if changed {
            cx.notify();
        }
        changed
    }

    fn handle_update_event(&mut self, event: UpdateEvent) -> bool {
        match event {
            UpdateEvent::Checked(Ok(manifest)) => {
                if !matches!(self.update_state, UpdateState::Checking) {
                    return false;
                }
                match manifest.is_newer_than(env!("CARGO_PKG_VERSION")) {
                    Ok(true) => {
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event(
                                "update_check",
                                &[("result", "available"), ("version", &manifest.version)],
                            ),
                        );
                        self.update_state = UpdateState::Available(manifest);
                        true
                    }
                    Ok(false) => {
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event("update_check", &[("result", "up_to_date")]),
                        );
                        self.update_state = UpdateState::UpToDate;
                        true
                    }
                    Err(error) => {
                        self.log_event(
                            LogLevel::Warn,
                            "update",
                            raw_event(
                                "update_failed",
                                &[("stage", "check"), ("kind", error.kind.key())],
                            ),
                        );
                        self.update_state = UpdateState::Error {
                            message: error.message,
                            manifest: None,
                        };
                        true
                    }
                }
            }
            UpdateEvent::Checked(Err(error)) => {
                if !matches!(self.update_state, UpdateState::Checking) {
                    return false;
                }
                self.log_event(
                    LogLevel::Warn,
                    "update",
                    raw_event(
                        "update_failed",
                        &[("stage", "check"), ("kind", error.kind.key())],
                    ),
                );
                self.update_state = UpdateState::Error {
                    message: error.message,
                    manifest: None,
                };
                true
            }
            UpdateEvent::DownloadProgress { received, total } => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. } => manifest.clone(),
                    _ => return false,
                };
                self.update_state = UpdateState::Downloading {
                    manifest,
                    received,
                    total,
                };
                true
            }
            UpdateEvent::DownloadVerifying => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. } => manifest.clone(),
                    _ => return false,
                };
                self.update_state = UpdateState::Verifying(manifest);
                true
            }
            UpdateEvent::DownloadFinished(result) => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. }
                    | UpdateState::Verifying(manifest) => manifest.clone(),
                    _ => return false,
                };
                match result {
                    Ok(installer_path) => {
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event(
                                "update_download",
                                &[("result", "verified"), ("version", &manifest.version)],
                            ),
                        );
                        self.toasts.push(
                            ToastKind::Success,
                            format!("v{} 更新包已下载并校验通过", manifest.version),
                            Instant::now(),
                        );
                        self.update_state = UpdateState::Ready {
                            manifest,
                            installer_path,
                        };
                    }
                    Err(error) if error.kind == crate::update::UpdateErrorKind::Canceled => {
                        self.update_state = UpdateState::Available(manifest);
                    }
                    Err(error) => {
                        self.log_event(
                            LogLevel::Warn,
                            "update",
                            raw_event(
                                "update_failed",
                                &[("stage", "download"), ("kind", error.kind.key())],
                            ),
                        );
                        self.update_state = UpdateState::Error {
                            message: error.message,
                            manifest: Some(manifest),
                        };
                    }
                }
                true
            }
        }
    }

    fn active_transfer_count(&self) -> usize {
        let count = |tasks: &[crate::transfer::TransferTask]| {
            tasks
                .iter()
                .filter(|task| !task.status.is_finished())
                .count()
        };
        let mut total = count(&self.active.transfer_snapshot.tasks);
        for entry in &self.tabs {
            if let Some(slot) = &entry.slot {
                total += count(&slot.transfer_snapshot.tasks);
            }
        }
        total
    }

    /// Install button handler: asks for confirmation when transfers are
    /// running, otherwise launches the installer and exits.
    pub(crate) fn request_install_update(&mut self, cx: &mut Context<Self>) {
        let ready = matches!(self.update_state, UpdateState::Ready { .. });
        if !ready {
            return;
        }
        if self.update_install_mode == InstallMode::Portable {
            self.open_release_page(cx);
            return;
        }
        let active = self.active_transfer_count();
        if active > 0 {
            self.update_install_confirm = Some(active);
            cx.notify();
            return;
        }
        self.begin_update_install(cx);
    }

    /// Confirms installing even though transfers are running.
    pub(crate) fn confirm_update_install(&mut self, cx: &mut Context<Self>) {
        self.update_install_confirm = None;
        self.begin_update_install(cx);
    }

    /// Cancels the active-transfer confirmation dialog.
    pub(crate) fn cancel_update_install_confirm(&mut self, cx: &mut Context<Self>) {
        self.update_install_confirm = None;
        cx.notify();
    }

    fn begin_update_install(&mut self, cx: &mut Context<Self>) {
        let (path, version, notes, published_at) = match &self.update_state {
            UpdateState::Ready {
                manifest,
                installer_path,
            } => (
                installer_path.clone(),
                manifest.version.clone(),
                manifest.notes.clone(),
                manifest.published_at.clone(),
            ),
            _ => return,
        };
        self.update_install_confirm = None;
        match crate::update::install::launch_installer(&path) {
            Ok(()) => {
                // Cache the manifest notes so the new version can show the
                // 新功能 page once on its first start.
                let _ = self.settings.update(|settings| {
                    settings.pending_whats_new = Some(crate::config::WhatsNewEntry {
                        version: version.clone(),
                        published_at,
                        notes,
                    });
                });
                self.log_event(
                    LogLevel::Info,
                    "update",
                    raw_event("update_install", &[("version", &version)]),
                );
                self.disconnect_all();
                cx.quit();
            }
            Err(error) => {
                self.log_event(
                    LogLevel::Warn,
                    "update",
                    raw_event(
                        "update_failed",
                        &[("stage", "install"), ("kind", error.kind.key())],
                    ),
                );
                self.toasts
                    .push(ToastKind::Error, error.message, Instant::now());
                cx.notify();
            }
        }
    }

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
                .child(spinning_icon(
                    "settings-update-spinner",
                    Icon::new(IconName::LoaderCircle)
                        .size(px(16.))
                        .text_color(rgb(PRIMARY)),
                ))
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
                .child(spinning_icon(
                    "settings-update-spinner",
                    Icon::new(IconName::LoaderCircle)
                        .size(px(16.))
                        .text_color(rgb(PRIMARY)),
                ))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("校验中…"),
                )
                .into_any_element(),
            UpdateState::Available(_) if portable => {
                let view_open = view.clone();
                btn(
                    "update-open-releases",
                    "前往下载",
                    BtnKind::Primary,
                    32.,
                    16.,
                )
                .on_click(move |_, _window, cx| {
                    view_open.update(cx, |this, cx| this.open_release_page(cx));
                })
                .into_any_element()
            }
            UpdateState::Available(_) => {
                let view_download = view.clone();
                btn("update-download", "下载更新", BtnKind::Primary, 32., 16.)
                    .on_click(move |_, _window, cx| {
                        view_download.update(cx, |this, cx| this.start_update_download(cx));
                    })
                    .into_any_element()
            }
            UpdateState::Downloading { .. } => {
                if self.update_cancel.load(Ordering::Relaxed) {
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(spinning_icon(
                            "settings-update-spinner",
                            Icon::new(IconName::LoaderCircle)
                                .size(px(16.))
                                .text_color(rgb(PRIMARY)),
                        ))
                        .child(
                            div()
                                .text_size(font_px(13.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child("正在取消…"),
                        )
                        .into_any_element()
                } else {
                    let view_cancel = view.clone();
                    yang_btn("update-cancel", "取消", 32., 16.)
                        .on_click(move |_, _window, cx| {
                            view_cancel.update(cx, |this, cx| this.cancel_update_download(cx));
                        })
                        .into_any_element()
                }
            }
            UpdateState::Ready { .. } if portable => {
                let view_open = view.clone();
                btn(
                    "update-open-releases",
                    "前往下载",
                    BtnKind::Primary,
                    32.,
                    16.,
                )
                .on_click(move |_, _window, cx| {
                    view_open.update(cx, |this, cx| this.open_release_page(cx));
                })
                .into_any_element()
            }
            UpdateState::Ready { .. } => {
                let view_install = view.clone();
                btn("update-install", "安装并重启", BtnKind::Primary, 32., 16.)
                    .on_click(move |_, _window, cx| {
                        view_install.update(cx, |this, cx| this.request_install_update(cx));
                    })
                    .into_any_element()
            }
            UpdateState::Error {
                manifest: Some(_), ..
            } => {
                let view_retry = view.clone();
                let view_check = view.clone();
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
                        .on_click(move |_, _window, cx| {
                            view_retry.update(cx, |this, cx| this.start_update_download(cx));
                        }),
                    )
                    .child(yang_btn("update-check", "检查更新", 32., 16.).on_click(
                        move |_, _window, cx| {
                            view_check.update(cx, |this, cx| this.start_update_check(cx));
                        },
                    ))
                    .into_any_element()
            }
            _ => {
                let view_check = view.clone();
                yang_btn("update-check", "检查更新", 32., 16.)
                    .on_click(move |_, _window, cx| {
                        view_check.update(cx, |this, cx| this.start_update_check(cx));
                    })
                    .into_any_element()
            }
        };

        let mut card = v_flex()
            .id("settings-card-update")
            .w_full()
            .rounded(px(14.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(72.))
                    .py(px(14.))
                    .px(px(20.))
                    .items_center()
                    .child(settings_icon_tile(ExtraIcon::Download))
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
        card.child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(footer)
    }

    /// Confirmation modal shown when installing with unfinished transfers.
    pub(crate) fn render_update_confirm(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = self.update_install_confirm?;
        let view = cx.entity();
        let view_cancel = view.clone();
        let cancel = btn(
            "update-install-cancel",
            "取消",
            BtnKind::Secondary,
            36.,
            28.,
        )
        .w(px(84.))
        .on_click(move |_, _window, cx| {
            view_cancel.update(cx, |this, cx| this.cancel_update_install_confirm(cx));
        });
        let view_confirm = view.clone();
        let confirm = btn(
            "update-install-confirm",
            "安装并重启",
            BtnKind::Primary,
            36.,
            24.,
        )
        .on_click(move |_, _window, cx| {
            view_confirm.update(cx, |this, cx| this.confirm_update_install(cx));
        });

        let header = h_flex()
            .items_center()
            .gap(px(8.))
            .pt(px(20.))
            .px(px(24.))
            .h(px(44.))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(18.))
                    .text_color(rgb(WARNING)),
            )
            .child(
                div()
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("安装更新"),
            );

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!(
                        "有 {count} 个传输正在进行，安装更新需要退出 RFM，这些任务将被中断。"
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .mt(px(12.))
                    .px(px(12.))
                    .py(px(9.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .bg(rgb(WARNING_BG))
                    .border_1()
                    .border_color(rgb(0xF1D08A))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(16.))
                            .flex_shrink_0()
                            .text_color(rgb(WARNING)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(font_px(13.))
                            .line_height(font_px(18.))
                            .text_color(rgb(TEXT))
                            .child("更新完成后 RFM 会自动重新启动；配置与凭据不会受影响。"),
                    ),
            )
            .child(div().w_full().h(px(1.)).mt(px(24.)).bg(rgb(DIVIDER)));

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .mt(px(20.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(confirm);

        let card = v_flex()
            .w(px(480.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .child(header)
            .child(body)
            .child(footer);

        Some(
            modal_layer("update-install-modal", true)
                .child(card)
                .into_any_element(),
        )
    }
}
