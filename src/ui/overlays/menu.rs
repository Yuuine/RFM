//! Menu layer: context/toolbar/breadcrumb menu rendering, placement and click anchoring.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, MenuAction, MenuKind};
use crate::sftp::EntryKind;
use crate::ui::icons::{IconSlot, UiIcon, entry_icon, icon as render_icon};
use crate::ui::remote::files::{Breadcrumb, CrumbKind};
use crate::ui::remote::toolbar_menu::{
    TOOLBAR_MENU_ITEM_HEIGHT, TOOLBAR_MENU_LABEL_SIZE, TOOLBAR_MENU_META_SIZE,
    TOOLBAR_MENU_SECTION_HEIGHT, TOOLBAR_MENU_WIDTH, TOOLBAR_NEW_MENU_HEIGHT, ToolbarMenuRow,
    breadcrumb_menu_top, toolbar_menu_anchor, toolbar_menu_height, toolbar_menu_width,
};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::{
    BORDER, DANGER, DIVIDER, PRIMARY, PRIMARY_SOFT, TEXT, TEXT_DISABLED, TEXT_MUTED,
    TOOLBAR_DISABLED, TOOLBAR_ICON, WHITE,
};

/// Window-space position of a click (used to anchor context menus).
pub(crate) fn click_position(event: &ClickEvent) -> (Pixels, Pixels) {
    match event {
        ClickEvent::Mouse(mouse) => (mouse.up.position.x, mouse.up.position.y),
        ClickEvent::Keyboard(_) => (px(0.), px(0.)),
        ClickEvent::Touch(touch) => (touch.position.x, touch.position.y),
    }
}

impl AppShell {
    /// Context menu layer: a transparent full-window backdrop that closes the
    /// menu on an outside click plus the clamped menu card.
    pub(crate) fn render_menu_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.active.menu.as_ref()?;
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let view = cx.entity();

