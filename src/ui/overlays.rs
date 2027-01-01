//! Overlays: toasts (11-toasts.png), context menus (13-context-menus.png)
//! and the delete-connection confirmation.
//!
//! Toasts stack bottom-right above the status bar (24 px from the right and
//! from the bottom on home, 40 px on the remote view to clear the 28 px
//! status bar). Success / info auto-dismiss in 3.5 s, warnings and errors
//! after 6 s; only errors carry a close button (the queue and expiry live in
//! [`crate::ui::state::ToastQueue`], drained by the poll timer).
//!
//! The context menu is used by the home cards ("…" and right-click) and by
//! the remote connection pill. It is clamped to the window and closes on an
//! outside click or Esc.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, CloseIntent, MenuAction, MenuKind, PendingCloseConfirm};
use crate::assets::{ExtraIcon, menu_new_file, menu_new_folder};
use crate::sftp::EntryKind;
use crate::ui::components::modal_card;
use crate::ui::files::{Breadcrumb, CrumbKind};
use crate::ui::font_scale::font_px;
use crate::ui::log_console::{DRAWER_BOTTOM_GAP, DRAWER_HEADER_HEIGHT};
use crate::ui::palette::*;
use crate::ui::remote::REMOTE_TOOLBAR_HEIGHT;
use crate::ui::state::ToastKind;
use crate::ui::tabs::TAB_BAR_HEIGHT;
use crate::ui::widgets::*;

impl AppShell {
    /// Bottom-right toast stack. Returns an empty element when there is
    /// nothing to show.
    pub(crate) fn render_toast_layer(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.toasts.is_empty() {
            return div().into_any_element();
        }
        let view = cx.entity();
        let bottom = if self.log_console.open {
            STATUS_BAR_HEIGHT + DRAWER_BOTTOM_GAP + DRAWER_HEADER_HEIGHT + self.log_console.height
        } else {
            STATUS_BAR_HEIGHT
        } + 12.0;
        let toasts = self.toasts.items().iter().map(|toast| {
            let (icon, color) = match toast.kind {
                ToastKind::Success => (IconName::CircleCheck, SUCCESS),
                ToastKind::Info => (IconName::Info, PRIMARY),
                ToastKind::Warning => (IconName::TriangleAlert, WARNING),
                ToastKind::Error => (IconName::CircleX, DANGER),
            };
            let mut row = h_flex()
                .id(format!("toast-{}", toast.id))
                .min_h(px(56.))
                .py(px(10.))
                .px(px(16.))
                .gap(px(10.))
                .items_center()
                .rounded(px(12.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(DIVIDER))
                .shadow_md()
                .occlude()
                .child(
                    Icon::new(icon)
                        .size(px(18.))
                        .flex_shrink_0()
                        .text_color(rgb(color)),
                )
                .child(
                    div()
                        .max_w(px(420.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT))
                        .child(toast.message.clone()),
                );
            if toast.closable {
                let view_close = view.clone();
                let id = toast.id;
                row = row.child(
                    icon_btn(
                        format!("toast-close-{id}"),
                        Icon::new(ExtraIcon::X),
                        20.,
                        12.,
                        TEXT_SECONDARY,
                        0xF0F0F0,
                    )
                    .on_click(move |_, _window, cx| {
                        view_close.update(cx, |this, cx| this.dismiss_toast(id, cx));
                    }),
                );
            }
            row.into_any_element()
        });
        div()
            .absolute()
            .right(px(24.))
            .bottom(px(bottom))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .children(toasts)
            .into_any_element()
    }

    /// Context menu layer: a transparent full-window backdrop that closes the
    /// menu on an outside click plus the clamped menu card.
    pub(crate) fn render_menu_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.active.menu.as_ref()?;
        let viewport = window.viewport_size();
        let view = cx.entity();

        // 6 px padding top/bottom, 32 px per item, 9 px per separator.
        let searching = self.recursive_search_active();
        let file_row_is_dir = match &menu.kind {
            MenuKind::FileRow { path } => {
                self.active
                    .remote
                    .visible
                    .iter()
                    .any(|entry| entry.path == *path && entry.enter_path().is_some())
                    || self
                        .active
                        .search
                        .visible
                        .iter()
                        .any(|hit| hit.entry.path == *path && hit.entry.enter_path().is_some())
            }
            _ => false,
        };
        let (width, height) = match &menu.kind {
            MenuKind::Pill => (200.0_f32, 85.0_f32),
            MenuKind::Profile(_) => (200.0, 149.0),
            MenuKind::FileRow { .. } => (240.0, if file_row_is_dir { 213.0 } else { 149.0 }),
            MenuKind::Blank => (240.0, 286.0),
            MenuKind::ToolbarNew => (216.0, 74.0),
            MenuKind::BreadcrumbOverflow { items } => (240.0, 12.0 + 32.0 * items.len() as f32),
        };
        let toolbar_new = menu.kind == MenuKind::ToolbarNew;
        let breadcrumb_overflow = matches!(&menu.kind, MenuKind::BreadcrumbOverflow { .. });
        // The `新建 ▾` dropdown is anchored right below its toolbar button;
        // the breadcrumb overflow dropdown is anchored below the remote path
        // bar while keeping its horizontal position under the clicked `…`.
        let (x, y) = if toolbar_new {
            let x = NAV_WIDTH + 16.0;
            let y = TAB_BAR_HEIGHT
                + REMOTE_TOP_BAR_HEIGHT
                + (REMOTE_TOOLBAR_HEIGHT - 32.0) / 2.0
                + 32.0
                + 4.0;
            (x, y)
        } else if breadcrumb_overflow {
            let y = TAB_BAR_HEIGHT + REMOTE_TOP_BAR_HEIGHT + 4.0;
            let x =
                f32::from(menu.x).clamp(8.0, (f32::from(viewport.width) - width - 8.0).max(8.0));
            (x, y)
        } else {
            (
                f32::from(menu.x).clamp(8.0, (f32::from(viewport.width) - width - 8.0).max(8.0)),
                f32::from(menu.y).clamp(8.0, (f32::from(viewport.height) - height - 8.0).max(8.0)),
            )
        };

        let view_left = view.clone();
        let view_right = view.clone();
        let backdrop = div()
            .id("menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                view_left.update(cx, |this, cx| this.close_menu(cx));
            })
            .on_mouse_down(MouseButton::Right, move |_, _window, cx| {
                view_right.update(cx, |this, cx| this.close_menu(cx));
            });

