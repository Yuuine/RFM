//! Remote "详细信息" side panel: a fixture-free view over the current
//! selection (or current directory) with a 52 px entry icon, metadata rows,
//! copy-path and download actions.

use std::collections::BTreeSet;
use std::time::Instant;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::actions::RemoteToolbarAction;
use crate::app::AppShell;
use crate::config::{
    DEFAULT_DETAILS_WIDTH, MAX_DETAILS_WIDTH, MIN_DETAILS_WIDTH, PermissionFormat,
    sanitize_details_width,
};
use crate::sftp::{EntryKind, FsEntry, SearchHit};
use crate::ui::components::icon_btn;
use crate::ui::icons::{IconSlot, UiIcon, entry_icon, entry_type_label, icon as render_icon};
use crate::ui::remote::files::{
    format_entry_mode, format_entry_modified, format_entry_size, format_size_bytes,
};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::{BORDER, TEXT, TEXT_DISABLED, WHITE, nav_width};

/// Logical list width kept free beside the details panel whenever the window
/// is wide enough to also fit the panel's minimum width.
const DETAILS_LIST_MIN_WIDTH: f32 = 540.0;
/// Sub-pixel tolerance for treating a pointer drag as a real width change.
const DETAILS_WIDTH_EPSILON: f32 = 0.5;
/// Tolerance for deciding whether the window changed size during a drag.
const DETAILS_VIEWPORT_EPSILON: f32 = 0.01;
/// Width of the hairline drawn by the resize handle at the panel's left edge.
const DETAILS_DIVIDER_WIDTH: f32 = 1.0;
/// Full-height resize hot zone starting at the panel's left edge.
const DETAILS_RESIZE_HANDLE_WIDTH: f32 = 7.0;
const DETAILS_RESIZE_HOVER_BG: u32 = 0x8BB8F426;
const DETAILS_BG: u32 = 0xFBFCFE;
const DETAILS_BORDER: u32 = 0xE4E8EF;
const DETAILS_LABEL_TEXT: u32 = 0x718098;
const DETAILS_ICON_TEXT: u32 = 0x536177;
const DETAILS_ICON_HOVER_BG: u32 = 0xF1F4F8;
const DETAILS_BUTTON_HOVER_BG: u32 = 0xF2F7FC;
const DETAILS_BUTTON_ACTIVE_BG: u32 = 0xE7F0F9;
const DETAILS_PADDING_X: f32 = 18.0;
const DETAILS_PADDING_TOP: f32 = 12.0;
const DETAILS_PADDING_BOTTOM: f32 = 15.0;
const DETAILS_LABEL_WIDTH: f32 = 56.0;
const DETAILS_COLUMN_GAP: f32 = 8.0;
const DETAILS_ROW_GAP: f32 = 13.0;
const DETAILS_ICON_SIZE: f32 = 52.0;
const DETAILS_ACTION_HEIGHT: f32 = 32.0;
/// Recursive-search hits never fetch link targets; Enter only locates the
/// hit in the file list, so the hint must not promise the target is readable.
const SEARCH_LINK_TARGET_HINT: &str = "回车定位后查看";

#[derive(Clone, Debug, PartialEq, Eq)]
struct DetailsRow {
    label: &'static str,
    value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DetailsModel {
    heading: String,
    icon_kind: EntryKind,
    icon_name: String,
    rows: Vec<DetailsRow>,
    selected_count: usize,
}

impl DetailsModel {
    #[cfg(test)]
    fn row(&self, label: &str) -> Option<&str> {
        self.rows
            .iter()
            .find(|row| row.label == label)
            .map(|row| row.value.as_str())
    }
}

/// The single copy entry rendered for a details model: models with a path row
/// use the icon beside the path, while multi-selection models without a path
/// row use one batch copy button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DetailsCopyEntry {
    PathIcon,
    MultiButton,
}

impl DetailsCopyEntry {
    fn for_model(model: &DetailsModel) -> Self {
        if model.rows.iter().any(|row| row.label == "路径") {
            Self::PathIcon
        } else {
            Self::MultiButton
        }
    }

    fn tooltip(self, model: &DetailsModel) -> &'static str {
        match self {
            Self::PathIcon if model.selected_count == 0 => "复制当前目录路径",
            Self::PathIcon => "复制选中路径 (Ctrl+Shift+C)",
            Self::MultiButton => "复制所选路径 (Ctrl+Shift+C)",
        }
    }

    fn button_label(self) -> Option<&'static str> {
        match self {
            Self::PathIcon => None,
            Self::MultiButton => Some("复制"),
        }
    }
}

/// Label column width; grows with the font level so four-character labels
/// (修改时间 / 链接目标) stay on one line at 16–17 px.
fn details_label_width(scale: f32) -> f32 {
    DETAILS_LABEL_WIDTH * scale.max(1.0)
}

/// Temporary drag state for the details panel's left-edge resize handle.
/// Stored on the active tab's `RemoteUi` and cleared when the drag ends; only
/// the settled width is ever persisted to settings.
#[derive(Debug, Clone, Copy)]
pub(super) struct DetailsResize {
    start_x: f32,
    start_width: f32,
    width: f32,
    start_viewport_width: f32,
}

impl DetailsResize {
    fn begin(start_x: f32, start_width: f32, start_viewport_width: f32) -> Self {
        let start_x = if start_x.is_finite() { start_x } else { 0.0 };
        let start_width = if start_width.is_finite() && start_width >= 0.0 {
            start_width
        } else {
            0.0
        };
        let start_viewport_width = if start_viewport_width.is_finite() {
            start_viewport_width
        } else {
            0.0
        };
        Self {
            start_x,
            start_width,
            width: start_width,
            start_viewport_width,
        }
    }

    fn viewport_changed(self, viewport_width: f32) -> bool {
        !viewport_width.is_finite()
            || (viewport_width - self.start_viewport_width).abs() > DETAILS_VIEWPORT_EPSILON
    }

    fn dragged_width(self, pointer_x: f32, viewport_width: f32) -> f32 {
        if !pointer_x.is_finite() {
            return self.width;
        }
        let raw_width = self.start_width + (self.start_x - pointer_x);
        clamp_dragged_details_width(raw_width, viewport_width)
    }

    fn drag_target(self, pointer_x: f32, viewport_width: f32) -> Option<f32> {
        if self.viewport_changed(viewport_width) {
            None
        } else {
            Some(self.dragged_width(pointer_x, viewport_width))
        }
    }

    fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    fn changed(self) -> bool {
        (self.width - self.start_width).abs() > DETAILS_WIDTH_EPSILON
    }

    fn release_width(self, viewport_width: f32) -> Option<f32> {
        if self.viewport_changed(viewport_width) || !self.changed() {
            None
        } else {
            Some(self.width)
        }
    }
}

/// Empty drag payload that keeps pointer moves flowing to the resize handle
/// after the cursor leaves its hot zone.
#[derive(Clone)]
struct DetailsResizeDrag;

impl Render for DetailsResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn details_main_width(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() {
        return 0.0;
    }
    (viewport_width - nav_width(viewport_width)).max(0.0)
}

/// Allowed width interval for the current window. Keeping the 540 px list is
/// enforced whenever it can coexist with the panel minimum; below that the
/// panel stays at its minimum (or the whole main area if even smaller) so the
/// remaining space still goes to the list, and the maximum never jumps.
/// `min <= max` always holds so even a near-zero viewport can never panic in
/// `f32::clamp`.
fn details_width_bounds(viewport_width: f32) -> (f32, f32) {
    let main_width = details_main_width(viewport_width);
    let max_width = if main_width >= DETAILS_LIST_MIN_WIDTH + MIN_DETAILS_WIDTH {
        (main_width - DETAILS_LIST_MIN_WIDTH).min(MAX_DETAILS_WIDTH)
    } else {
        MIN_DETAILS_WIDTH.min(main_width)
    };
    let max_width = max_width.max(0.0);
    let min_width = MIN_DETAILS_WIDTH.min(max_width);
    (min_width, max_width)
}

