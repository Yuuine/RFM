//! Delete-connection, remote-delete and close confirmation modals.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, CloseIntent, PendingCloseConfirm};
use crate::sftp::EntryKind;
use crate::ui::components::{BtnKind, btn, icon_btn, modal_card, modal_layer};
use crate::ui::icons::{IconSlot, UiIcon, entry_icon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::{
    BORDER, DANGER, DIVIDER, SECONDARY_BG, TEXT, TEXT_SECONDARY, WARNING, WARNING_BG, WHITE,
};

impl AppShell {
    /// Delete-connection confirmation modal (US-106 AC2): removing a profile
    /// also deletes its saved password / passphrase from the credential store.
    pub(crate) fn render_delete_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active.delete_confirm.is_none() {
            self.active.delete_focus_pending = false;
            return None;
        }
        if self.active.delete_focus_pending {
            self.active.delete_focus_pending = false;
            let handle = self.active.delete_cancel_focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let confirm = self.active.delete_confirm.as_ref()?;
        let view = cx.entity();
        let name = confirm.display_name.clone();

        let view_close = view.clone();
        let header = h_flex()
            .items_center()
            .justify_between()
            .pt(px(20.))
            .px(px(24.))
            .h(px(44.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        render_icon(UiIcon::Delete, IconSlot::Navigation).text_color(rgb(DANGER)),
                    )
                    .child(
                        div()
                            .text_size(font_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("删除连接"),
                    ),
            )
            .child(
                icon_btn(
                    "delete-close",
                    UiIcon::Close,
                    24.,
                    IconSlot::Custom(12.),
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .on_click(move |_, _window, cx| {
                    view_close.update(cx, |this, cx| this.cancel_delete(cx));
                }),
            );

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!("确定要删除连接“{name}”吗？")),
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
                        render_icon(UiIcon::Warning, IconSlot::Menu)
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
                            .child(
                                "已保存的密码或口令也会从 Windows 凭据管理器中清除，此操作不可恢复。",
                            ),
                    ),
            )
            .child(div().w_full().h(px(1.)).mt(px(24.)).bg(rgb(DIVIDER)));

        let view_cancel = view.clone();
        let cancel = btn("delete-cancel", "取消", BtnKind::Secondary, 36., 28.)
            .w(px(84.))
            .track_focus(&self.active.delete_cancel_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_delete(cx);
                }
            }))
            .on_click(move |_, _window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_delete(cx));
            });
        let view_delete = view.clone();
        let delete = btn("delete-confirm", "删除", BtnKind::Danger, 36., 28.)
            .w(px(84.))
            .on_click(move |_, _window, cx| {
                view_delete.update(cx, |this, cx| this.confirm_delete(cx));
            });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .mt(px(27.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(delete);

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .child(header)
            .child(body)
            .child(footer);

        Some(
            modal_layer("delete-modal", true)
                .child(card)
                .into_any_element(),
        )
    }

    /// Remote delete confirmation modal (design 08).
    pub(crate) fn render_remote_delete_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active.remote_delete.is_none() {
            self.active.delete_focus_pending = false;
            return None;
        }
        if self.active.delete_focus_pending {
            // Reuse the shared cancel focus target; the modal opens with its
            // safe button focused, matching the connection-delete modal.
            let handle = self.active.delete_cancel_focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let confirm = self.active.remote_delete.as_ref()?;
        let entries = confirm.entries.clone();
        let count = entries.len();
        let view = cx.entity();
        let view_close = view.clone();

        let header = h_flex()
            .items_center()
            .justify_between()
            .pt(px(20.))
            .px(px(24.))
            .h(px(44.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        render_icon(UiIcon::Warning, IconSlot::Navigation).text_color(rgb(DANGER)),
                    )
                    .child(
                        div()
                            .text_size(font_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("删除远程项目"),
                    ),
            )
            .child(
                icon_btn(
                    "remote-delete-close",
                    UiIcon::Close,
                    24.,
                    IconSlot::Custom(12.),
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .on_click(move |_, window, cx| {
                    view_close.update(cx, |this, cx| this.cancel_remote_delete(window, cx));
                }),
            );

        let visible_count = count.min(5);
        let mut list_rows: Vec<AnyElement> = Vec::new();
        for entry in entries.iter().take(visible_count) {
            let suffix = if entry.kind == EntryKind::Directory {
                " (文件夹)"
            } else {
                ""
            };
            let mut row = h_flex()
                .h(px(24.))
                .gap(px(6.))
                .items_center()
                .child(entry_icon(entry.kind, &entry.name, 15.))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child(entry.name.clone()),
                );
            if !suffix.is_empty() {
                row = row.child(
                    div()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child(suffix),
                );
            }
            list_rows.push(row.into_any_element());
        }
        if count > visible_count {
            list_rows.push(
                div()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .pl(px(21.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("… 等 {} 项", count - visible_count))
                    .into_any_element(),
            );
        }

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!("确定要删除以下 {count} 个项目吗？")),
            )
            .child(
                v_flex()
                    .mt(px(10.))
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .children(list_rows),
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
                        render_icon(UiIcon::Warning, IconSlot::Menu)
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
                            .child("文件夹及其中的全部内容将被递归删除，且不可恢复。"),
                    ),
            )
            .child(div().w_full().h(px(1.)).mt(px(24.)).bg(rgb(DIVIDER)));

        let view_cancel = view.clone();
        let cancel = btn("remote-delete-cancel", "取消", BtnKind::Secondary, 36., 28.)
            .w(px(84.))
            .track_focus(&self.active.delete_cancel_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_remote_delete(window, cx);
                }
            }))
            .on_click(move |_, window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_remote_delete(window, cx));
            });
        let view_delete = view.clone();
        let delete = btn("remote-delete-confirm", "删除", BtnKind::Danger, 36., 28.)
            .w(px(84.))
            .on_click(move |_, window, cx| {
                view_delete.update(cx, |this, cx| this.confirm_remote_delete(window, cx));
            });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .mt(px(24.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(delete);

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .child(header)
            .child(body)
            .child(footer);

        Some(
            modal_layer("remote-delete-modal", true)
                .child(card)
                .into_any_element(),
        )
    }

    /// Unified close confirmation shared by closing a tab with running
    /// consoles, disconnecting a tab with running consoles/transfers and
    /// closing the window or installing an update across all tabs.
    pub(crate) fn render_close_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(confirm) = self.pending_close_confirm.as_ref() else {
            self.close_confirm_focus_pending = false;
            return None;
        };
        if self.close_confirm_focus_pending {
            self.close_confirm_focus_pending = false;
            let handle = self.close_cancel_focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let copy = close_confirm_copy(confirm);
        let view = cx.entity();
        let view_cancel = view.clone();
        let cancel = btn("close-confirm-cancel", "取消", BtnKind::Secondary, 36., 28.)
            .w(px(84.))
            .track_focus(&self.close_cancel_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_close_confirm(cx);
                }
            }))
            .on_click(move |_, _window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_close_confirm(cx));
            });
        let view_confirm = view.clone();
        let confirm_button = btn(
            "close-confirm-accept",
            copy.accept_label,
            BtnKind::Primary,
            36.,
            16.,
        )
        .min_w(px(84.))
        .on_click(move |_, window, cx| {
            view_confirm.update(cx, |this, cx| this.confirm_close_confirm(window, cx));
        });

        let header = h_flex()
            .items_center()
            .gap(px(8.))
            .pt(px(20.))
            .px(px(24.))
            .h(px(44.))
            .child(render_icon(UiIcon::Warning, IconSlot::Navigation).text_color(rgb(WARNING)))
            .child(
                div()
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(copy.title),
            );

        let warning = h_flex()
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
                render_icon(UiIcon::Warning, IconSlot::Menu)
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
                    .child(copy.note.clone()),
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
                    .child(copy.body.clone()),
            )
            .when(!copy.note.is_empty(), |el| el.child(warning))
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
            .child(confirm_button);

        let card = modal_card(480.).child(header).child(body).child(footer);

        Some(
            modal_layer("close-confirm-modal", true)
                .child(card)
                .into_any_element(),
        )
    }
}