        let mut children: Vec<AnyElement> = Vec::new();
        match &menu.kind {
            MenuKind::Pill => {
                children.push(
                    menu_item(
                        &view,
                        "new-connection",
                        MenuAction::NewConnection,
                        "新建连接",
                        Icon::new(IconName::Plus),
                        false,
                    )
                    .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                children.push(
                    menu_item(
                        &view,
                        "disconnect",
                        MenuAction::Disconnect,
                        "断开连接",
                        Icon::new(ExtraIcon::LogOut),
                        false,
                    )
                    .into_any_element(),
                );
            }
            MenuKind::Profile(_) => {
                children.push(
                    menu_item(
                        &view,
                        "connect",
                        MenuAction::Connect,
                        "连接",
                        Icon::new(ExtraIcon::Plug),
                        false,
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item(
                        &view,
                        "edit",
                        MenuAction::Edit,
                        "编辑连接",
                        Icon::new(ExtraIcon::Pencil),
                        false,
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item(
                        &view,
                        "duplicate",
                        MenuAction::Duplicate,
                        "复制配置",
                        Icon::new(IconName::Copy),
                        false,
                    )
                    .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                children.push(
                    menu_item(
                        &view,
                        "delete",
                        MenuAction::Delete,
                        "删除连接",
                        Icon::new(ExtraIcon::Trash),
                        true,
                    )
                    .into_any_element(),
                );
            }
            MenuKind::FileRow { path } => {
                let selected = self.active.remote.selected_count();
                let pinned = self.is_pinned_remote_path(path);
                children.push(
                    menu_item_full(
                        &view,
                        "file-download",
                        MenuAction::DownloadTo,
                        "下载到…",
                        Icon::new(ExtraIcon::Download),
                        false,
                        selected >= 1,
                        Some("Ctrl+D"),
                    )
                    .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                if file_row_is_dir {
                    children.push(
                        menu_item_full(
                            &view,
                            "file-paste-folder",
                            MenuAction::PasteToFolder,
                            "粘贴到此文件夹",
                            crate::assets::paste_icon(TEXT),
                            false,
                            !self.active.remote_ui.file_dialog_pending,
                            None,
                        )
                        .into_any_element(),
                    );
                    children.push(
                        menu_item_full(
                            &view,
                            "file-pin",
                            MenuAction::TogglePinFolder,
                            if pinned {
                                "取消固定到快捷访问"
                            } else {
                                "固定到快捷访问"
                            },
                            Icon::new(IconName::Star),
                            false,
                            true,
                            None,
                        )
                        .into_any_element(),
                    );
                }
                children.push(
                    menu_item_full(
                        &view,
                        "file-copy-path",
                        MenuAction::CopyRemotePath,
                        "复制远程路径",
                        Icon::new(IconName::Copy),
                        false,
                        true,
                        Some("Ctrl+Shift+C"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "file-rename",
                        MenuAction::RenameFile,
                        "重命名",
                        Icon::new(ExtraIcon::Pencil),
                        false,
                        selected == 1 && !searching,
                        Some("F2"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "file-delete",
                        MenuAction::DeleteFiles,
                        "删除",
                        Icon::new(ExtraIcon::Trash),
                        true,
                        selected >= 1,
                        Some("Del"),
                    )
                    .into_any_element(),
                );
            }
            MenuKind::ToolbarNew => {
                let can_create = self.active.ui.reconnect.is_none()
                    && !searching
                    && self.active.remote.pending_new_folder.is_none()
                    && self.active.remote.pending_new_file.is_none();
                let highlight = menu.highlight;
                children.push(
                    new_menu_item(
                        &view,
                        "new-folder",
                        MenuAction::NewFolder,
                        "新建文件夹",
                        menu_new_folder(can_create),
                        can_create,
                        Some("Ctrl+Shift+N"),
                        can_create && highlight == 0,
                    )
                    .into_any_element(),
                );
                children.push(
                    new_menu_item(
                        &view,
                        "new-file",
                        MenuAction::NewFile,
                        "新建文件",
                        menu_new_file(can_create),
                        can_create,
                        None,
                        can_create && highlight == 1,
                    )
                    .into_any_element(),
                );
            }
            MenuKind::BreadcrumbOverflow { items } => {
                for (index, crumb) in items.iter().enumerate() {
                    children.push(breadcrumb_overflow_item(&view, index, crumb).into_any_element());
                }
            }
            MenuKind::Blank => {
                let can_create = !searching
                    && self.active.remote.pending_new_folder.is_none()
                    && self.active.remote.pending_new_file.is_none();
                children.push(
                    menu_item_full(
                        &view,
                        "blank-upload-file",
                        MenuAction::UploadFile,
                        "上传文件…",
                        Icon::new(ExtraIcon::Upload),
                        false,
                        !self.active.remote_ui.file_dialog_pending,
                        Some("Ctrl+U"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "blank-upload-folder",
                        MenuAction::UploadFolder,
                        "上传文件夹…",
                        Icon::new(ExtraIcon::FolderUp),
                        false,
                        !self.active.remote_ui.file_dialog_pending,
                        Some("Ctrl+Shift+U"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "blank-paste",
                        MenuAction::PasteFromClipboard,
                        "粘贴",
                        crate::assets::paste_icon(TEXT),
                        false,
                        !self.active.remote_ui.file_dialog_pending,
                        Some("Ctrl+V"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "blank-new-folder",
                        MenuAction::NewFolder,
                        "新建文件夹",
                        Icon::new(ExtraIcon::FolderPlus),
                        false,
                        can_create,
                        Some("Ctrl+Shift+N"),
                    )
                    .into_any_element(),
                );
                children.push(
                    menu_item_full(
                        &view,
                        "blank-new-file",
                        MenuAction::NewFile,
                        "新建文件",
                        Icon::new(ExtraIcon::FilePlus),
                        false,
                        can_create,
                        None,
                    )
                    .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                let pinned_current = self.is_pinned_remote_path(&self.active.remote.path);
                children.push(
                    menu_item_full(
                        &view,
                        "blank-pin-folder",
                        MenuAction::TogglePinFolder,
                        if pinned_current {
                            "取消固定当前文件夹"
                        } else {
                            "固定当前文件夹到快捷访问"
                        },
                        Icon::new(IconName::Star),
                        false,
                        true,
                        None,
                    )
                    .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                children.push(
                    menu_item_full(
                        &view,
                        "blank-refresh",
                        MenuAction::RefreshRemote,
                        "刷新",
                        Icon::new(IconName::RefreshCw),
                        false,
                        true,
                        Some("F5"),
                    )
                    .into_any_element(),
                );
            }
        }

        let breadcrumb_max_height = (f32::from(viewport.height) - y - 8.0).max(80.0);
        let menu_box = v_flex()
            .id(if toolbar_new {
                "new-menu"
            } else if breadcrumb_overflow {
                "breadcrumb-menu"
            } else {
                "context-menu"
            })
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .py(px(if toolbar_new { 4. } else { 6. }))
            .when(breadcrumb_overflow, |el| {
                el.max_h(px(breadcrumb_max_height)).overflow_y_scroll()
            })
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(if toolbar_new { 10. } else { 14. }))
            .shadow_md()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .children(children);

        Some(
            div()
                .id("menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(backdrop)
                .child(menu_box)
                .into_any_element(),
        )
    }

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
                        Icon::new(ExtraIcon::Trash)
                            .size(px(18.))
                            .text_color(rgb(DANGER)),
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
                    Icon::new(ExtraIcon::X),
                    24.,
                    12.,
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
                        Icon::new(IconName::TriangleAlert)
                            .size(px(18.))
                            .text_color(rgb(DANGER)),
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
                    Icon::new(ExtraIcon::X),
                    24.,
                    12.,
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
            let (icon, color) = match entry.kind {
                crate::sftp::EntryKind::Directory => (Icon::new(ExtraIcon::Folder), 0xE5A11C),
                crate::sftp::EntryKind::Symlink => (Icon::new(ExtraIcon::Link), PRIMARY),
                _ => (Icon::new(IconName::File), 0x7A7A7A),
            };
            let suffix = if entry.kind == crate::sftp::EntryKind::Directory {
                " (文件夹)"
            } else {
                ""
            };
            let mut row = h_flex()
                .h(px(24.))
                .gap(px(6.))
                .items_center()
                .child(icon.size(px(15.)).text_color(rgb(color)))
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

/// One 32 px row of the toolbar `新建 ▾` dropdown (icon 16 + label 13,
/// right-aligned 12 px shortcut; 4 px side margin, #F0F0F0 hover/highlight).
#[allow(clippy::too_many_arguments)]
fn new_menu_item(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    icon: crate::assets::LayeredIcon,
    enabled: bool,
    shortcut: Option<&'static str>,
    highlighted: bool,
) -> Stateful<Div> {
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    let view = view.clone();
    let mut row = h_flex()
        .id(format!("new-menu-{key}"))
        .h(px(32.))
        .mx(px(4.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(8.))
        .child(layered_glyph(&icon, 16.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(font_px(13.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .child(label),
        );
    if let Some(shortcut) = shortcut {
        row = row.child(
            div()
                .ml(px(10.))
                .text_size(font_px(12.))
                .text_color(rgb(if enabled { TEXT_MUTED } else { TEXT_DISABLED }))
                .whitespace_nowrap()
                .child(shortcut),
        );
    }
    if enabled {
        if highlighted {
            row = row.bg(rgb(0xF0F0F0));
        }
        row = row
            .occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xF0F0F0)))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.on_menu_action(action, window, cx));
            });
    }
    row
}

/// One 32 px row of the breadcrumb overflow dropdown: an omitted leading
/// crumb (home / root / folder icon + label), tooltip with its full path.
fn breadcrumb_overflow_item(
    view: &Entity<AppShell>,
    index: usize,
    crumb: &Breadcrumb,
) -> Stateful<Div> {
    let icon: AnyElement = match crumb.kind {
        CrumbKind::Home => Icon::new(ExtraIcon::House)
            .size(px(16.))
            .text_color(rgb(TEXT))
            .into_any_element(),
        CrumbKind::Root => Icon::new(IconName::HardDrive)
            .size(px(16.))
            .text_color(rgb(TEXT))
            .into_any_element(),
        CrumbKind::Segment => {
            crate::ui::file_icons::entry_icon(EntryKind::Directory, &crumb.label, 16.)
                .into_any_element()
        }
    };
    let view = view.clone();
    let label = crumb.label.clone();
    let path = crumb.path.clone();
    h_flex()
        .id(format!("menu-item-crumb-{index}"))
        .h(px(32.))
        .mx(px(6.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(8.))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(PRIMARY_SOFT)))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| {
                this.on_menu_action(MenuAction::NavigateBreadcrumb(index), window, cx)
            });
        })
        .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
        .child(div().flex_shrink_0().child(icon))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(14.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(label),
        )
}

/// One 32 px context-menu row (icon 15 + label 14; danger rows in red).
fn menu_item(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    icon: Icon,
    danger: bool,
) -> Stateful<Div> {
    menu_item_full(view, key, action, label, icon, danger, true, None)
}

/// Context-menu row with optional disabled state and right-aligned shortcut.
#[allow(clippy::too_many_arguments)]
fn menu_item_full(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    icon: Icon,
    danger: bool,
    enabled: bool,
    shortcut: Option<&'static str>,
) -> Stateful<Div> {
    let color = if !enabled {
        TEXT_DISABLED
    } else if danger {
        DANGER
    } else {
        TEXT
    };
    let view = view.clone();
    let mut row = h_flex()
        .id(format!("menu-item-{key}"))
        .h(px(32.))
        .mx(px(6.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(8.))
        .child(icon.size(px(15.)).flex_shrink_0().text_color(rgb(color)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(14.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .child(label),
        );
    if let Some(shortcut) = shortcut {
        row = row.child(
            div()
                .ml(px(10.))
                .text_size(font_px(12.))
                .text_color(rgb(if enabled { TEXT_MUTED } else { TEXT_DISABLED }))
                .whitespace_nowrap()
                .child(shortcut),
        );
    }
    if enabled {
        row = row
            .occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(PRIMARY_SOFT)))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.on_menu_action(action, window, cx));
            });
    }
    row
}

/// 1 px divider with the design's 4 px vertical margin.
fn menu_separator() -> Div {
    div().mx(px(6.)).my(px(4.)).h(px(1.)).bg(rgb(DIVIDER))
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
    use crate::ui::tabs::TabId;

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
            CloseIntent::Tab(crate::ui::tabs::TabId::new(1)),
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