        // 6 px padding top/bottom, 32 px per item, 9 px per separator; the
        // compact toolbar dropdowns use 4 px vertical padding.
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
        let toolbar_upload_rows = if menu.kind == MenuKind::ToolbarUpload {
            self.toolbar_menu_rows(&menu.kind)
        } else {
            Vec::new()
        };
        let toolbar_view_rows = if menu.kind == MenuKind::ToolbarView {
            self.toolbar_menu_rows(&menu.kind)
        } else {
            Vec::new()
        };
        let ui_font = font(cx.theme().font_family.clone());
        let measure_window: &Window = window;
        let menu_width = |rows: &[ToolbarMenuRow]| {
            toolbar_menu_width(rows, |text: &str, base_size: f32| {
                toolbar_menu_text_width(measure_window, &ui_font, text, base_size)
            })
        };
        let (width, height) = match &menu.kind {
            MenuKind::Pill => (200.0_f32, 85.0_f32),
            MenuKind::Profile(_) => (200.0, 149.0),
            MenuKind::FileRow { .. } => (240.0, if file_row_is_dir { 213.0 } else { 149.0 }),
            MenuKind::Blank => (240.0, 286.0),
            MenuKind::ToolbarNew => (TOOLBAR_MENU_WIDTH, TOOLBAR_NEW_MENU_HEIGHT),
            MenuKind::ToolbarUpload => (
                menu_width(&toolbar_upload_rows),
                toolbar_menu_height(&toolbar_upload_rows),
            ),
            MenuKind::ToolbarView => (
                menu_width(&toolbar_view_rows),
                toolbar_menu_height(&toolbar_view_rows),
            ),
            MenuKind::BreadcrumbOverflow { items } => (240.0, 12.0 + 32.0 * items.len() as f32),
        };
        let toolbar_new = menu.kind == MenuKind::ToolbarNew;
        let toolbar_menu =
            toolbar_new || matches!(&menu.kind, MenuKind::ToolbarUpload | MenuKind::ToolbarView);
        let breadcrumb_overflow = matches!(&menu.kind, MenuKind::BreadcrumbOverflow { .. });
        // Toolbar dropdowns open directly below their trigger: measured
        // trigger coordinates (needed when the reconnect banner shifts the
        // toolbar down) win, while `新建` and anchors without a click position
        // fall back to the layout-derived left/top edge. The breadcrumb
        // overflow dropdown follows the 34 px path field and keeps its
        // horizontal position under the clicked `…`.
        let (x, y) = if toolbar_menu {
            let (menu_x, menu_y) = if toolbar_new {
                (0.0, 0.0)
            } else {
                (f32::from(menu.x), f32::from(menu.y))
            };
            let (anchor_x, anchor_y) = toolbar_menu_anchor(viewport_width, menu_x, menu_y);
            let x = anchor_x.clamp(8.0, (viewport_width - width - 8.0).max(8.0));
            let y = anchor_y.clamp(8.0, (viewport_height - height - 8.0).max(8.0));
            (x, y)
        } else if breadcrumb_overflow {
            let x = f32::from(menu.x).clamp(8.0, (viewport_width - width - 8.0).max(8.0));
            (x, breadcrumb_menu_top())
        } else {
            (
                f32::from(menu.x).clamp(8.0, (viewport_width - width - 8.0).max(8.0)),
                f32::from(menu.y).clamp(8.0, (viewport_height - height - 8.0).max(8.0)),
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
                        false,
                    )
                    .into_any_element(),
                );
            }
            MenuKind::Profile(_) => {
                children.push(
                    menu_item(&view, "connect", MenuAction::Connect, "连接", false)
                        .into_any_element(),
                );
                children.push(
                    menu_item(&view, "edit", MenuAction::Edit, "编辑连接", false)
                        .into_any_element(),
                );
                children.push(
                    menu_item(&view, "duplicate", MenuAction::Duplicate, "复制配置", false)
                        .into_any_element(),
                );
                children.push(menu_separator().into_any_element());
                children.push(
                    menu_item(&view, "delete", MenuAction::Delete, "删除连接", true)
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
                        can_create,
                        None,
                        can_create && highlight == 1,
                    )
                    .into_any_element(),
                );
            }
            MenuKind::ToolbarUpload | MenuKind::ToolbarView => {
                let (menu_key, rows) = match &menu.kind {
                    MenuKind::ToolbarUpload => ("upload-menu", &toolbar_upload_rows),
                    _ => ("view-menu", &toolbar_view_rows),
                };
                let highlight = menu.highlight;
                let menu_kind = menu.kind.clone();
                for (index, row) in rows.iter().enumerate() {
                    match *row {
                        ToolbarMenuRow::Separator => {
                            children.push(menu_separator().into_any_element());
                        }
                        ToolbarMenuRow::Section(label) => {
                            children.push(toolbar_menu_section(label).into_any_element());
                        }
                        ToolbarMenuRow::Item {
                            key,
                            label,
                            shortcut,
                            action,
                            enabled,
                            checked,
                        } => {
                            children.push(
                                toolbar_menu_item(
                                    &view,
                                    menu_kind.clone(),
                                    menu_key,
                                    index,
                                    key,
                                    action,
                                    label,
                                    enabled,
                                    shortcut,
                                    checked,
                                    enabled && highlight == index,
                                )
                                .into_any_element(),
                            );
                        }
                    }
                }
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
                        false,
                        true,
                        Some("F5"),
                    )
                    .into_any_element(),
                );
            }
        }

        let breadcrumb_max_height = (viewport_height - y - 8.0).max(80.0);
        let menu_box = v_flex()
            .id(match &menu.kind {
                MenuKind::ToolbarNew => "new-menu",
                MenuKind::ToolbarUpload => "upload-menu",
                MenuKind::ToolbarView => "view-menu",
                MenuKind::BreadcrumbOverflow { .. } => "breadcrumb-menu",
                _ => "context-menu",
            })
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .py(px(if toolbar_menu { 4. } else { 6. }))
            .when(breadcrumb_overflow, |el| {
                el.max_h(px(breadcrumb_max_height)).overflow_y_scroll()
            })
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(if toolbar_menu { 10. } else { 14. }))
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
}

