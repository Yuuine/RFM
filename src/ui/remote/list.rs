//! Remote list containers: the ordinary directory list, recursive-search
//! result list and their loading, empty, error and truncation states.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::sftp::{FsError, FsErrorKind};
use crate::ui::components::spinner;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::remote::actions::RemoteToolbarAction;
use crate::ui::remote::file_table::{
    InlineRowEdit, RowMetrics, build_file_row, build_search_row, file_table_content_width,
    fitted_column_widths, rendered_column_widths, search_column_widths,
};
use crate::ui::remote::files::RemoteBrowser;
use crate::ui::remote::scroll::ScrollbarDrag;
use crate::ui::remote::search_control::cancel_slot_search;
use crate::ui::shell::time::local_offset_secs;
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

fn state_button(
    view: Entity<AppShell>,
    id: &'static str,
    icon: UiIcon,
    label: &'static str,
    primary: bool,
    action: impl Fn(&mut AppShell, &mut Window, &mut Context<AppShell>) + 'static,
) -> Stateful<Div> {
    let (bg, bg_hover, bg_active, fg, border, border_color) = if primary {
        (
            PRIMARY,
            PRIMARY_HOVER,
            PRIMARY_ACTIVE,
            WHITE,
            false,
            INPUT_BORDER,
        )
    } else {
        (WHITE, 0xF2F7FC, 0xE7F0F9, TEXT, true, INPUT_BORDER)
    };
    h_flex()
        .id(id)
        .h(px(32.))
        .px(px(16.))
        .gap(px(6.))
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(rgb(bg))
        .when(border, |el| el.border_1().border_color(rgb(border_color)))
        .text_color(rgb(fg))
        .occlude()
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(bg_hover)))
        .active(move |s| s.bg(rgb(bg_active)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(render_icon(icon, IconSlot::Inline).text_color(rgb(fg)))
        .child(
            div()
                .text_size(font_px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        )
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| action(this, window, cx));
        })
}

pub(crate) fn match_count(browser: &RemoteBrowser) -> String {
    format!(
        "找到 {} / 共 {} 项",
        browser.visible_len(),
        browser.visible_unfiltered_len()
    )
}