/// Text shown by the unified close confirmation modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloseConfirmCopy {
    pub(crate) title: &'static str,
    pub(crate) body: String,
    pub(crate) note: String,
    pub(crate) accept_label: &'static str,
}

/// Builds the title, body, warning note and accept label for the pending
/// close confirmation. Console wording is used whenever running consoles are
/// involved; the original transfer wording is kept for disconnects.
pub(crate) fn close_confirm_copy(confirm: &PendingCloseConfirm) -> CloseConfirmCopy {
    match confirm.intent {
        CloseIntent::Tab(_) => {
            let consoles = confirm.consoles;
            let body = match confirm.tab_title.as_deref() {
                Some(title) => format!(
                    "标签页「{title}」有 {consoles} 个终端正在运行，关闭标签页将结束这些终端。"
                ),
                None => format!("该标签页有 {consoles} 个终端正在运行，关闭标签页将结束这些终端。"),
            };
            CloseConfirmCopy {
                title: "关闭标签页",
                body,
                note: "终端中正在运行的程序可能被中断。".to_string(),
                accept_label: "关闭标签页",
            }
        }
        CloseIntent::Disconnect(_) => {
            let transfers = confirm.transfers;
            let consoles = confirm.consoles;
            let (body, note) = match (transfers > 0, consoles > 0) {
                (true, false) => (
                    format!(
                        "有 {transfers} 个传输正在进行，断开将停止它们，之后可手动重试（临时文件会保留）。"
                    ),
                    "等待重连的任务也会停止并标记为失败。".to_string(),
                ),
                (false, true) => (
                    format!("当前标签有 {consoles} 个终端正在运行，断开连接将结束这些终端。"),
                    "终端中正在运行的程序可能被中断。".to_string(),
                ),
                (true, true) => (
                    format!(
                        "有 {transfers} 个传输正在进行、{consoles} 个终端正在运行，断开将停止传输并结束终端，之后可手动重试（临时文件会保留）。"
                    ),
                    "等待重连的任务也会停止并标记为失败；终端中正在运行的程序可能被中断。"
                        .to_string(),
                ),
                (false, false) => (String::new(), String::new()),
            };
            CloseConfirmCopy {
                title: "断开连接",
                body,
                note,
                accept_label: "断开",
            }
        }
        CloseIntent::InstallUpdate => {
            let mut effects = Vec::new();
            if confirm.transfers > 0 {
                effects.push(format!("中断 {} 个未完成的传输", confirm.transfers));
            }
            if confirm.consoles > 0 {
                effects.push(format!("结束 {} 个远程终端", confirm.consoles));
            }
            CloseConfirmCopy {
                title: "安装更新",
                body: format!("安装更新需要退出 RFM，将{}。", effects.join("，并")),
                note: "更新完成后 RFM 会自动重新启动，配置与凭据会保留。".to_string(),
                accept_label: "安装并重启",
            }
        }
        CloseIntent::Window => CloseConfirmCopy {
            title: "关闭窗口",
            body: format!(
                "有 {} 个终端正在运行，关闭窗口将结束这些终端。",
                confirm.consoles
            ),
            note: "终端中正在运行的程序可能被中断。".to_string(),
            accept_label: "关闭窗口",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{CloseIntent, PendingCloseConfirm, close_confirm_copy};
    use crate::ui::shell::tabs::TabId;

    fn confirm(intent: CloseIntent, consoles: usize, transfers: usize) -> PendingCloseConfirm {
        PendingCloseConfirm {
            intent,
            consoles,
            transfers,
            tab_title: Some("linux-lab".to_string()),
        }
    }

    #[test]
    fn tab_close_copy_names_the_tab_and_console_count() {
        let copy = close_confirm_copy(&confirm(
            CloseIntent::Tab(crate::ui::shell::tabs::TabId::new(1)),
            2,
            0,
        ));
        assert_eq!(copy.title, "关闭标签页");
        assert!(copy.body.contains("「linux-lab」"));
        assert!(copy.body.contains("2 个终端正在运行"));
        assert_eq!(copy.accept_label, "关闭标签页");
        assert!(copy.note.contains("中断"));
    }

    #[test]
    fn disconnect_copy_combines_transfers_and_consoles() {
        let transfers_only =
            close_confirm_copy(&confirm(CloseIntent::Disconnect(TabId::new(1)), 0, 3));
        assert!(transfers_only.body.contains("3 个传输正在进行"));
        assert!(!transfers_only.body.contains("终端正在运行"));
        assert_eq!(transfers_only.accept_label, "断开");

        let consoles_only =
            close_confirm_copy(&confirm(CloseIntent::Disconnect(TabId::new(1)), 1, 0));
        assert!(consoles_only.body.contains("1 个终端正在运行"));
        assert!(!consoles_only.body.contains("传输正在"));

        let both = close_confirm_copy(&confirm(CloseIntent::Disconnect(TabId::new(1)), 2, 3));
        assert!(both.body.contains("3 个传输正在进行、2 个终端正在运行"));
        assert!(both.note.contains("等待重连的任务"));
        assert!(both.note.contains("终端中正在运行的程序"));
    }

    #[test]
    fn close_checks_target_tab_and_update_checks_every_tab() {
        let a = TabId::new(1);
        let b = TabId::new(2);
        let tabs = [(a, 0, 2), (b, 3, 1)];
        assert!(CloseIntent::Tab(a).confirmation(tabs).is_none());
        let tab = CloseIntent::Tab(b).confirmation(tabs).unwrap();
        assert_eq!((tab.consoles, tab.transfers), (3, 0));
        let disconnect = CloseIntent::Disconnect(a).confirmation(tabs).unwrap();
        assert_eq!((disconnect.consoles, disconnect.transfers), (0, 2));
        let window = CloseIntent::Window.confirmation(tabs).unwrap();
        assert_eq!((window.consoles, window.transfers), (3, 0));
        let update = CloseIntent::InstallUpdate.confirmation(tabs).unwrap();
        assert_eq!((update.consoles, update.transfers), (3, 3));
        let copy = close_confirm_copy(&update);
        assert!(copy.body.contains("3 个未完成的传输"));
        assert!(copy.body.contains("3 个远程终端"));
        assert_eq!(copy.accept_label, "安装并重启");
    }

    #[test]
    fn install_confirmation_covers_each_resource_independently() {
        let id = TabId::new(1);
        let intent = CloseIntent::InstallUpdate;
        assert!(intent.confirmation([(id, 0, 0)]).is_none());
        let terminal = close_confirm_copy(&intent.confirmation([(id, 1, 0)]).unwrap());
        assert!(terminal.body.contains("1 个远程终端"));
        assert!(!terminal.body.contains("传输"));
        let transfer = close_confirm_copy(&intent.confirmation([(id, 0, 2)]).unwrap());
        assert!(transfer.body.contains("2 个未完成的传输"));
        assert!(!transfer.body.contains("终端"));
    }

    #[test]
    fn window_close_copy_mentions_console_count() {
        let copy = close_confirm_copy(&confirm(CloseIntent::Window, 4, 0));
        assert_eq!(copy.title, "关闭窗口");
        assert!(copy.body.contains("4 个终端正在运行"));
        assert_eq!(copy.accept_label, "关闭窗口");
    }
}