/// One 32 px row of the toolbar `新建 ▾` dropdown (icon 16 + label 13,
/// right-aligned 12 px shortcut; 4 px side margin, #F0F0F0 hover/highlight).
fn new_menu_item(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    enabled: bool,
    shortcut: Option<&'static str>,
    highlighted: bool,
) -> Stateful<Div> {
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    let icon_color = if enabled {
        TOOLBAR_ICON
    } else {
        TOOLBAR_DISABLED
    };
    let view = view.clone();
    let mut row = h_flex()
        .id(format!("new-menu-{key}"))
        .h(px(32.))
        .mx(px(4.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(8.))
        .child(
            render_icon(menu_action_icon(action), IconSlot::Menu)
                .flex_shrink_0()
                .text_color(rgb(icon_color)),
        )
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

/// Shared action-to-glyph mapping for toolbar dropdowns and context menus so
/// the same action renders the same icon everywhere.
fn menu_action_icon(action: MenuAction) -> UiIcon {
    match action {
        MenuAction::Connect => UiIcon::Connect,
        MenuAction::Edit | MenuAction::RenameFile => UiIcon::Rename,
        MenuAction::Duplicate | MenuAction::CopyRemotePath => UiIcon::Copy,
        MenuAction::Delete | MenuAction::DeleteFiles => UiIcon::Delete,
        MenuAction::NewConnection => UiIcon::Plus,
        MenuAction::Disconnect => UiIcon::Disconnect,
        MenuAction::DownloadTo => UiIcon::Download,
        MenuAction::TogglePinFolder => UiIcon::Star,
        MenuAction::UploadFile => UiIcon::Upload,
        MenuAction::UploadFolder => UiIcon::UploadFolder,
        MenuAction::PasteFromClipboard | MenuAction::PasteToFolder => UiIcon::Paste,
        MenuAction::NewFolder => UiIcon::NewFolder,
        MenuAction::NewFile => UiIcon::NewFile,
        MenuAction::RefreshRemote => UiIcon::Refresh,
        MenuAction::ToggleShowHidden => UiIcon::Eye,
        MenuAction::TogglePermissionColumn => UiIcon::Shield,
        MenuAction::SetListDensity(_) => UiIcon::List,
        MenuAction::NavigateBreadcrumb(_) => UiIcon::Folder,
    }
}

/// Measured rendered width of toolbar dropdown text at the current font
/// scale, using the same base size and font as [`toolbar_menu_item`].
fn toolbar_menu_text_width(window: &Window, font: &Font, text: &str, base_size: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    f32::from(
        window
            .text_system()
            .layout_line(text, font_px(base_size), &[run], None)
            .width,
    )
}

/// 27 px section heading inside a toolbar dropdown (`列表密度`), aligned with
/// the item labels.
fn toolbar_menu_section(label: &'static str) -> Div {
    h_flex()
        .h(px(TOOLBAR_MENU_SECTION_HEIGHT))
        .mx(px(4.))
        .pl(px(32.))
        .pr(px(8.))
        .items_center()
        .text_size(font_px(TOOLBAR_MENU_META_SIZE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_MUTED))
        .whitespace_nowrap()
        .child(label)
}

/// One 32 px row of the toolbar `上传 ▾` / `视图 ▾` dropdowns: icon 16, label
/// 13, right-aligned shortcut or check mark; 4 px side margin, #F0F0F0
/// hover/highlight.
#[allow(clippy::too_many_arguments)]
fn toolbar_menu_item(
    view: &Entity<AppShell>,
    menu_kind: MenuKind,
    menu_key: &'static str,
    index: usize,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    enabled: bool,
    shortcut: Option<&'static str>,
    checked: bool,
    highlighted: bool,
) -> Stateful<Div> {
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    let icon_color = if !enabled {
        TOOLBAR_DISABLED
    } else if checked {
        PRIMARY
    } else {
        TOOLBAR_ICON
    };
    let view = view.clone();
    let hover_view = view.clone();
    let mut row = h_flex()
        .id(format!("{menu_key}-{key}"))
        .h(px(TOOLBAR_MENU_ITEM_HEIGHT))
        .mx(px(4.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(8.))
        .child(
            render_icon(menu_action_icon(action), IconSlot::Menu)
                .flex_shrink_0()
                .text_color(rgb(icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(font_px(TOOLBAR_MENU_LABEL_SIZE))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .child(label),
        );
    if let Some(shortcut) = shortcut {
        row = row.child(
            div()
                .flex_shrink_0()
                .ml(px(10.))
                .text_size(font_px(TOOLBAR_MENU_META_SIZE))
                .text_color(rgb(if enabled { TEXT_MUTED } else { TEXT_DISABLED }))
                .whitespace_nowrap()
                .child(shortcut),
        );
    } else if checked {
        row = row.child(
            render_icon(UiIcon::Check, IconSlot::Menu)
                .flex_shrink_0()
                .text_color(rgb(if enabled { PRIMARY } else { TOOLBAR_DISABLED })),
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
            .on_mouse_move(move |_, _, cx| {
                hover_view.update(cx, |this, cx| {
                    this.hover_toolbar_menu_row(&menu_kind, index, cx);
                });
            })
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
        CrumbKind::Home => render_icon(UiIcon::Home, IconSlot::Menu)
            .text_color(rgb(TEXT))
            .into_any_element(),
        CrumbKind::Root => render_icon(UiIcon::Root, IconSlot::Menu)
            .text_color(rgb(TEXT))
            .into_any_element(),
        CrumbKind::Segment => {
            entry_icon(EntryKind::Directory, &crumb.label, 16.).into_any_element()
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

/// One 32 px context-menu row (icon 16 + label 14; danger rows in red).
fn menu_item(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    danger: bool,
) -> Stateful<Div> {
    menu_item_full(view, key, action, label, danger, true, None)
}

/// Context-menu row with optional disabled state and right-aligned shortcut.
fn menu_item_full(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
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
        .child(
            render_icon(menu_action_icon(action), IconSlot::Menu)
                .flex_shrink_0()
                .text_color(rgb(color)),
        )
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