impl AppShell {
    pub(super) fn render_list_area(
        &mut self,
        mono: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity();
        let offset = local_offset_secs();
        let area = div()
            .id("remote-list-area")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.inline_edit_pending() {
                        return;
                    }
                    if this.active.remote.inline_edit.is_some() {
                        this.cancel_inline_edit(window, cx);
                    } else {
                        window.focus(&this.root_focus, cx);
                    }
                    this.clear_remote_selection(cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.inline_edit_pending() {
                        return;
                    }
                    if this.active.remote.inline_edit.is_some() {
                        this.cancel_inline_edit(window, cx);
                    } else {
                        window.focus(&this.root_focus, cx);
                    }
                    this.open_blank_menu(event.position.x, event.position.y, window, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ScrollbarDrag>, _window, cx| {
                    if this.active.remote_ui.scrollbar_drag.is_some() {
                        this.drag_scrollbar_to(f32::from(event.event.position.y), cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_scrollbar_drag(cx)),
            );

        if self.active.remote.loading && !self.active.remote.loaded_once {
            return area.child(v_flex().size_full().items_center().justify_center().when(
                self.active.remote_ui.loading_spinner_shown,
                |el| {
                    el.child(
                        h_flex()
                            .items_center()
                            .gap(px(8.))
                            .child(spinner("spinner-remote-loading", 18., rgb(PRIMARY)))
                            .child(
                                div()
                                    .text_size(font_px(13.))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child("正在加载…"),
                            ),
                    )
                },
            ));
        }

        if let Some(error) = self.active.remote.load_error.clone() {
            return area.child(self.render_list_error_state(&error, &view, cx));
        }

        if self.recursive_search_active() {
            return area.child(self.render_search_list_content(window, cx));
        }

        if self.active.remote.loaded_once && self.active.remote.visible.is_empty() {
            if self.active.remote.has_filter() {
                return area.child(self.render_filter_empty_state(&view, cx));
            }
            return area.child(self.render_empty_state(&view, cx));
        }

        let count = self.active.remote.visible_len();
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_column_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let (row_height, show_permission, permission_format) = {
            let settings = self.settings.settings();
            (
                settings.list_density.row_height(),
                settings.show_permission_column,
                settings.permission_format,
            )
        };
        let widths = rendered_column_widths(&fitted_column_widths(
            self.active.remote.column_widths,
            show_permission,
            available_column_width,
        ));
        let metrics = RowMetrics::current();
        let scroll = self.active.remote_ui.scroll.clone();
        let row_view = view.clone();
        let row_mono = mono.clone();
        let row_query = self.active.remote.filter.trim().to_string();
        let list = uniform_list("remote-file-list", count, move |range, _window, cx| {
            let this = row_view.read(cx);
            let mut rows: Vec<AnyElement> = Vec::with_capacity(range.len());
            for index in range {
                let Some(entry) = this.active.remote.visible.get(index) else {
                    continue;
                };
                let selected = this.active.remote.selection.contains(&entry.path);
                let deleting = this.active.remote.deleting.contains(&entry.path);
                let editing = this
                    .active
                    .remote
                    .inline_edit
                    .as_ref()
                    .filter(|edit| edit.original_path == entry.path)
                    .and_then(|edit| {
                        let input = this.active.remote_ui.inline_input.clone()?;
                        Some(InlineRowEdit {
                            input,
                            pending: edit.pending,
                            error: edit.error.is_some(),
                        })
                    });
                rows.push(build_file_row(
                    &row_view,
                    index,
                    entry,
                    selected,
                    deleting,
                    editing,
                    row_height,
                    widths,
                    show_permission,
                    permission_format,
                    &row_mono,
                    offset,
                    &row_query,
                    scrollbar_visible,
                    metrics,
                ));
            }
            rows
        })
        .track_scroll(&scroll)
        .size_full();

        let content = div()
            .id("remote-list-content")
            .relative()
            .size_full()
            .when(
                self.active.remote.loading && self.active.remote.loaded_once,
                |el| el.opacity(0.55),
            )
            .child(list);
        let area = area.child(content);
        match self.render_remote_scrollbar(cx) {
            Some(bar) => area.child(bar),
            None => area,
        }
    }

    fn render_empty_state(&self, view: &Entity<AppShell>, _cx: &mut Context<Self>) -> Div {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(ICON_TILE_BG))
                    .child(
                        render_icon(UiIcon::Folder, IconSlot::Custom(28.))
                            .text_color(rgb(ICON_TILE_FG)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("此文件夹为空"),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("此远程目录中还没有文件。"),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "empty-upload",
                UiIcon::Upload,
                "上传文件…",
                true,
                |this, window, cx| {
                    this.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx)
                },
            )))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("也可以把文件从资源管理器拖到窗口中"),
            )
    }

    /// Content of the list area while the recursive search results view is
    /// shown: scan error, scanning placeholder, empty state or result rows
    /// (with a progress/limit banner when needed).
    fn render_search_list_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let offset = local_offset_secs();
        let query = self.active.remote.filter.trim().to_string();
        if let Some(error) = self.active.search.error.as_ref() {
            let message = error.user_message();
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(56.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(WARNING_BG))
                        .child(
                            render_icon(UiIcon::Warning, IconSlot::Custom(26.))
                                .text_color(rgb(WARNING)),
                        ),
                )
                .child(
                    div()
                        .mt(px(16.))
                        .text_size(font_px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("搜索失败"),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(message),
                )
                .child(h_flex().mt(px(18.)).child(state_button(
                    view.clone(),
                    "search-retry",
                    UiIcon::Refresh,
                    "重试搜索",
                    true,
                    move |this, window, cx| this.retry_recursive_search(window, cx),
                )))
                .into_any_element();
        }

        let visible_count = self.active.search.visible.len();
        if visible_count == 0 {
            if self.active.search.is_pending() {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(spinner("spinner-search-scanning", 22., rgb(PRIMARY)))
                    .child(
                        div()
                            .mt(px(14.))
                            .text_size(font_px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(format!("正在搜索「{query}」…")),
                    )
                    .into_any_element();
            }
            return self
                .render_search_empty_state(&view, &query)
                .into_any_element();
        }

        let scroll = self.active.remote_ui.scroll.clone();
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_column_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let row_height = self.settings.settings().list_density.row_height();
        let fixed_widths = search_column_widths(
            self.active.remote.column_widths,
            current_scale(),
            available_column_width,
        );
        let metrics = RowMetrics::current();
        let row_view = view.clone();
        let list = uniform_list(
            "remote-search-list",
            visible_count,
            move |range, _window, cx| {
                let this = row_view.read(cx);
                let mut rows: Vec<AnyElement> = Vec::with_capacity(range.len());
                for index in range {
                    let Some(hit) = this.active.search.visible.get(index) else {
                        continue;
                    };
                    let selected = this.active.remote.selection.contains(&hit.entry.path);
                    let deleting = this.active.remote.deleting.contains(&hit.entry.path);
                    rows.push(build_search_row(
                        &row_view,
                        index,
                        hit,
                        selected,
                        deleting,
                        row_height,
                        fixed_widths,
                        offset,
                        &query,
                        scrollbar_visible,
                        metrics,
                    ));
                }
                rows
            },
        )
        .track_scroll(&scroll)
        .size_full();

        let mut column = v_flex().size_full();
        if !self.active.search.is_pending() && self.active.search.truncated {
            column = column.child(
                h_flex()
                    .id("remote-search-truncated")
                    .w_full()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(20.))
                    .gap(px(6.))
                    .items_center()
                    .bg(rgb(WARNING_BG))
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(0xF1D08A))
                    .child(
                        render_icon(UiIcon::Warning, IconSlot::Custom(12.))
                            .text_color(rgb(WARNING)),
                    )
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(WARNING))
                            .whitespace_nowrap()
                            .truncate()
                            .child("结果可能不完整（远程目录超出遍历限制或数据流过大）"),
                    ),
            );
        }
        let mut list_wrap = div().relative().flex_1().min_h_0().w_full().child(list);
        if let Some(bar) = self.render_remote_scrollbar(cx) {
            list_wrap = list_wrap.child(bar);
        }
        column.child(list_wrap).into_any_element()
    }

    fn render_search_empty_state(&self, view: &Entity<AppShell>, query: &str) -> Div {
        let subtitle = if self.active.search.truncated {
            "未找到匹配项，远程目录超出遍历限制或数据流过大，可以尝试更精确的关键词。".to_string()
        } else {
            "未在当前文件夹及其子文件夹中找到匹配的项目。".to_string()
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(PRIMARY_SOFT))
                    .child(
                        render_icon(UiIcon::Search, IconSlot::Custom(26.)).text_color(rgb(PRIMARY)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(format!("没有找到「{query}」")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(subtitle),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "search-clear",
                UiIcon::Close,
                "清除搜索",
                false,
                move |this, window, cx| {
                    cancel_slot_search(&mut this.active);
                    this.active
                        .remote_ui
                        .filter_input
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.active.remote.set_filter("");
                    cx.notify();
                },
            )))
    }

    fn render_filter_empty_state(&self, view: &Entity<AppShell>, _cx: &mut Context<Self>) -> Div {
        let filter = self.active.remote.filter.trim().to_string();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(PRIMARY_SOFT))
                    .child(
                        render_icon(UiIcon::Search, IconSlot::Custom(26.)).text_color(rgb(PRIMARY)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(format!("没有找到「{filter}」")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("试试其他关键词，或打开搜索框右侧的「包含子文件夹」搜索子文件夹。"),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "filter-clear",
                UiIcon::Close,
                "清除搜索",
                false,
                move |this, window, cx| {
                    cancel_slot_search(&mut this.active);
                    this.active
                        .remote_ui
                        .filter_input
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.active.remote.set_filter("");
                    cx.notify();
                },
            )))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child(match_count(&self.active.remote)),
            )
    }

    fn render_list_error_state(
        &self,
        error: &FsError,
        view: &Entity<AppShell>,
        _cx: &mut Context<Self>,
    ) -> Div {
        let (icon, tile_bg, tile_fg, title, subtitle): (UiIcon, u32, u32, String, String) =
            match error.kind() {
                FsErrorKind::PermissionDenied => (
                    UiIcon::Lock,
                    DANGER_BG,
                    DANGER,
                    "权限不足，无法读取此目录".to_string(),
                    "请检查该目录的权限设置，或返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotFound => (
                    UiIcon::FolderOpen,
                    ICON_TILE_BG,
                    ICON_TILE_FG,
                    "文件夹不存在".to_string(),
                    "该目录可能已被移动或删除，请返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotConnected | FsErrorKind::ConnectionLost => (
                    UiIcon::Alert,
                    WARNING_BG,
                    WARNING,
                    "连接已断开".to_string(),
                    "请重新连接后再试。".to_string(),
                ),
                _ => (
                    UiIcon::Warning,
                    WARNING_BG,
                    WARNING,
                    "无法读取此目录".to_string(),
                    error.user_message(),
                ),
            };
        let can_up = self.active.remote.can_up();
        let view_retry = view.clone();
        let retry = state_button(
            view.clone(),
            "error-retry",
            UiIcon::Refresh,
            "重试",
            true,
            |this, window, cx| this.remote_refresh(window, cx),
        );
        let up = if can_up {
            Some(state_button(
                view_retry.clone(),
                "error-up",
                UiIcon::Up,
                "上一级",
                false,
                |this, window, cx| this.remote_up(window, cx),
            ))
        } else {
            None
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(tile_bg))
                    .child(render_icon(icon, IconSlot::Custom(26.)).text_color(rgb(tile_fg))),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(subtitle),
            )
            .child(
                h_flex()
                    .mt(px(18.))
                    .gap(px(8.))
                    .child(retry)
                    .when_some(up, |el, up| el.child(up)),
            )
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("错误码与原始信息已写入日志（不含凭据）"),
            )
    }
}