fn fit_details_width(preferred_width: f32, viewport_width: f32) -> f32 {
    let preferred = sanitize_details_width(preferred_width);
    let (min_width, max_width) = details_width_bounds(viewport_width);
    preferred.clamp(min_width, max_width)
}

fn clamp_dragged_details_width(width: f32, viewport_width: f32) -> f32 {
    if !width.is_finite() {
        return fit_details_width(DEFAULT_DETAILS_WIDTH, viewport_width);
    }
    let (min_width, max_width) = details_width_bounds(viewport_width);
    width.clamp(min_width, max_width)
}

fn resolve_details_width(
    details_open: bool,
    resize: Option<DetailsResize>,
    configured_width: f32,
    viewport_width: f32,
) -> f32 {
    if !details_open {
        return 0.0;
    }
    let preferred_width = match resize {
        Some(resize) if !resize.viewport_changed(viewport_width) => resize.width,
        _ => configured_width,
    };
    fit_details_width(preferred_width, viewport_width)
}

fn directory_display_name(cwd: &str, home: &str) -> String {
    let cwd = if cwd == "/" {
        "/"
    } else {
        cwd.trim_end_matches('/')
    };
    let home = if home == "/" {
        "/"
    } else {
        home.trim_end_matches('/')
    };
    if !home.is_empty() && home != "/" && cwd == home {
        return "主目录".to_string();
    }
    if cwd.is_empty() || cwd == "/" {
        return "根目录".to_string();
    }
    cwd.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or("根目录")
        .to_string()
}

/// Shared inputs for one details render. Kept by reference so the render path
/// does not clone any selected entry or search hit.
#[derive(Clone, Copy)]
struct DetailsInput<'a> {
    cwd: &'a str,
    home: &'a str,
    show_permission: bool,
    permission_format: PermissionFormat,
    offset_secs: i64,
    search_mode: bool,
}

#[cfg(test)]
impl<'a> DetailsInput<'a> {
    fn new(cwd: &'a str) -> Self {
        Self {
            cwd,
            home: "/home/user",
            show_permission: true,
            permission_format: PermissionFormat::Rwx,
            offset_secs: 0,
            search_mode: false,
        }
    }
}

/// One-pass scalar aggregation over selected entry references. The selected
/// rows themselves are never cloned; only the final display model allocates.
#[derive(Default)]
struct DetailsAccumulator<'a> {
    count: usize,
    first: Option<&'a FsEntry>,
    dirs: usize,
    files: usize,
    links: usize,
    others: usize,
    known_file_bytes: u64,
    known_file_count: usize,
}

impl<'a> DetailsAccumulator<'a> {
    fn push(&mut self, entry: &'a FsEntry) {
        if self.first.is_none() {
            self.first = Some(entry);
        }
        self.count += 1;
        match entry.kind {
            EntryKind::Directory => self.dirs += 1,
            EntryKind::File => {
                self.files += 1;
                if let Some(size) = entry.size {
                    self.known_file_bytes = self.known_file_bytes.saturating_add(size);
                    self.known_file_count += 1;
                }
            }
            EntryKind::Symlink => self.links += 1,
            EntryKind::Other => self.others += 1,
        }
    }

    fn finish(self, input: DetailsInput<'_>) -> DetailsModel {
        if self.count == 0 {
            return empty_details(input);
        }
        let Some(first) = self.first else {
            return empty_details(input);
        };
        if self.count == 1 {
            return single_details(first, input);
        }
        multi_details(first, self)
    }
}

/// Builds the metadata model without touching the network or cloning the
/// selected rows: recursive-search hits come from `search_visible`, normal
/// selections from `visible`, both filtered by the shared selection set. An
/// empty selection returns the current directory without scanning either
/// list.
fn build_details_from_visible(
    selection: &BTreeSet<String>,
    visible: &[FsEntry],
    search_visible: &[SearchHit],
    input: DetailsInput<'_>,
) -> DetailsModel {
    if selection.is_empty() {
        return DetailsAccumulator::default().finish(input);
    }
    let mut acc = DetailsAccumulator::default();
    if input.search_mode {
        for hit in search_visible {
            if selection.contains(&hit.entry.path) {
                acc.push(&hit.entry);
            }
        }
    } else {
        for entry in visible {
            if selection.contains(&entry.path) {
                acc.push(entry);
            }
        }
    }
    acc.finish(input)
}

fn empty_details(input: DetailsInput<'_>) -> DetailsModel {
    let heading = directory_display_name(input.cwd, input.home);
    let rows = vec![
        DetailsRow {
            label: "类型",
            value: "文件夹".to_string(),
        },
        DetailsRow {
            label: "路径",
            value: input.cwd.to_string(),
        },
    ];
    DetailsModel {
        icon_kind: EntryKind::Directory,
        icon_name: heading.clone(),
        heading,
        rows,
        selected_count: 0,
    }
}

fn single_details(entry: &FsEntry, input: DetailsInput<'_>) -> DetailsModel {
    let mut rows = Vec::with_capacity(6);
    rows.push(DetailsRow {
        label: "类型",
        value: entry_type_label(entry.kind, &entry.name).to_string(),
    });
    if entry.kind != EntryKind::Directory {
        rows.push(DetailsRow {
            label: "大小",
            value: format_entry_size(entry),
        });
    }
    rows.push(DetailsRow {
        label: "修改时间",
        value: format_entry_modified(entry, input.offset_secs),
    });
    if input.show_permission {
        rows.push(DetailsRow {
            label: "权限",
            value: format_permission_detail(entry, input.permission_format),
        });
    }
    rows.push(DetailsRow {
        label: "路径",
        value: entry.path.clone(),
    });
    if entry.kind == EntryKind::Symlink {
        let target = match entry
            .symlink_target
            .as_deref()
            .filter(|target| !target.is_empty())
        {
            Some(target) => target.to_string(),
            None if input.search_mode => SEARCH_LINK_TARGET_HINT.to_string(),
            None => "—".to_string(),
        };
        rows.push(DetailsRow {
            label: "链接目标",
            value: target,
        });
    }
    DetailsModel {
        heading: entry.name.clone(),
        icon_kind: entry.kind,
        icon_name: entry.name.clone(),
        rows,
        selected_count: 1,
    }
}

fn multi_details(first: &FsEntry, acc: DetailsAccumulator<'_>) -> DetailsModel {
    let mut rows = Vec::with_capacity(6);
    rows.push(DetailsRow {
        label: "已选",
        value: format!("{} 项", acc.count),
    });
    rows.push(DetailsRow {
        label: "文件夹",
        value: acc.dirs.to_string(),
    });
    rows.push(DetailsRow {
        label: "文件",
        value: acc.files.to_string(),
    });
    if acc.links > 0 {
        rows.push(DetailsRow {
            label: "符号链接",
            value: acc.links.to_string(),
        });
    }
    if acc.others > 0 {
        rows.push(DetailsRow {
            label: "其他",
            value: acc.others.to_string(),
        });
    }
    if acc.files > 0 {
        rows.push(DetailsRow {
            label: "大小",
            value: if acc.known_file_count > 0 {
                format_size_bytes(acc.known_file_bytes)
            } else {
                "—".to_string()
            },
        });
    }
    DetailsModel {
        heading: format!("{} 个项目", acc.count),
        icon_kind: first.kind,
        icon_name: first.name.clone(),
        rows,
        selected_count: acc.count,
    }
}

/// Permission value in the user's preferred format plus a short readable
/// explanation; a missing mode stays an em dash with no invented meaning.
fn format_permission_detail(entry: &FsEntry, format: PermissionFormat) -> String {
    let Some(mode) = entry.mode else {
        return "—".to_string();
    };
    format!(
        "{}（{}）",
        format_entry_mode(entry, format),
        permission_meaning(mode)
    )
}

fn permission_meaning(mode: u32) -> String {
    let bits = mode & 0o7777;
    let mut parts = vec![
        permission_class_meaning("属主", (bits >> 6) & 0o7),
        permission_class_meaning("组", (bits >> 3) & 0o7),
        permission_class_meaning("其他", bits & 0o7),
    ];
    if bits & 0o4000 != 0 {
        parts.push("setuid".to_string());
    }
    if bits & 0o2000 != 0 {
        parts.push("setgid".to_string());
    }
    if bits & 0o1000 != 0 {
        parts.push("sticky".to_string());
    }
    parts.join("，")
}

fn permission_class_meaning(prefix: &str, bits: u32) -> String {
    let mut actions = String::new();
    if bits & 0o4 != 0 {
        actions.push('读');
    }
    if bits & 0o2 != 0 {
        actions.push('写');
    }
    if bits & 0o1 != 0 {
        actions.push_str("执行");
    }
    if actions.is_empty() {
        format!("{prefix}无权限")
    } else {
        format!("{prefix}可{actions}")
    }
}

impl AppShell {
    /// Toggling/closing the panel stays inert while reconnect covers the
    /// workspace or a menu/modal layer owns input. Editing focus is preserved
    /// by [`AppShell::set_remote_details_open`] itself, so an inline rename
    /// or path edit can keep its uncommitted text while the panel toggles.
    pub(super) fn details_toggle_locked(&self) -> bool {
        self.active.ui.reconnect.is_some()
            || self.active.menu.is_some()
            || self.active.dialog.is_some()
            || self.active.ui.host_key.is_some()
            || self.active.delete_confirm.is_some()
            || self.active.remote_delete.is_some()
            || self.active.paste_confirm.is_some()
            || self.pending_close_confirm.is_some()
            || self.active.transfer_snapshot.pending_conflict.is_some()
            || self.log_console.filter_menu_open
            || self.active.remote_ui.file_dialog_pending
    }

    /// Panel-side copy/download also stay inert while an inline editor or
    /// path edit owns unsaved text, so those actions cannot dismiss it.
    fn details_actions_locked(&self) -> bool {
        self.details_toggle_locked()
            || self.active.remote.inline_edit.is_some()
            || self.active.remote_ui.inline_input.is_some()
            || self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some()
            || self.active.remote_ui.path_editing
    }

    /// Current logical width of the active tab's details panel. A closed
    /// panel takes no space; while dragging, the temporary width takes
    /// priority over the shared preference, and the viewport always limits the
    /// result (preserving at least 540 px for the list when feasible).
    pub(super) fn remote_details_width(&self, viewport_width: f32) -> f32 {
        resolve_details_width(
            self.active.remote_ui.details_open,
            self.active.remote_ui.details_resize,
            self.settings.settings().details_width,
            viewport_width,
        )
    }

    fn begin_details_resize(
        &mut self,
        pointer_x: f32,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) {
        if !self.active.remote_ui.details_open || self.details_toggle_locked() {
            return;
        }
        let width = self.remote_details_width(viewport_width);
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        self.active.remote_ui.details_resize =
            Some(DetailsResize::begin(pointer_x, width, viewport_width));
        cx.notify();
    }

    fn drag_details_resize_to(
        &mut self,
        pointer_x: f32,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = self.active.remote_ui.details_resize else {
            return;
        };
        let Some(target) = origin.drag_target(pointer_x, viewport_width) else {
            // The window was resized mid-drag: cancel this gesture without
            // persisting a value derived from the old viewport.
            self.active.remote_ui.details_resize = None;
            cx.notify();
            return;
        };
        if (target - origin.width).abs() > DETAILS_WIDTH_EPSILON {
            self.active.remote_ui.details_resize = Some(origin.with_width(target));
            cx.notify();
        }
    }

    fn finish_details_resize(&mut self, viewport_width: f32, cx: &mut Context<Self>) {
        let Some(origin) = self.active.remote_ui.details_resize.take() else {
            return;
        };
        if self.active.remote_ui.details_open
            && let Some(width) = origin.release_width(viewport_width)
        {
            self.persist_details_width(width, cx);
        } else {
            cx.notify();
        }
    }

    fn reset_details_width(&mut self, cx: &mut Context<Self>) {
        if !self.active.remote_ui.details_open || self.details_toggle_locked() {
            return;
        }
        self.active.remote_ui.details_resize = None;
        if self.settings.settings().details_width != DEFAULT_DETAILS_WIDTH {
            self.persist_details_width(DEFAULT_DETAILS_WIDTH, cx);
        } else {
            cx.notify();
        }
    }

    fn persist_details_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = sanitize_details_width(width);
        if let Err(error) = self
            .settings
            .update(|settings| settings.details_width = width)
        {
            // Persisting preferences must never block the UI; surface once as
            // a non-fatal toast.
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    fn copy_details_path(&mut self, cx: &mut Context<Self>) {
        if self.details_actions_locked() {
            return;
        }
        let cwd = self.active.remote.path.clone();
        self.copy_remote_path(Some(&cwd), cx);
    }

    fn download_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.details_actions_locked() {
            return;
        }
        self.on_remote_toolbar(RemoteToolbarAction::Download, window, cx);
    }

    fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.details_toggle_locked() {
            return;
        }
        self.set_remote_details_open(false, window, cx);
    }

    /// Renders the resizable details sidebar under the toolbar, beside the
    /// list. The hairline divider is drawn by the resize handle starting at
    /// the panel's outer left edge (left 0, full 7 px hot zone); the content
    /// reserves the same 1 px so it neither overlaps the divider nor the list
    /// scrollbar beside the panel.
    pub(super) fn render_remote_details(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let resizing = self
            .active
            .remote_ui
            .details_resize
            .is_some_and(|resize| !resize.viewport_changed(viewport_width));
        let (show_permission, permission_format) = {
            let settings = self.settings.settings();
            (settings.show_permission_column, settings.permission_format)
        };
        let recursive = self.recursive_search_active();
        let model = build_details_from_visible(
            &self.active.remote.selection,
            &self.active.remote.visible,
            &self.active.search.visible[..],
            DetailsInput {
                cwd: &self.active.remote.path,
                home: &self.active.remote.home_dir,
                show_permission,
                permission_format,
                offset_secs: crate::ui::shell::time::local_offset_secs(),
                search_mode: recursive,
            },
        );
        let toggle_locked = self.details_toggle_locked();
        let actions_locked = self.details_actions_locked();
        let copy_enabled = !actions_locked;
        let download_enabled = !actions_locked && model.selected_count > 0;
        let copy_entry = DetailsCopyEntry::for_model(&model);
        let has_actions = copy_entry.button_label().is_some() || model.selected_count > 0;

        let close_view = view.clone();
        let close_button = icon_btn(
            "remote-details-close",
            UiIcon::Close,
            32.,
            IconSlot::Toolbar,
            if toggle_locked {
                TEXT_DISABLED
            } else {
                DETAILS_ICON_TEXT
            },
            DETAILS_ICON_HOVER_BG,
        )
        .on_click(move |_, window, cx| {
            close_view.update(cx, |this, cx| this.close_details(window, cx));
        })
        .tooltip(|window, cx| Tooltip::new("关闭详情").build(window, cx));

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child("详细信息"),
            )
            .child(close_button);

        let big_icon = div()
            .w_full()
            .flex()
            .justify_center()
            .my(px(8.))
            .child(entry_icon(
                model.icon_kind,
                &model.icon_name,
                DETAILS_ICON_SIZE,
            ));

        let heading_tooltip = model.heading.clone();
        let heading = div()
            .id("remote-details-heading")
            .w_full()
            .min_w_0()
            .text_center()
            .text_size(font_px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(font_px(18.))
            .text_color(rgb(TEXT))
            .child(model.heading.clone())
            .tooltip(move |window, cx| Tooltip::new(heading_tooltip.clone()).build(window, cx));

        let label_width = details_label_width(current_scale());
        let copy_tooltip = copy_entry.tooltip(&model);
        let view_for_rows = view.clone();
        let row_text_size = font_px(13.);
        let row_line_height = font_px(18.);
        let rows = model.rows.iter().map(|row| {
            let mut dd = h_flex().flex_1().min_w_0().items_start().gap(px(4.));
            if row.label == "路径" && copy_entry == DetailsCopyEntry::PathIcon {
                dd = dd.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(row_text_size)
                        .line_height(row_line_height)
                        .text_color(rgb(TEXT))
                        .child(row.value.clone()),
                );
                let copy_view = view_for_rows.clone();
                let copy_icon_color = if copy_enabled {
                    DETAILS_ICON_TEXT
                } else {
                    TEXT_DISABLED
                };
                let copy_icon = h_flex()
                    .id("remote-details-path-copy")
                    .size(px(24.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .occlude()
                    .child(
                        render_icon(UiIcon::Copy, IconSlot::Inline)
                            .text_color(rgb(copy_icon_color)),
                    );
                let copy_icon = if copy_enabled {
                    copy_icon
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(DETAILS_ICON_HOVER_BG)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _window, cx| {
                            copy_view.update(cx, |this, cx| this.copy_details_path(cx));
                        })
                } else {
                    copy_icon
                };
                let tooltip = copy_tooltip;
                let copy_icon =
                    copy_icon.tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx));
                dd = dd.child(copy_icon);
            } else {
                dd = dd.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(row_text_size)
                        .line_height(row_line_height)
                        .text_color(rgb(TEXT))
                        .child(row.value.clone()),
                );
            }
            h_flex()
                .w_full()
                .items_start()
                .gap(px(DETAILS_COLUMN_GAP))
                .child(
                    div()
                        .w(px(label_width))
                        .flex_shrink_0()
                        .text_size(row_text_size)
                        .line_height(row_line_height)
                        .text_color(rgb(DETAILS_LABEL_TEXT))
                        .child(row.label),
                )
                .child(dd)
        });
        let props = v_flex()
            .w_full()
            .min_w_0()
            .mt(px(20.))
            .mb(px(if has_actions { 10. } else { 0. }))
            .gap(px(DETAILS_ROW_GAP))
            .children(rows);

        let copy_button = copy_entry.button_label().map(|label| {
            let copy_view = view.clone();
            let copy_button = details_action_button(
                "remote-details-copy-path",
                label,
                UiIcon::Copy,
                copy_enabled,
            );
            let copy_button = if copy_enabled {
                copy_button
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(DETAILS_BUTTON_HOVER_BG)))
                    .active(|s| s.bg(rgb(DETAILS_BUTTON_ACTIVE_BG)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _window, cx| {
                        copy_view.update(cx, |this, cx| this.copy_details_path(cx));
                    })
            } else {
                copy_button
            };
            let tooltip = copy_tooltip;
            copy_button.tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        });

        let download_button = if model.selected_count > 0 {
            let download_view = view.clone();
            let button = details_action_button(
                "remote-details-download",
                "下载",
                UiIcon::Download,
                download_enabled,
            );
            let button = if download_enabled {
                button
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(DETAILS_BUTTON_HOVER_BG)))
                    .active(|s| s.bg(rgb(DETAILS_BUTTON_ACTIVE_BG)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        download_view.update(cx, |this, cx| this.download_details(window, cx));
                    })
            } else {
                button
            };
            Some(button.tooltip(|window, cx| Tooltip::new("下载 (Ctrl+D)").build(window, cx)))
        } else {
            None
        };

        let actions = v_flex()
            .w_full()
            .gap(px(6.))
            .when_some(copy_button, |el, button| el.child(button))
            .when_some(download_button, |el, button| el.child(button));

        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .pl(px(DETAILS_PADDING_X + DETAILS_DIVIDER_WIDTH))
            .pr(px(DETAILS_PADDING_X))
            .pt(px(DETAILS_PADDING_TOP))
            .pb(px(DETAILS_PADDING_BOTTOM))
            .child(header)
            .child(big_icon)
            .child(heading)
            .child(props);
        if has_actions {
            content = content.child(actions);
        }

        let details_scroll = v_flex()
            .id("remote-details-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(content);

        let resize_view_down = view.clone();
        let resize_view_up = view.clone();
        let resize_view_up_out = view.clone();
        let resize_view_reset = view.clone();
        let resize_handle = h_flex()
            .id("remote-details-resize-handle")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(0.))
            .w(px(DETAILS_RESIZE_HANDLE_WIDTH))
            .items_start()
            .block_mouse_except_scroll()
            .cursor_ew_resize()
            .hover(|style| style.bg(rgba(DETAILS_RESIZE_HOVER_BG)))
            .when(resizing, |el| el.bg(rgba(DETAILS_RESIZE_HOVER_BG)))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                let pointer_x = f32::from(event.position.x);
                let viewport_width = f32::from(window.viewport_size().width);
                resize_view_down.update(cx, |this, cx| {
                    this.begin_details_resize(pointer_x, viewport_width, cx);
                });
            })
            .on_drag(DetailsResizeDrag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<DetailsResizeDrag>, window, cx| {
                    let viewport_width = f32::from(window.viewport_size().width);
                    this.drag_details_resize_to(
                        f32::from(event.event.position.x),
                        viewport_width,
                        cx,
                    );
                },
            ))
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                let viewport_width = f32::from(window.viewport_size().width);
                resize_view_up.update(cx, |this, cx| {
                    this.finish_details_resize(viewport_width, cx);
                });
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                let viewport_width = f32::from(window.viewport_size().width);
                resize_view_up_out.update(cx, |this, cx| {
                    this.finish_details_resize(viewport_width, cx);
                });
            })
            .on_click(move |event: &ClickEvent, _window, cx| {
                let double_click =
                    matches!(event, ClickEvent::Mouse(mouse) if mouse.down.click_count >= 2);
                if double_click {
                    resize_view_reset.update(cx, |this, cx| this.reset_details_width(cx));
                }
            })
            .child(
                div()
                    .w(px(DETAILS_DIVIDER_WIDTH))
                    .h_full()
                    .flex_shrink_0()
                    .bg(rgb(DETAILS_BORDER)),
            );

        v_flex()
            .id("remote-details")
            .relative()
            .w(px(details_width))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .overflow_hidden()
            .occlude()
            .bg(rgb(DETAILS_BG))
            .child(details_scroll)
            .child(resize_handle)
            .into_any_element()
    }
}

fn details_action_button(
    id: &'static str,
    label: &'static str,
    icon: UiIcon,
    enabled: bool,
) -> Stateful<Div> {
    let text_color = if enabled { TEXT } else { TEXT_DISABLED };
    let icon_color = if enabled {
        DETAILS_ICON_TEXT
    } else {
        TEXT_DISABLED
    };
    h_flex()
        .id(id)
        .w_full()
        .h(px(DETAILS_ACTION_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(8.))
        .occlude()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(BORDER))
        .child(render_icon(icon, IconSlot::Menu).text_color(rgb(icon_color)))
        .child(
            div()
                .text_size(font_px(13.))
                .font_weight(FontWeight::MEDIUM)
                .line_height(font_px(18.))
                .text_color(rgb(text_color))
                .whitespace_nowrap()
                .child(label),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{
        DETAILS_COLUMN_GAP, DETAILS_DIVIDER_WIDTH, DETAILS_LABEL_WIDTH, DETAILS_PADDING_X,
        DETAILS_RESIZE_HANDLE_WIDTH, DetailsCopyEntry, DetailsInput, DetailsModel, DetailsResize,
        SEARCH_LINK_TARGET_HINT, build_details_from_visible, details_label_width,
        details_width_bounds, fit_details_width, resolve_details_width,
    };
    use crate::config::{
        DEFAULT_DETAILS_WIDTH, MAX_DETAILS_WIDTH, MIN_DETAILS_WIDTH, PermissionFormat,
    };
    use crate::sftp::{EntryKind, FsEntry, SearchHit};
    use crate::ui::style::palette::nav_width;

    fn entry(name: &str, path: &str, kind: EntryKind) -> FsEntry {
        FsEntry {
            name: name.to_string(),
            path: path.to_string(),
            kind,
            size: None,
            modified: None,
            mode: None,
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        }
    }

    fn file(name: &str, path: &str, size: Option<u64>) -> FsEntry {
        let mut entry = entry(name, path, EntryKind::File);
        entry.size = size;
        entry
    }

    fn search_hit(entry: FsEntry, relative_dir: &str) -> SearchHit {
        SearchHit {
            entry,
            relative_dir: relative_dir.to_string(),
        }
    }

    /// Selects every slice entry in order and runs the production streaming
    /// path over the normal visible-row source.
    fn model_for(entries: &[FsEntry], input: DetailsInput<'_>) -> DetailsModel {
        let selection: BTreeSet<String> = entries.iter().map(|entry| entry.path.clone()).collect();
        build_details_from_visible(&selection, entries, &[], input)
    }

    #[test]
    fn details_width_matches_design_and_fits_1040_large_font() {
        assert_eq!(DEFAULT_DETAILS_WIDTH, 242.0);
        let width = fit_details_width(DEFAULT_DETAILS_WIDTH, 1040.0);
        assert_eq!(width, DEFAULT_DETAILS_WIDTH);
        let nav = nav_width(1040.0);
        assert_eq!(nav, 177.0);
        assert_eq!(1040.0 - nav - width, 621.0);
        let inner = width - DETAILS_PADDING_X * 2.0 - DETAILS_DIVIDER_WIDTH;
        let label = details_label_width(17.0 / 14.0);
        assert!(label > DETAILS_LABEL_WIDTH);
        assert!(inner - label - DETAILS_COLUMN_GAP >= 120.0);
        assert_eq!(DETAILS_DIVIDER_WIDTH, 1.0);
        assert!((6.0..=8.0).contains(&DETAILS_RESIZE_HANDLE_WIDTH));

        let min_inner = MIN_DETAILS_WIDTH - DETAILS_PADDING_X * 2.0 - DETAILS_DIVIDER_WIDTH;
        assert!(min_inner - label - DETAILS_COLUMN_GAP >= 100.0);
    }

    #[test]
    fn details_width_resolution_prefers_drag_then_config_and_fits_window() {
        assert_eq!(
            resolve_details_width(false, None, MIN_DETAILS_WIDTH, 1120.0),
            0.0
        );
        let dragged = DetailsResize::begin(300.0, 318.0, 1120.0);
        assert_eq!(
            resolve_details_width(false, Some(dragged), DEFAULT_DETAILS_WIDTH, 1120.0),
            0.0
        );

        assert_eq!(
            resolve_details_width(true, None, DEFAULT_DETAILS_WIDTH, 1120.0),
            242.0
        );
        assert_eq!(
            resolve_details_width(true, None, DEFAULT_DETAILS_WIDTH, 1080.0),
            242.0
        );
        assert_eq!(
            resolve_details_width(true, None, DEFAULT_DETAILS_WIDTH, 1040.0),
            242.0
        );
        assert_eq!(
            resolve_details_width(true, Some(dragged), DEFAULT_DETAILS_WIDTH, 1120.0),
            318.0
        );
        assert_eq!(
            resolve_details_width(true, Some(dragged), MIN_DETAILS_WIDTH, 1120.0),
            318.0
        );

        assert_eq!(
            fit_details_width(MIN_DETAILS_WIDTH - 30.0, 1400.0),
            MIN_DETAILS_WIDTH
        );
        assert_eq!(
            fit_details_width(MAX_DETAILS_WIDTH + 90.0, 1400.0),
            MAX_DETAILS_WIDTH
        );
        assert_eq!(fit_details_width(f32::NAN, 1400.0), DEFAULT_DETAILS_WIDTH);
        assert_eq!(fit_details_width(0.0, 1400.0), DEFAULT_DETAILS_WIDTH);
    }

    #[test]
    fn details_width_bounds_stay_continuous_below_main_760() {
        // 937 - 177 = 760 main px; just below, the maximum must stay at the
        // panel minimum instead of jumping to MAX_DETAILS_WIDTH.
        assert_eq!(details_width_bounds(937.0), (220.0, 220.0));
        assert_eq!(details_width_bounds(936.0), (220.0, 220.0));
        assert_eq!(fit_details_width(MAX_DETAILS_WIDTH, 936.0), 220.0);
        assert_eq!(fit_details_width(MAX_DETAILS_WIDTH, 900.0), 220.0);
        assert_eq!(fit_details_width(DEFAULT_DETAILS_WIDTH, 900.0), 220.0);

        // Once the panel minimum itself no longer fits, both bounds shrink
        // with the main area and the list still keeps the remaining space.
        assert_eq!(details_width_bounds(396.0), (219.0, 219.0));
        assert_eq!(fit_details_width(DEFAULT_DETAILS_WIDTH, 396.0), 219.0);
        assert_eq!(details_width_bounds(300.0), (123.0, 123.0));
        assert_eq!(fit_details_width(MAX_DETAILS_WIDTH, 300.0), 123.0);
    }

    #[test]
    fn details_width_preserves_list_when_feasible_and_restores_preference() {
        let panel_1120 = resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1120.0);
        assert_eq!(panel_1120, 384.0);
        assert_eq!(1120.0 - 196.0 - panel_1120, 540.0);

        let panel_1080 = resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1080.0);
        assert_eq!(panel_1080, 363.0);
        assert_eq!(1080.0 - 177.0 - panel_1080, 540.0);

        let panel_1040 = resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1040.0);
        assert_eq!(panel_1040, 323.0);
        assert_eq!(1040.0 - 177.0 - panel_1040, 540.0);

        // Below the feasible threshold the panel holds its minimum so the
        // list keeps the rest (900 - 177 - 220 = 503, not the old 243).
        let panel_900 = resolve_details_width(true, None, MAX_DETAILS_WIDTH, 900.0);
        assert_eq!(panel_900, 220.0);
        assert_eq!(900.0 - 177.0 - panel_900, 503.0);

        // Narrowing only clamps the visible width; widening restores the
        // stored preference without writing the clamped value back.
        assert_eq!(
            resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1216.0),
            MAX_DETAILS_WIDTH
        );
        assert_eq!(
            resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1500.0),
            MAX_DETAILS_WIDTH
        );
        assert_eq!(
            resolve_details_width(true, None, DEFAULT_DETAILS_WIDTH, 1040.0),
            DEFAULT_DETAILS_WIDTH
        );
    }

    #[test]
    fn details_width_handles_extreme_viewports_without_clamp_panic() {
        for viewport in [0.0, 1.0, 50.0, 177.0, 178.0, 300.0, -20.0, f32::NAN] {
            let width = fit_details_width(DEFAULT_DETAILS_WIDTH, viewport);
            assert!(width.is_finite(), "viewport {viewport}");
            assert!(width >= 0.0, "viewport {viewport}");
            let main = if viewport.is_finite() {
                (viewport - nav_width(viewport)).max(0.0)
            } else {
                0.0
            };
            assert!(
                width <= main + 0.001,
                "viewport {viewport}: {width} > {main}"
            );
        }
        assert_eq!(fit_details_width(MAX_DETAILS_WIDTH, 300.0), 123.0);
        assert_eq!(fit_details_width(DEFAULT_DETAILS_WIDTH, 177.0), 0.0);
        assert_eq!(fit_details_width(DEFAULT_DETAILS_WIDTH, f32::NAN), 0.0);
    }

    #[test]
    fn details_resize_drag_direction_uses_actual_width_and_ignores_noops() {
        let origin = DetailsResize::begin(500.0, DEFAULT_DETAILS_WIDTH, 1120.0);
        assert!(!origin.changed());
        assert_eq!(origin.release_width(1120.0), None);
        assert_eq!(origin.drag_target(500.0, 1120.0), Some(242.0));

        // Dragging left widens; dragging right narrows down to the minimum.
        let wider = origin.with_width(origin.drag_target(460.0, 1120.0).unwrap());
        assert_eq!(wider.width, 282.0);
        assert!(wider.changed());
        assert_eq!(wider.release_width(1120.0), Some(282.0));
        assert_eq!(origin.drag_target(512.0, 1120.0), Some(230.0));
        assert_eq!(origin.drag_target(530.0, 1120.0), Some(MIN_DETAILS_WIDTH));
        assert_eq!(origin.drag_target(700.0, 1120.0), Some(MIN_DETAILS_WIDTH));
        // Widening stops at the window/list limit, not the raw pointer delta.
        assert_eq!(origin.drag_target(0.0, 1120.0), Some(384.0));
        assert_eq!(origin.drag_target(0.0, 1500.0), None);
        let wide_origin = DetailsResize::begin(500.0, MAX_DETAILS_WIDTH, 1500.0);
        assert_eq!(
            wide_origin.drag_target(0.0, 1500.0),
            Some(MAX_DETAILS_WIDTH)
        );

        // Returning to the starting pointer leaves no effective change.
        let back = wider.with_width(wider.drag_target(500.0, 1120.0).unwrap());
        assert_eq!(back.width, DEFAULT_DETAILS_WIDTH);
        assert!(!back.changed());
        assert_eq!(back.release_width(1120.0), None);

        // At 1040 px a 480 px preference renders as 323 px. The drag starts
        // from that actual width, cannot widen past the list reserve, and
        // must not overwrite the stored preference with the clamped value.
        let actual_1040 = fit_details_width(MAX_DETAILS_WIDTH, 1040.0);
        assert_eq!(actual_1040, 323.0);
        let clamped_origin = DetailsResize::begin(500.0, actual_1040, 1040.0);
        let over_limit =
            clamped_origin.with_width(clamped_origin.drag_target(400.0, 1040.0).unwrap());
        assert_eq!(over_limit.width, 323.0);
        assert!(!over_limit.changed());
        assert_eq!(over_limit.release_width(1040.0), None);
        assert_eq!(
            resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1040.0),
            323.0
        );
        assert_eq!(
            resolve_details_width(true, None, MAX_DETAILS_WIDTH, 1500.0),
            MAX_DETAILS_WIDTH
        );

        let narrowed =
            clamped_origin.with_width(clamped_origin.drag_target(523.0, 1040.0).unwrap());
        assert_eq!(narrowed.width, 300.0);
        assert!(narrowed.changed());
        assert_eq!(narrowed.release_width(1040.0), Some(300.0));
    }

    #[test]
    fn details_resize_cancels_when_viewport_changes_mid_drag() {
        // 1400 px window dragged to 480, then shrunk to 1040 while held:
        // moving or releasing in the new viewport cancels without a write.
        let origin = DetailsResize::begin(500.0, DEFAULT_DETAILS_WIDTH, 1400.0);
        let widened = origin.with_width(origin.drag_target(260.0, 1400.0).unwrap());
        assert_eq!(widened.width, MAX_DETAILS_WIDTH);
        assert!(widened.changed());
        assert_eq!(widened.drag_target(259.0, 1040.0), None);
        assert_eq!(widened.release_width(1040.0), None);
        assert_eq!(
            resolve_details_width(true, Some(widened), MAX_DETAILS_WIDTH, 1040.0),
            323.0
        );
        assert_eq!(
            resolve_details_width(true, Some(widened), MAX_DETAILS_WIDTH, 1400.0),
            MAX_DETAILS_WIDTH
        );

        // Reverse: start at 1040 px (480 pref renders as 323), then enlarge
        // to 1400 while dragging; move and direct release both cancel.
        let narrow_origin = DetailsResize::begin(500.0, 323.0, 1040.0);
        let narrowed = narrow_origin.with_width(narrow_origin.drag_target(523.0, 1040.0).unwrap());
        assert_eq!(narrowed.width, 300.0);
        assert_eq!(narrowed.drag_target(524.0, 1400.0), None);
        assert_eq!(narrowed.release_width(1400.0), None);
        assert_eq!(
            resolve_details_width(true, Some(narrowed), MAX_DETAILS_WIDTH, 1400.0),
            MAX_DETAILS_WIDTH
        );

        // Static narrow window: click, limited-direction empty drag, and
        // inward effective shrink all behave independently of viewport moves.
        let static_origin = DetailsResize::begin(500.0, 323.0, 1040.0);
        assert_eq!(static_origin.release_width(1040.0), None);
        let empty_widen =
            static_origin.with_width(static_origin.drag_target(400.0, 1040.0).unwrap());
        assert_eq!(empty_widen.width, 323.0);
        assert!(!empty_widen.changed());
        assert_eq!(empty_widen.release_width(1040.0), None);
        let shrink = static_origin.with_width(static_origin.drag_target(523.0, 1040.0).unwrap());
        assert_eq!(shrink.width, 300.0);
        assert_eq!(shrink.release_width(1040.0), Some(300.0));
    }

    #[test]
    fn unselected_details_show_current_directory_for_copying() {
        let home = model_for(&[], DetailsInput::new("/home/user"));
        assert_eq!(home.heading, "主目录");
        assert_eq!(home.icon_kind, EntryKind::Directory);
        assert_eq!(home.icon_name, "主目录");
        assert_eq!(home.row("类型"), Some("文件夹"));
        assert_eq!(home.row("路径"), Some("/home/user"));
        assert_eq!(home.row("大小"), None);
        assert_eq!(home.row("修改时间"), None);
        assert_eq!(home.row("权限"), None);
        assert_eq!(home.selected_count, 0);

        let nested = model_for(&[], DetailsInput::new("/home/user/docs/"));
        assert_eq!(nested.heading, "docs");
        assert_eq!(nested.row("路径"), Some("/home/user/docs/"));

        let root = model_for(&[], DetailsInput::new("/"));
        assert_eq!(root.heading, "根目录");
        assert_eq!(root.row("路径"), Some("/"));
    }

    #[test]
    fn empty_selection_returns_cwd_without_scanning_visible_or_search_results() {
        let visible = [file("a.txt", "/home/user/work/a.txt", Some(10))];
        let hits = [search_hit(
            file("b.txt", "/home/user/work/sub/b.txt", Some(20)),
            "sub",
        )];
        let selection = BTreeSet::new();
        let input = DetailsInput {
            cwd: "/home/user/work",
            search_mode: true,
            ..DetailsInput::new("/home/user/work")
        };
        let model = build_details_from_visible(&selection, &visible, &hits, input);
        assert_eq!(model.selected_count, 0);
        assert_eq!(model.heading, "work");
        assert_eq!(model.icon_kind, EntryKind::Directory);
        assert_eq!(model.row("类型"), Some("文件夹"));
        assert_eq!(model.row("路径"), Some("/home/user/work"));
        assert_eq!(model.row("大小"), None);
        assert_eq!(model.row("修改时间"), None);
        assert_eq!(model.row("权限"), None);
    }

    #[test]
    fn single_file_details_include_full_path_permission_and_missing_values() {
        let mut main_rs = file("main.rs", "/srv/app/src/main.rs", Some(1536));
        main_rs.modified = Some(0);
        main_rs.mode = Some(0o100644);
        let model = model_for(&[main_rs], DetailsInput::new("/srv/app"));
        assert_eq!(model.heading, "main.rs");
        assert_eq!(model.icon_kind, EntryKind::File);
        assert_eq!(model.icon_name, "main.rs");
        assert_eq!(model.selected_count, 1);
        assert_eq!(model.row("类型"), Some("Rust 文件"));
        assert_eq!(model.row("大小"), Some("1.5 KB"));
        assert_eq!(model.row("修改时间"), Some("1970-01-01 00:00"));
        assert_eq!(
            model.row("权限"),
            Some("-rw-r--r--（属主可读写，组可读，其他可读）")
        );
        assert_eq!(model.row("路径"), Some("/srv/app/src/main.rs"));
        assert_eq!(model.row("链接目标"), None);

        let unknown = file("notes.txt", "/srv/app/notes.txt", None);
        let missing = model_for(
            &[unknown],
            DetailsInput {
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv/app")
            },
        );
        assert_eq!(missing.row("类型"), Some("文本文件"));
        assert_eq!(missing.row("大小"), Some("—"));
        assert_eq!(missing.row("修改时间"), Some("—"));
        assert_eq!(missing.row("权限"), Some("—"));
        assert_eq!(missing.row("路径"), Some("/srv/app/notes.txt"));
    }

    #[test]
    fn permission_detail_follows_display_preference_and_explains_special_bits() {
        let mut run_sh = file("run.sh", "/srv/run.sh", Some(0));
        run_sh.mode = Some(0o100755);
        let rwx = model_for(&[run_sh.clone()], DetailsInput::new("/srv"));
        assert_eq!(
            rwx.row("权限"),
            Some("-rwxr-xr-x（属主可读写执行，组可读执行，其他可读执行）")
        );
        let numeric = model_for(
            &[run_sh],
            DetailsInput {
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(
            numeric.row("权限"),
            Some("0755（属主可读写执行，组可读执行，其他可读执行）")
        );

        let mut setuid = file("passwd", "/srv/passwd", Some(0));
        setuid.mode = Some(0o104755);
        let setuid_model = model_for(&[setuid], DetailsInput::new("/srv"));
        assert_eq!(
            setuid_model.row("权限"),
            Some("-rwsr-xr-x（属主可读写执行，组可读执行，其他可读执行，setuid）")
        );

        let mut dir = entry("shared", "/srv/shared", EntryKind::Directory);
        dir.mode = Some(0o041777);
        let dir_model = model_for(&[dir], DetailsInput::new("/srv"));
        assert_eq!(
            dir_model.row("权限"),
            Some("drwxrwxrwt（属主可读写执行，组可读写执行，其他可读写执行，sticky）")
        );

        let mut setgid = entry("grp", "/srv/grp", EntryKind::Directory);
        setgid.mode = Some(0o042750);
        let setgid_model = model_for(
            &[setgid],
            DetailsInput {
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(
            setgid_model.row("权限"),
            Some("2750（属主可读写执行，组可读执行，其他无权限，setgid）")
        );

        let mut none = file("locked", "/srv/locked", Some(0));
        none.mode = Some(0o100000);
        let none_model = model_for(
            &[none],
            DetailsInput {
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(
            none_model.row("权限"),
            Some("0000（属主无权限，组无权限，其他无权限）")
        );

        let mut hidden = file("secret", "/srv/secret", Some(0));
        hidden.mode = Some(0o100600);
        let hidden_model = model_for(
            &[hidden],
            DetailsInput {
                show_permission: false,
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(hidden_model.row("权限"), None);
    }

    #[test]
    fn single_symlink_keeps_raw_target_and_never_fabricates_metadata() {
        let mut link = entry("latest", "/srv/latest", EntryKind::Symlink);
        link.symlink_target = Some("../releases/v2".to_string());
        link.symlink_resolved = Some("/srv/releases/v2".to_string());
        link.symlink_is_dir = true;
        link.modified = Some(0);
        link.mode = Some(0o120777);
        let model = model_for(
            &[link],
            DetailsInput {
                permission_format: PermissionFormat::Numeric,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(model.row("类型"), Some("符号链接"));
        assert_eq!(model.row("大小"), Some("—"));
        assert_eq!(model.row("路径"), Some("/srv/latest"));
        assert_eq!(model.row("链接目标"), Some("../releases/v2"));
        assert_eq!(
            model.row("权限"),
            Some("0777（属主可读写执行，组可读写执行，其他可读写执行）")
        );
        assert!(
            model
                .rows
                .iter()
                .all(|row| !row.value.contains("/srv/releases/v2"))
        );

        let mut missing = entry("broken", "/srv/broken", EntryKind::Symlink);
        missing.symlink_target = None;
        let missing_model = model_for(&[missing], DetailsInput::new("/srv"));
        assert_eq!(missing_model.row("链接目标"), Some("—"));
        assert_eq!(missing_model.row("修改时间"), Some("—"));
        assert_eq!(missing_model.row("权限"), Some("—"));
    }

    #[test]
    fn search_symlink_without_target_shows_locate_hint_but_normal_keeps_dash() {
        let mut link = entry("latest", "/srv/releases/latest", EntryKind::Symlink);
        link.modified = Some(0);
        let hit = search_hit(link.clone(), "releases");
        let mut selection = BTreeSet::new();
        selection.insert(link.path.clone());

        let search_model = build_details_from_visible(
            &selection,
            &[],
            &[hit],
            DetailsInput {
                search_mode: true,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(search_model.selected_count, 1);
        assert_eq!(search_model.heading, "latest");
        assert_eq!(search_model.row("类型"), Some("符号链接"));
        assert_eq!(search_model.row("路径"), Some("/srv/releases/latest"));
        assert_eq!(search_model.row("链接目标"), Some(SEARCH_LINK_TARGET_HINT));
        assert_eq!(SEARCH_LINK_TARGET_HINT, "回车定位后查看");
        assert_eq!(search_model.row("大小"), Some("—"));

        let normal_model =
            build_details_from_visible(&selection, &[link], &[], DetailsInput::new("/srv"));
        assert_eq!(normal_model.row("链接目标"), Some("—"));

        let mut link_for_ignored_visible = entry("ignored", "/srv/ignored", EntryKind::Symlink);
        link_for_ignored_visible.symlink_target = Some("../ignored".to_string());
        let ignored_selection = BTreeSet::from(["/srv/ignored".to_string()]);
        let search_ignores_normal_visible = build_details_from_visible(
            &ignored_selection,
            &[link_for_ignored_visible],
            &[],
            DetailsInput {
                search_mode: true,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(search_ignores_normal_visible.selected_count, 0);
        assert_eq!(search_ignores_normal_visible.row("路径"), Some("/srv"));
        assert_eq!(search_ignores_normal_visible.row("链接目标"), None);

        let mut with_target = entry("current", "/srv/current", EntryKind::Symlink);
        with_target.symlink_target = Some("releases/v2".to_string());
        let hit_with_target = search_hit(with_target.clone(), "");
        let mut target_selection = BTreeSet::new();
        target_selection.insert(with_target.path.clone());
        let target_model = build_details_from_visible(
            &target_selection,
            &[],
            &[hit_with_target],
            DetailsInput {
                search_mode: true,
                ..DetailsInput::new("/srv")
            },
        );
        assert_eq!(target_model.row("链接目标"), Some("releases/v2"));
    }

    #[test]
    fn multi_selection_counts_kinds_and_sums_only_known_regular_files() {
        let mut dir = entry("src", "/srv/src", EntryKind::Directory);
        dir.size = Some(999);
        let mut link = entry("latest", "/srv/latest", EntryKind::Symlink);
        link.size = Some(500);
        let mut other = entry("pipe", "/srv/pipe", EntryKind::Other);
        other.size = Some(700);
        let selected = [
            dir,
            file("a.bin", "/srv/a.bin", Some(1000)),
            file("b.bin", "/srv/b.bin", Some(24)),
            file("c.bin", "/srv/c.bin", None),
            link,
            other,
        ];
        let model = model_for(&selected, DetailsInput::new("/srv"));
        assert_eq!(model.heading, "6 个项目");
        assert_eq!(model.selected_count, 6);
        assert_eq!(model.icon_kind, EntryKind::Directory);
        assert_eq!(model.row("已选"), Some("6 项"));
        assert_eq!(model.row("文件夹"), Some("1"));
        assert_eq!(model.row("文件"), Some("3"));
        assert_eq!(model.row("符号链接"), Some("1"));
        assert_eq!(model.row("其他"), Some("1"));
        assert_eq!(model.row("大小"), Some("1.0 KB"));
        assert_eq!(model.row("修改时间"), None);
        assert_eq!(model.row("权限"), None);
        assert_eq!(model.row("路径"), None);
    }

    #[test]
    fn multi_selection_size_edge_cases_do_not_invent_zero_or_count_links() {
        let dirs_only = [entry("src", "/srv/src", EntryKind::Directory), {
            let mut link = entry("latest", "/srv/latest", EntryKind::Symlink);
            link.size = Some(4096);
            link
        }];
        let model = model_for(&dirs_only, DetailsInput::new("/srv"));
        assert_eq!(model.row("文件夹"), Some("1"));
        assert_eq!(model.row("文件"), Some("0"));
        assert_eq!(model.row("符号链接"), Some("1"));
        assert_eq!(model.row("大小"), None);

        let unknown_files = [
            file("a.bin", "/srv/a.bin", None),
            file("b.bin", "/srv/b.bin", None),
        ];
        let model = model_for(&unknown_files, DetailsInput::new("/srv"));
        assert_eq!(model.row("文件"), Some("2"));
        assert_eq!(model.row("大小"), Some("—"));
        assert_eq!(model.row("符号链接"), None);
        assert_eq!(model.row("其他"), None);
    }

    #[test]
    fn multi_selection_large_sample_streams_counts_and_known_sizes() {
        const TOTAL: usize = 4096;
        let mut visible = Vec::with_capacity(TOTAL + 1);
        visible.push(file("unselected", "/bulk/unselected", Some(123_456)));
        let mut selection = BTreeSet::new();
        let mut dirs = 0usize;
        let mut files = 0usize;
        let mut links = 0usize;
        let mut others = 0usize;
        let mut known_bytes = 0u64;
        for i in 0..TOTAL {
            let kind = match i % 4 {
                0 => EntryKind::Directory,
                1 => EntryKind::File,
                2 => EntryKind::Symlink,
                _ => EntryKind::Other,
            };
            let mut item = entry(&format!("item-{i}"), &format!("/bulk/item-{i}"), kind);
            match kind {
                EntryKind::Directory => {
                    dirs += 1;
                    item.size = Some(999_999);
                }
                EntryKind::File => {
                    files += 1;
                    let size = (i as u64 % 13) * 1024 + 7;
                    known_bytes += size;
                    item.size = Some(size);
                }
                EntryKind::Symlink => {
                    links += 1;
                    item.size = Some(888_888);
                }
                EntryKind::Other => {
                    others += 1;
                    item.size = Some(777_777);
                }
            }
            selection.insert(item.path.clone());
            visible.push(item);
        }
        selection.insert("/bulk/stale-path".to_string());

        let model =
            build_details_from_visible(&selection, &visible, &[], DetailsInput::new("/bulk"));
        assert_eq!(model.selected_count, TOTAL);
        assert_eq!(model.heading, format!("{TOTAL} 个项目"));
        assert_eq!(model.icon_kind, EntryKind::Directory);
        assert_eq!(model.icon_name, "item-0");
        let expected_selected = format!("{TOTAL} 项");
        let expected_dirs = dirs.to_string();
        let expected_files = files.to_string();
        let expected_links = links.to_string();
        let expected_others = others.to_string();
        let expected_size = crate::ui::remote::files::format_size_bytes(known_bytes);
        assert_eq!(model.row("已选"), Some(expected_selected.as_str()));
        assert_eq!(model.row("文件夹"), Some(expected_dirs.as_str()));
        assert_eq!(model.row("文件"), Some(expected_files.as_str()));
        assert_eq!(model.row("符号链接"), Some(expected_links.as_str()));
        assert_eq!(model.row("其他"), Some(expected_others.as_str()));
        assert_eq!(model.row("大小"), Some(expected_size.as_str()));
        assert_eq!(model.row("路径"), None);
        assert_eq!(model.row("修改时间"), None);
        assert_eq!(model.row("权限"), None);
    }

    #[test]
    fn copy_entry_is_mutually_exclusive_across_details_modes() {
        let assert_single_entry = |model: &DetailsModel, expected: DetailsCopyEntry| {
            let entry = DetailsCopyEntry::for_model(model);
            assert_eq!(entry, expected);
            assert_eq!(
                model.row("路径").is_some(),
                entry == DetailsCopyEntry::PathIcon
            );
            assert_eq!(
                entry.button_label().is_some(),
                entry == DetailsCopyEntry::MultiButton
            );
        };

        let current_dir = model_for(&[], DetailsInput::new("/home/user"));
        assert_single_entry(&current_dir, DetailsCopyEntry::PathIcon);
        assert_eq!(DetailsCopyEntry::PathIcon.button_label(), None);
        assert_eq!(
            DetailsCopyEntry::PathIcon.tooltip(&current_dir),
            "复制当前目录路径"
        );

        let directory = model_for(
            &[entry("docs", "/home/user/docs", EntryKind::Directory)],
            DetailsInput::new("/home/user"),
        );
        assert_single_entry(&directory, DetailsCopyEntry::PathIcon);

        let regular = model_for(
            &[file("notes.txt", "/home/user/notes.txt", Some(10))],
            DetailsInput::new("/home/user"),
        );
        assert_single_entry(&regular, DetailsCopyEntry::PathIcon);
        assert_eq!(
            DetailsCopyEntry::PathIcon.tooltip(&regular),
            "复制选中路径 (Ctrl+Shift+C)"
        );

        let symlink = model_for(
            &[entry("latest", "/home/user/latest", EntryKind::Symlink)],
            DetailsInput::new("/home/user"),
        );
        assert_single_entry(&symlink, DetailsCopyEntry::PathIcon);

        let search_model = build_details_from_visible(
            &BTreeSet::from(["/home/user/report.txt".to_string()]),
            &[],
            &[search_hit(
                file("report.txt", "/home/user/report.txt", Some(3)),
                "",
            )],
            DetailsInput {
                search_mode: true,
                ..DetailsInput::new("/home/user")
            },
        );
        assert_single_entry(&search_model, DetailsCopyEntry::PathIcon);

        let multi = model_for(
            &[
                file("a.txt", "/home/user/a.txt", Some(1)),
                file("b.txt", "/home/user/b.txt", Some(2)),
            ],
            DetailsInput::new("/home/user"),
        );
        assert_single_entry(&multi, DetailsCopyEntry::MultiButton);
        assert_eq!(DetailsCopyEntry::MultiButton.button_label(), Some("复制"));
        assert_eq!(
            DetailsCopyEntry::MultiButton.tooltip(&multi),
            "复制所选路径 (Ctrl+Shift+C)"
        );
    }
}
