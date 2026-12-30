//! Global bottom status bar and the shared bottom drawer (transfer / log).
//!
//! The status bar is a single 28 px row on every screen (home / disconnected
//! shows "未连接"). Collapsed, its right side shows the active transfer speed
//! (value only), the read-only summary and a fixed `日志 ∧` toggle. Open, the
//! bar is pushed up and doubles as the drawer header: the right cluster keeps
//! fixed slot widths (`筛选日志` / `全部清除`, `仅错误/警告`, the sliding
//! 传输/日志 switch, copy, speed, summary and `日志 ∨`) so controls never shift
//! when pages switch or labels change; the drawer body starts directly below.
//! Entries come from the shared in-memory [`crate::logging::LogBuffer`].

use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::config::{
    DEFAULT_DRAWER_HEIGHT, DrawerPage, MAX_DRAWER_HEIGHT, MIN_DRAWER_HEIGHT, SettingsStore,
};
use crate::logging::{LOG_BUFFER_CAPACITY, LogEntry, LogLevel};
use crate::ssh::ConnectionState;
use crate::ui::files::selection_summary;
use crate::ui::font_scale::font_px;
use crate::ui::palette::*;
use crate::ui::remote::match_count;
use crate::ui::search::{SearchState, selected_summary, status_summary};
use crate::ui::state::{Screen, ToastKind, format_local_clock, local_offset_secs};
use crate::ui::transfer::{has_active_transfer, total_transfer_speed, transfer_summary};
use crate::ui::widgets::{dot, spinner};

/// Default height of the shared bottom drawer content (excluding status bar).
const LOG_CONSOLE_HEIGHT: f32 = DEFAULT_DRAWER_HEIGHT;
/// Smallest height the drawer can be dragged to.
const LOG_CONSOLE_MIN_HEIGHT: f32 = MIN_DRAWER_HEIGHT;
/// Main content kept visible below the top bars when dragging.
const DRAWER_BOTTOM_RESERVE: f32 = 120.0;
/// Height of the standalone bottom drawer header while open.
pub(crate) const DRAWER_HEADER_HEIGHT: f32 = 44.0;
/// Floating drawer inset from the window sides and the status bar below it.
const DRAWER_SIDE_MARGIN: f32 = 10.0;
/// Gap between the floating drawer panel and the bottom status bar.
pub(crate) const DRAWER_BOTTOM_GAP: f32 = 10.0;
/// Space kept visible at the top of the window when dragging: the 46 px tab
/// bar plus the 48 px remote view top bar.
const LOG_CONSOLE_TOP_INSET: f32 = 94.0;
/// Height of the drag strip along the drawer's top edge.
const LOG_CONSOLE_RESIZE_HANDLE_HEIGHT: f32 = 6.0;
/// Height of one log row.
const LOG_ROW_HEIGHT: f32 = 26.0;
/// Log console overlay scrollbar metrics (mirrors the remote list).
const LOG_SCROLLBAR_WIDTH: f32 = 12.0;
const LOG_SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const LOG_SCROLLBAR_THUMB_ACTIVE: f32 = 8.0;
const LOG_SCROLLBAR_MIN_THUMB: f32 = 28.0;

/// Fixed status-bar slot widths (design 04/04b/04c, 1120 px baseline). Slots
/// stay reserved on both drawer pages so the sliding switch never moves when
/// pages switch, labels change, or transfer info appears.
const STATUS_PRIMARY_SLOT_W: f32 = 96.0;
const STATUS_SECONDARY_SLOT_W: f32 = 94.0;
const STATUS_COPY_SLOT_W: f32 = 30.0;
const STATUS_SPEED_SLOT_W: f32 = 68.0;
const STATUS_SUMMARY_SLOT_W: f32 = 116.0;
const STATUS_LOG_BUTTON_W: f32 = 64.0;
/// Sliding 传输/日志 switch and thumb metrics.
const DRAWER_SWITCH_W: f32 = 96.0;
const DRAWER_SWITCH_H: f32 = 30.0;
const DRAWER_THUMB_W: f32 = 44.0;
const DRAWER_THUMB_H: f32 = 24.0;
/// Log filter dropdown menu size (header 22 + six 30 px options + padding).
const LOG_FILTER_MENU_W: f32 = 152.0;
const LOG_FILTER_MENU_H: f32 = 214.0;

/// Module grouping offered by the `筛选日志` dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LogModuleFilter {
    #[default]
    All,
    Connection,
    Files,
    Transfer,
    Commands,
    App,
}

impl LogModuleFilter {
    /// Options shown in the dropdown, in display order.
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::Connection,
        Self::Files,
        Self::Transfer,
        Self::Commands,
        Self::App,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Connection => "connection",
            Self::Files => "files",
            Self::Transfer => "transfer",
            Self::Commands => "commands",
            Self::App => "app",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Connection => "连接",
            Self::Files => "文件",
            Self::Transfer => "传输",
            Self::Commands => "命令",
            Self::App => "应用",
        }
    }

    /// Whether an entry from `module` belongs to this group.
    pub(crate) fn matches(self, module: &str) -> bool {
        match self {
            Self::All => true,
            Self::Connection => matches!(module, "connect" | "ssh" | "hostkey"),
            Self::Files => module == "fs",
            Self::Transfer => module == "transfer",
            Self::Commands => module == "exec",
            Self::App => !matches!(
                module,
                "connect" | "ssh" | "hostkey" | "fs" | "transfer" | "exec"
            ),
        }
    }
}

/// True when `entry` passes the module and severity filters.
pub(crate) fn log_entry_visible(
    entry: &LogEntry,
    module_filter: LogModuleFilter,
    only_errors_warnings: bool,
) -> bool {
    if only_errors_warnings && entry.level > LogLevel::Warn {
        return false;
    }
    module_filter.matches(&entry.module)
}

/// Indices of the entries currently visible in the log page, oldest first.
pub(crate) fn visible_log_indices(
    entries: &[LogEntry],
    module_filter: LogModuleFilter,
    only_errors_warnings: bool,
) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| log_entry_visible(entry, module_filter, only_errors_warnings))
        .map(|(index, _)| index)
        .collect()
}

/// Origin of a log console scrollbar thumb drag.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogScrollbarDragOrigin {
    start_y: f32,
    start_offset: f32,
    track_height: f32,
    thumb_height: f32,
    max_scroll: f32,
}

/// Origin of a log console height drag (top edge handle).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogResizeOrigin {
    start_y: f32,
    start_height: f32,
}

/// Pure geometry of the log console scrollbar thumb.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LogScrollbarGeometry {
    viewport: f32,
    max_scroll: f32,
    offset: f32,
    thumb_top: f32,
    thumb_height: f32,
}

/// GPUI-side state of the log console drawer.
pub(crate) struct LogConsoleState {
    pub(crate) entries: Vec<LogEntry>,
    pub(crate) open: bool,
    last_seen_seq: u64,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) scrollbar_drag: Option<LogScrollbarDragOrigin>,
    /// Current drawer height in px (content only, excluding the status bar),
    /// persisted on drag release.
    pub(crate) height: f32,
    pub(crate) resize_origin: Option<LogResizeOrigin>,
    /// Active shared drawer page (transfer / log).
    pub(crate) page: DrawerPage,
    /// Module filter chosen in the `筛选日志` dropdown.
    pub(crate) module_filter: LogModuleFilter,
    /// Whether the `仅错误/警告` toggle is active.
    pub(crate) only_errors_warnings: bool,
    /// Whether the `筛选日志` dropdown is open.
    pub(crate) filter_menu_open: bool,
    /// Page the sliding switch thumb slides from (None = no motion; e.g. first
    /// mount after opening the drawer).
    switch_from: Option<DrawerPage>,
}

impl LogConsoleState {
    pub(crate) fn new(settings: &SettingsStore) -> Self {
        let stored = settings.settings();
        let height = if stored.bottom_drawer_height.is_finite() && stored.bottom_drawer_height > 0.0
        {
            stored
                .bottom_drawer_height
                .clamp(MIN_DRAWER_HEIGHT, MAX_DRAWER_HEIGHT)
        } else {
            LOG_CONSOLE_HEIGHT
        };
        Self {
            entries: Vec::new(),
            // The drawer is always collapsed at launch; open state is not persisted.
            open: false,
            last_seen_seq: 0,
            scroll: UniformListScrollHandle::new(),
            scrollbar_drag: None,
            height,
            resize_origin: None,
            page: stored.bottom_drawer_page,
            module_filter: LogModuleFilter::All,
            only_errors_warnings: false,
            filter_menu_open: false,
            switch_from: None,
        }
    }

    /// Indices of the log entries passing the current module/severity filters.
    pub(crate) fn visible_log_indices(&self) -> Vec<usize> {
        visible_log_indices(&self.entries, self.module_filter, self.only_errors_warnings)
    }
}

/// Drag payload for the log console scrollbar thumb.
#[derive(Clone)]
struct LogScrollbarDrag;

impl Render for LogScrollbarDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Drag payload for the log console top-edge height handle.
#[derive(Clone)]
struct LogResizeDrag;

impl Render for LogResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn scrollbar_geometry(viewport: f32, content: f32, offset: f32) -> Option<LogScrollbarGeometry> {
    if !viewport.is_finite() || !content.is_finite() || viewport <= 0.0 {
        return None;
    }
    if content <= viewport + 0.5 {
        return None;
    }
    let max_scroll = content - viewport;
    let offset = if offset.is_finite() {
        offset.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let thumb_height = (viewport * viewport / content).clamp(LOG_SCROLLBAR_MIN_THUMB, viewport);
    let travel = (viewport - thumb_height).max(0.0);
    let thumb_top = if max_scroll > 0.0 {
        travel * (offset / max_scroll)
    } else {
        0.0
    };
    Some(LogScrollbarGeometry {
        viewport,
        max_scroll,
        offset,
        thumb_top,
        thumb_height,
    })
}

impl AppShell {
    /// Records a user-facing log entry (file + console buffer).
    pub(crate) fn log_event(&mut self, level: LogLevel, module: &str, message: impl Into<String>) {
        let message = message.into();
        let _ = self.log.record(level, module, &message);
    }

    /// Drains new entries from the shared buffer into the console state.
    /// Returns `true` when the console changed and needs a repaint.
    pub(crate) fn poll_logs(&mut self, cx: &mut Context<Self>) -> bool {
        let buffer = self.log.buffer();
        let latest = buffer.latest_seq();
        if latest <= self.log_console.last_seen_seq {
            return false;
        }
        let new_entries = buffer.entries_since(self.log_console.last_seen_seq);
        self.log_console.last_seen_seq = latest;
        if new_entries.is_empty() {
            return false;
        }
        let has_visible_new = new_entries.iter().any(|entry| {
            log_entry_visible(
                entry,
                self.log_console.module_filter,
                self.log_console.only_errors_warnings,
            )
        });
        self.log_console.entries.extend(new_entries);
        if self.log_console.entries.len() > LOG_BUFFER_CAPACITY {
            let overflow = self.log_console.entries.len() - LOG_BUFFER_CAPACITY;
            self.log_console.entries.drain(0..overflow);
        }
        if has_visible_new && self.log_console.open && self.log_console.page == DrawerPage::Log {
            self.scroll_log_to_bottom();
        }
        // Keep `cx` used for symmetry with other poll helpers.
        let _ = cx;
        true
    }

    fn persist_drawer(&mut self) {
        let height = self.log_console.height;
        let page = self.log_console.page;
        if let Err(error) = self.settings.update(|settings| {
            settings.bottom_drawer_height = height;
            settings.bottom_drawer_page = page;
        }) {
            // Persisting preferences must never block the UI; surface once as
            // a non-fatal toast.
            self.toasts.push(
                crate::ui::state::ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                std::time::Instant::now(),
            );
        }
    }

    fn scroll_log_to_bottom(&mut self) {
        if let Some(last) = self.log_console.visible_log_indices().last().copied() {
            self.log_console
                .scroll
                .scroll_to_item(last, ScrollStrategy::Bottom);
        }
    }

    /// Rebuilds the log scroll handle after filter changes and jumps to the
    /// newest visible entry.
    fn reset_log_scroll_to_bottom(&mut self) {
        self.log_console.scroll = UniformListScrollHandle::new();
        self.log_console.scrollbar_drag = None;
        self.scroll_log_to_bottom();
    }

    /// Opens the shared drawer on `page`, or switches to it when already
    /// open. Already showing `page` keeps it open unchanged. Switching while
    /// open records the previous page so the sliding switch animates; opening
    /// from collapsed mounts the thumb statically at its target slot.
    pub(crate) fn open_drawer(
        &mut self,
        page: DrawerPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.log_console.open || self.log_console.page != page {
            let was_open = self.log_console.open;
            let old_page = self.log_console.page;
            self.log_console.open = true;
            self.log_console.page = page;
            self.log_console.filter_menu_open = false;
            self.log_console.switch_from = (was_open && old_page != page).then_some(old_page);
            if page == DrawerPage::Log {
                self.poll_logs(cx);
                self.log_console.scroll = UniformListScrollHandle::new();
                self.log_console.scrollbar_drag = None;
                self.scroll_log_to_bottom();
            }
            self.persist_drawer();
            window.focus(&self.root_focus, cx);
            cx.notify();
        }
    }

    /// Status bar click: open/switch to `page`, or collapse when already
    /// showing that page.
    pub(crate) fn toggle_drawer_page(
        &mut self,
        page: DrawerPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.log_console.open && self.log_console.page == page {
            self.close_bottom_drawer(cx);
        } else {
            self.open_drawer(page, window, cx);
        }
    }

    /// Esc closes the shared bottom drawer when no higher modal/menu is open.
    pub(crate) fn close_log_console(&mut self, cx: &mut Context<Self>) -> bool {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.filter_menu_open = false;
            self.log_console.switch_from = None;
            self.log_console.scrollbar_drag = None;
            self.log_console.resize_origin = None;
            self.persist_drawer();
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn close_bottom_drawer(&mut self, cx: &mut Context<Self>) {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.filter_menu_open = false;
            self.log_console.switch_from = None;
            self.log_console.scrollbar_drag = None;
            self.log_console.resize_origin = None;
            self.persist_drawer();
            cx.notify();
        }
    }

    /// Opens or closes the `筛选日志` dropdown (closes any context menu).
    pub(crate) fn toggle_log_filter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.log_console.open || self.log_console.page != DrawerPage::Log {
            return;
        }
        let open = !self.log_console.filter_menu_open;
        self.log_console.filter_menu_open = open;
        if open {
            self.active.menu = None;
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    /// Closes the `筛选日志` dropdown; returns whether it was open.
    pub(crate) fn close_log_filter_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.log_console.filter_menu_open {
            self.log_console.filter_menu_open = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Applies a module filter and closes the dropdown.
    pub(crate) fn set_log_module_filter(
        &mut self,
        filter: LogModuleFilter,
        cx: &mut Context<Self>,
    ) {
        self.log_console.module_filter = filter;
        self.log_console.filter_menu_open = false;
        self.reset_log_scroll_to_bottom();
        cx.notify();
    }

    /// Toggles the `仅错误/警告` severity filter.
    pub(crate) fn toggle_log_only_errors(&mut self, cx: &mut Context<Self>) {
        self.log_console.only_errors_warnings = !self.log_console.only_errors_warnings;
        self.reset_log_scroll_to_bottom();
        cx.notify();
    }

    /// Copies the currently visible log rows as `HH:MM:SS LEVEL message` lines.
    pub(crate) fn copy_visible_logs(&mut self, cx: &mut Context<Self>) {
        let indices = self.log_console.visible_log_indices();
        if indices.is_empty() {
            return;
        }
        let offset = local_offset_secs();
        let lines: Vec<String> = indices
            .iter()
            .filter_map(|&index| self.log_console.entries.get(index))
            .map(|entry| {
                format!(
                    "{} {} {}",
                    format_local_clock(entry.time_secs, offset),
                    entry.level.label(),
                    entry.message
                )
            })
            .collect();
        let count = lines.len();
        cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
        self.toasts.push(
            ToastKind::Success,
            format!("已复制 {count} 条日志"),
            Instant::now(),
        );
        cx.notify();
    }

    fn log_console_geometry(&self) -> Option<LogScrollbarGeometry> {
        let state = self.log_console.scroll.0.borrow();
        let size = state.last_item_size?;
        scrollbar_geometry(
            f32::from(size.item.height),
            f32::from(size.contents.height),
            -f32::from(state.base_handle.offset().y),
        )
    }

    fn set_log_scroll_offset(&mut self, offset: f32, cx: &mut Context<Self>) {
        let state = self.log_console.scroll.0.borrow();
        state
            .base_handle
            .set_offset(point(px(0.), px(-offset.max(0.))));
        drop(state);
        cx.notify();
    }

    fn page_log_scroll(&mut self, direction: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.log_console_geometry() else {
            return;
        };
        let page = (metrics.viewport - LOG_ROW_HEIGHT).max(LOG_ROW_HEIGHT);
        let target = (metrics.offset + direction * page).clamp(0., metrics.max_scroll);
        if (target - metrics.offset).abs() > 0.01 {
            self.set_log_scroll_offset(target, cx);
        }
    }

    fn begin_log_scrollbar_drag(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.log_console_geometry() else {
            return;
        };
        self.log_console.scrollbar_drag = Some(LogScrollbarDragOrigin {
            start_y: pointer_y,
            start_offset: metrics.offset,
            track_height: metrics.viewport,
            thumb_height: metrics.thumb_height,
            max_scroll: metrics.max_scroll,
        });
        cx.notify();
    }

    fn drag_log_scrollbar_to(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(origin) = self.log_console.scrollbar_drag else {
            return;
        };
        let travel = (origin.track_height - origin.thumb_height).max(1.0);
        let delta = pointer_y - origin.start_y;
        let target =
            (origin.start_offset + delta / travel * origin.max_scroll).clamp(0., origin.max_scroll);
        if self
            .log_console_geometry()
            .is_some_and(|metrics| (target - metrics.offset).abs() > 0.01)
        {
            self.set_log_scroll_offset(target, cx);
        }
    }

    fn finish_log_scrollbar_drag(&mut self, cx: &mut Context<Self>) {
        if self.log_console.scrollbar_drag.take().is_some() {
            cx.notify();
        }
    }

    fn begin_log_resize(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        self.log_console.resize_origin = Some(LogResizeOrigin {
            start_y: pointer_y,
            start_height: self.log_console.height,
        });
        cx.notify();
    }

    fn drag_log_resize_to(&mut self, pointer_y: f32, viewport_height: f32, cx: &mut Context<Self>) {
        let Some(origin) = self.log_console.resize_origin else {
            return;
        };
        let max_height = max_drawer_content_height(viewport_height);
        let target = (origin.start_height + origin.start_y - pointer_y)
            .clamp(LOG_CONSOLE_MIN_HEIGHT, max_height);
        if (target - self.log_console.height).abs() > 0.5 {
            self.log_console.height = target;
            cx.notify();
        }
    }

    fn finish_log_resize(&mut self, cx: &mut Context<Self>) {
        if self.log_console.resize_origin.take().is_some() {
            self.persist_drawer();
            cx.notify();
        }
    }

    /// Global bottom status bar shown on every screen (24 px). Collapsed it
    /// shows transfer speed (value only), the summary and `日志 ∧`; while the
    /// shared drawer is open it is pushed above the drawer and doubles as its
    /// single-row header with fixed-width action/switch/copy slots, speed,
    /// summary and `日志 ∨`. Its top edge carries the resize strip.
    pub(crate) fn render_global_status_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let open = self.log_console.open;
        let corner_radii = gpui_kit::component::window_corner_radii(window, cx);
        let bar = h_flex()
            .id("global-status-bar")
            .relative()
            .items_center()
            .w_full()
            .h(px(STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(BAR_BG))
            .rounded_bl(corner_radii.bottom_left)
            .rounded_br(corner_radii.bottom_right)
            .border_t_1()
            .border_color(rgb(BORDER))
            .pl(px(16.))
            .pr(px(16.))
            .gap(px(8.));

        let mut left = h_flex().items_center().gap(px(8.)).min_w_0();
        let mut center_status: Option<AnyElement> = None;
        match &self.active.ui.screen {
            Screen::Remote(_) => {
                let (items, status) = self.status_bar_remote_left();
                center_status = status;
                left = left.children(items);
            }
            Screen::Home => {
                if self.active.follow_connecting && self.active.ui.pending.is_some() {
                    let label = self
                        .active
                        .ui
                        .pending
                        .as_ref()
                        .map(|pending| pending.progress_label())
                        .unwrap_or("正在连接…");
                    left = left.child(dot(7., WARNING)).child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child(label),
                    );
                } else {
                    left = left.child(dot(7., TEXT_DISABLED)).child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child("未连接"),
                    );
                }
            }
            Screen::RemotePending(_) => {
                left = left.child(dot(7., TEXT_DISABLED)).child(
                    div()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child("待连接"),
                );
            }
            Screen::Settings => {
                left = left
                    .child(
                        Icon::new(ExtraIcon::Settings)
                            .size(px(14.))
                            .text_color(rgb(TEXT_SECONDARY)),
                    )
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child("设置"),
                    );
            }
            Screen::WhatsNew => {
                left = left
                    .child(
                        Icon::new(ExtraIcon::Info)
                            .size(px(14.))
                            .text_color(rgb(TEXT_SECONDARY)),
                    )
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child("新功能"),
                    );
            }
        }

        let tasks = self.active.transfer_snapshot.tasks.clone();
        let has_active = !tasks.is_empty() && has_active_transfer(&tasks);
        let speed = if has_active {
            total_transfer_speed(&tasks)
        } else {
            0.0
        };
        let speed_positive = speed > 0.0;
        let speed_text = if speed_positive {
            crate::transfer::format_speed(speed)
        } else {
            "—".to_string()
        };
        let summary = transfer_summary(&tasks);
        let has_transfer_info = has_active || summary.is_some();

        let mut right = h_flex().items_center().gap(px(8.)).flex_shrink_0();
        if has_transfer_info {
            right = right.child(transfer_info_group_collapsed(
                has_active,
                speed_positive,
                speed_text,
                summary,
            ));
        }
        right = right.child(log_toggle_button(open, view));

        if let Some(center) = center_status {
            // Equal-flex side columns keep the search status pill centered in
            // the full status bar regardless of left/right content widths.
            bar.child(left.flex_1().min_w_0().overflow_hidden())
                .child(center)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_end()
                        .child(right),
                )
        } else {
            bar.child(left).child(div().flex_1()).child(right)
        }
    }

    fn status_bar_remote_left(&self) -> (Vec<AnyElement>, Option<AnyElement>) {
        let icon_color = if self.active.ui.reconnect.is_some() {
            WARNING
        } else if self.active.ui.state == ConnectionState::Disconnecting {
            TEXT_DISABLED
        } else {
            SUCCESS
        };
        let total = self.active.remote.total_len();
        let recursive = self.recursive_search_active();
        let selected = if recursive {
            selected_summary(&self.active.search.visible, &self.active.remote.selection)
        } else {
            selection_summary(&self.active.remote)
        };
        let center_status = if recursive {
            status_summary(
                &self.active.search,
                &self.active.remote.filter,
                total,
                self.active.remote.visible_len(),
            )
            .map(|text| search_status_pill(&self.active.search, text))
        } else {
            None
        };
        let filter_text = if recursive {
            None
        } else {
            self.active
                .remote
                .has_filter()
                .then(|| match_count(&self.active.remote))
        };
        let mut items: Vec<AnyElement> = vec![
            Icon::new(ExtraIcon::Plug)
                .size(px(14.))
                .text_color(rgb(icon_color))
                .into_any_element(),
            div()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(format!("{total} 项"))
                .into_any_element(),
        ];
        if !selected.is_empty() {
            items.push(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format!("· {selected}"))
                    .into_any_element(),
            );
        }
        if let Some(text) = filter_text {
            items.push(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format!("· {text}"))
                    .into_any_element(),
            );
        }
        (items, center_status)
    }

    /// Shared bottom drawer body (transfer / log pages). Rendered only when
    /// open, directly below the pushed-up status bar.
    /// Standalone floating bottom drawer (transfer / log pages), rendered
    /// above the persistent 24 px status bar when open.
    pub(crate) fn render_bottom_drawer(
        &mut self,
        viewport_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.log_console.open {
            return None;
        }
        let view = cx.entity();
        let offset = local_offset_secs();
        let mono = cx.theme().mono_font_family.clone();
        let page = self.log_console.page;
        let resize_view = view.clone();
        let resize_view_up = view.clone();
        let resize_view_up_out = view.clone();
        let max_height = max_drawer_content_height(viewport_height);
        let height = self
            .log_console
            .height
            .clamp(LOG_CONSOLE_MIN_HEIGHT, max_height);
        let panel_height = height + DRAWER_HEADER_HEIGHT;
        let tasks = self.active.transfer_snapshot.tasks.clone();

        let mut actions = h_flex().items_center().gap(px(8.)).flex_shrink_0();
        if page == DrawerPage::Transfer {
            let has_finished = tasks.iter().any(|t| t.status.is_finished());
            let clear_view = view.clone();
            actions = actions.child(drawer_slot_button(
                "drawer-transfer-clear",
                "全部清除",
                has_finished,
                move |_, _, cx| {
                    clear_view.update(cx, |this, cx| {
                        this.active.transfer.clear_finished();
                        cx.notify();
                    });
                },
            ));
        } else {
            let filter_view = view.clone();
            actions = actions.child(log_filter_button(
                self.log_console.module_filter != LogModuleFilter::All,
                self.log_console.filter_menu_open,
                move |_, window, cx| {
                    filter_view.update(cx, |this, cx| this.toggle_log_filter_menu(window, cx));
                },
            ));
            let only_view = view.clone();
            actions = actions.child(log_only_errors_button(
                self.log_console.only_errors_warnings,
                move |_, _, cx| {
                    only_view.update(cx, |this, cx| this.toggle_log_only_errors(cx));
                },
            ));
            let visible_count = self.log_console.visible_log_indices().len();
            let copy_view = view.clone();
            actions = actions.child(log_copy_button(visible_count > 0, move |_, _, cx| {
                copy_view.update(cx, |this, cx| this.copy_visible_logs(cx));
            }));
        }
        let header = h_flex()
            .id("drawer-header")
            .h(px(DRAWER_HEADER_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(drawer_page_switch(
                page,
                self.log_console.switch_from,
                view.clone(),
            ))
            .child(div().w(px(1.)).h(px(20.)).flex_shrink_0().bg(rgb(DIVIDER)))
            .child(div().flex_1())
            .child(actions);

        let content: AnyElement = if page == DrawerPage::Transfer {
            self.render_transfer_page(cx)
        } else {
            let visible = self.log_console.visible_log_indices();
            let count = visible.len();
            let body = if count == 0 {
                let empty_text = if self.log_console.entries.is_empty() {
                    "暂无日志"
                } else {
                    "没有匹配的日志"
                };
                v_flex()
                    .id("log-console-empty")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_MUTED))
                            .child(empty_text),
                    )
            } else {
                let scroll = self.log_console.scroll.clone();
                let row_view = view.clone();
                let row_mono = mono.clone();
                let list = uniform_list("log-console-list", count, move |range, _window, cx| {
                    let this = row_view.read(cx);
                    range
                        .filter_map(|index| {
                            visible
                                .get(index)
                                .and_then(|&entry_index| this.log_console.entries.get(entry_index))
                                .cloned()
                        })
                        .map(|entry| build_log_row(&entry, offset, row_mono.clone()))
                        .collect::<Vec<AnyElement>>()
                })
                .track_scroll(&scroll)
                .size_full();
                let mut body = v_flex()
                    .id("log-console-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .on_drag_move(cx.listener(
                        |this, event: &DragMoveEvent<LogScrollbarDrag>, _window, cx| {
                            if this.log_console.scrollbar_drag.is_some() {
                                this.drag_log_scrollbar_to(f32::from(event.event.position.y), cx);
                            }
                        },
                    ))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.finish_log_scrollbar_drag(cx)),
                    )
                    .child(list);
                if let Some(bar) = self.render_log_scrollbar(cx) {
                    body = body.child(bar);
                }
                body
            };
            body.into_any_element()
        };

        let mut drawer_content = div()
            .id("drawer-content")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(content);
        if page == DrawerPage::Log {
            drawer_content = drawer_content.pt(px(8.)).pb(px(4.));
        }
        let resize_handle = div()
            .id("log-console-resize-handle")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(LOG_CONSOLE_RESIZE_HANDLE_HEIGHT))
            .block_mouse_except_scroll()
            .cursor_ns_resize()
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                let pointer_y = f32::from(event.position.y);
                resize_view.update(cx, |this, cx| this.begin_log_resize(pointer_y, cx));
            })
            .on_drag(LogResizeDrag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<LogResizeDrag>, window, cx| {
                    let viewport_height = f32::from(window.viewport_size().height);
                    this.drag_log_resize_to(f32::from(event.event.position.y), viewport_height, cx);
                }),
            )
            .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                resize_view_up.update(cx, |this, cx| this.finish_log_resize(cx));
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _window, cx| {
                resize_view_up_out.update(cx, |this, cx| this.finish_log_resize(cx));
            });

        Some(
            v_flex()
                .id("bottom-drawer")
                .absolute()
                .left(px(DRAWER_SIDE_MARGIN))
                .right(px(DRAWER_SIDE_MARGIN))
                .bottom(px(STATUS_BAR_HEIGHT + DRAWER_BOTTOM_GAP))
                .child(
                    v_flex()
                        .id("bottom-drawer-panel")
                        .relative()
                        .w_full()
                        .h(px(panel_height))
                        .rounded(px(16.))
                        .bg(rgb(WHITE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .shadow_md()
                        .overflow_hidden()
                        .block_mouse_except_scroll()
                        .child(header)
                        .child(drawer_content)
                        .child(resize_handle),
                )
                .into_any_element(),
        )
    }

    /// `筛选日志` dropdown layer: a transparent full-window backdrop that
    /// closes the menu on an outside click plus the menu card anchored below
    /// the filter button inside the drawer header.
    pub(crate) fn render_log_filter_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.log_console.open
            || self.log_console.page != DrawerPage::Log
            || !self.log_console.filter_menu_open
        {
            return None;
        }
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let max_height = max_drawer_content_height(vh);
        let drawer_height = self
            .log_console
            .height
            .clamp(LOG_CONSOLE_MIN_HEIGHT, max_height);
        let panel_height = drawer_height + DRAWER_HEADER_HEIGHT;
        let panel_top = vh - STATUS_BAR_HEIGHT - DRAWER_BOTTOM_GAP - panel_height;
        // Actions are right-aligned inside the drawer header (px 16 padding):
        // filter 96 + gap 8 + only-errors 94 + gap 8 + copy 30 = 236 px.
        let x = (vw - DRAWER_SIDE_MARGIN - 16.0 - 236.0)
            .clamp(8.0, (vw - LOG_FILTER_MENU_W - 8.0).max(8.0));
        let top = panel_top + DRAWER_HEADER_HEIGHT + 4.0;
        let y = top.clamp(8.0, (vh - LOG_FILTER_MENU_H - 8.0).max(8.0));

        let view = cx.entity();
        let view_left = view.clone();
        let view_right = view.clone();
        let backdrop = div()
            .id("log-filter-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                view_left.update(cx, |this, cx| {
                    this.close_log_filter_menu(cx);
                });
            })
            .on_mouse_down(MouseButton::Right, move |_, _window, cx| {
                view_right.update(cx, |this, cx| {
                    this.close_log_filter_menu(cx);
                });
            });

        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            h_flex()
                .h(px(22.))
                .px(px(14.))
                .items_center()
                .text_size(font_px(11.))
                .text_color(rgb(TEXT_MUTED))
                .child("按模块筛选")
                .into_any_element(),
        );
        let current = self.log_console.module_filter;
        for option in LogModuleFilter::ALL {
            let selected = current == option;
            let option_view = view.clone();
            let mut row = h_flex()
                .id(format!("log-filter-{}", option.key()))
                .h(px(30.))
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
                .on_click(move |_, _window, cx| {
                    option_view.update(cx, |this, cx| {
                        this.set_log_module_filter(option, cx);
                    });
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child(option.label()),
                );
            if selected {
                row = row.child(
                    Icon::new(IconName::Check)
                        .size(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(PRIMARY)),
                );
            }
            children.push(row.into_any_element());
        }

        let menu_box = v_flex()
            .id("log-filter-menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(LOG_FILTER_MENU_W))
            .py(px(6.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(12.))
            .shadow_md()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .children(children);

        Some(
            div()
                .id("log-filter-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(backdrop)
                .child(menu_box)
                .into_any_element(),
        )
    }

    fn render_log_scrollbar(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let metrics = self.log_console_geometry()?;
        let view = cx.entity();
        let dragging = self.log_console.scrollbar_drag.is_some();
        let thumb_size = if dragging {
            LOG_SCROLLBAR_THUMB_ACTIVE
        } else {
            LOG_SCROLLBAR_THUMB_WIDTH
        };
        let thumb_color = if dragging {
            SCROLLBAR_THUMB_ACTIVE
        } else {
            SCROLLBAR_THUMB
        };

        let mut up = div()
            .id("log-scrollbar-up")
            .w_full()
            .h(px(metrics.thumb_top));
        if metrics.thumb_top > 0.5 {
            let view_up = view.clone();
            up = up
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_up.update(cx, |this, cx| this.page_log_scroll(-1.0, cx));
                });
        }
        let mut down = div().id("log-scrollbar-down").w_full().flex_1().min_h_0();
        if metrics.thumb_top + metrics.thumb_height < metrics.viewport - 0.5 {
            let view_down = view.clone();
            down = down
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_down.update(cx, |this, cx| this.page_log_scroll(1.0, cx));
                });
        }

        let view_down = view.clone();
        let view_up = view.clone();
        let view_up_out = view.clone();
        let mut thumb = div()
            .id("log-scrollbar-thumb")
            .flex_shrink_0()
            .w(px(thumb_size))
            .h(px(metrics.thumb_height))
            .rounded_full()
            .bg(rgb(thumb_color))
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                let pointer_y = f32::from(event.position.y);
                view_down.update(cx, |this, cx| this.begin_log_scrollbar_drag(pointer_y, cx));
            })
            .on_drag(LogScrollbarDrag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                view_up.update(cx, |this, cx| this.finish_log_scrollbar_drag(cx));
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _window, cx| {
                view_up_out.update(cx, |this, cx| this.finish_log_scrollbar_drag(cx));
            });
        if !dragging {
            thumb = thumb.hover(|style| {
                style
                    .w(px(LOG_SCROLLBAR_THUMB_ACTIVE))
                    .bg(rgb(SCROLLBAR_THUMB_HOVER))
            });
        }

        Some(
            v_flex()
                .id("log-scrollbar")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(4.))
                .w(px(LOG_SCROLLBAR_WIDTH))
                .items_center()
                .rounded_full()
                .when(dragging, |el| el.bg(rgb(SCROLLBAR_TRACK_ACTIVE)))
                .child(up)
                .child(thumb)
                .child(down),
        )
    }
}

/// Centered recursive-search status pill: primary-soft surface, primary
/// semibold text, an active spinner while scanning and a search glyph once
/// finished; errors use the warning palette.
fn search_status_pill(search: &SearchState, text: String) -> AnyElement {
    let failed = search.error.is_some();
    let pending = search.is_pending();
    let (bg, border, fg) = if failed {
        (WARNING_BG, 0xF1D08A, WARNING)
    } else {
        (PRIMARY_SOFT, PRIMARY_BORDER, PRIMARY)
    };
    let mut pill = h_flex()
        .id("remote-search-status")
        .h(px(20.))
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .rounded_full()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border));
    if failed {
        pill = pill.child(
            Icon::new(IconName::TriangleAlert)
                .size(px(12.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        );
    } else if pending {
        pill = pill.child(spinner("spinner-search-status", 12., rgb(fg)));
    } else {
        pill = pill.child(
            Icon::new(IconName::Search)
                .size(px(12.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        );
    }
    pill.child(
        div()
            .text_size(font_px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(font_px(16.))
            .text_color(rgb(fg))
            .whitespace_nowrap()
            .child(text),
    )
    .into_any_element()
}

fn status_bar_divider() -> AnyElement {
    div()
        .w(px(1.))
        .h(px(14.))
        .flex_shrink_0()
        .bg(rgb(0xD4D4D4))
        .into_any_element()
}

fn max_drawer_content_height(viewport_height: f32) -> f32 {
    (viewport_height
        - STATUS_BAR_HEIGHT
        - DRAWER_BOTTOM_GAP
        - DRAWER_HEADER_HEIGHT
        - LOG_CONSOLE_TOP_INSET
        - DRAWER_BOTTOM_RESERVE)
        .max(LOG_CONSOLE_MIN_HEIGHT)
}

fn speed_slot(show: bool, positive: bool, text: String) -> AnyElement {
    div()
        .w(px(STATUS_SPEED_SLOT_W))
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .when(show, |el| {
            el.child(
                div()
                    .text_size(font_px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if positive { PRIMARY } else { TEXT_MUTED }))
                    .whitespace_nowrap()
                    .child(text),
            )
        })
        .into_any_element()
}

fn summary_slot(summary: Option<(String, bool)>) -> AnyElement {
    div()
        .id("status-transfer-summary")
        .w(px(STATUS_SUMMARY_SLOT_W))
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .when_some(summary, |el, (text, danger)| {
            el.child(
                div()
                    .w_full()
                    .text_size(font_px(12.))
                    .text_color(rgb(if danger { DANGER } else { TEXT_SECONDARY }))
                    .whitespace_nowrap()
                    .truncate()
                    .child(text),
            )
        })
        .into_any_element()
}

/// Transfer status cluster while the drawer is open. Occupies a fixed 219 px
/// (leading divider + speed + middle divider + summary + trailing divider and
/// four 8 px gaps); empty slots stay reserved so the switch and buttons never
/// move when transfers start, finish, or change text.
/// Collapsed transfer info: speed (when unfinished tasks exist), the read-only
/// summary, and dividers between present items.
fn transfer_info_group_collapsed(
    has_active: bool,
    speed_positive: bool,
    speed_text: String,
    summary: Option<(String, bool)>,
) -> AnyElement {
    let has_summary = summary.is_some();
    let mut group = h_flex().items_center().gap(px(8.)).flex_shrink_0();
    if has_active {
        group = group.child(speed_slot(true, speed_positive, speed_text));
    }
    if has_summary {
        if has_active {
            group = group.child(status_bar_divider());
        }
        group = group.child(summary_slot(summary));
        group = group.child(status_bar_divider());
    } else if has_active {
        group = group.child(status_bar_divider());
    }
    group.into_any_element()
}

/// Fixed-width outlined status-bar action (`全部清除`).
fn drawer_slot_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id(id)
        .w(px(STATUS_PRIMARY_SLOT_W))
        .h(px(30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .border_1()
        .text_size(font_px(12.))
        .child(label);
    if enabled {
        el = el
            .occlude()
            .cursor_pointer()
            .border_color(rgb(BORDER))
            .bg(rgb(WHITE))
            .text_color(rgb(TEXT))
            .hover(|s| s.bg(rgb(0xF2F7FC)))
            .active(|s| s.bg(rgb(0xE7F0F9)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(on_click);
    } else {
        el = el
            .border_color(rgb(DIVIDER))
            .bg(rgb(SECONDARY_BG))
            .text_color(rgb(TEXT_DISABLED));
    }
    el.into_any_element()
}

/// `筛选日志 ▾` dropdown trigger (96x24): funnel icon, label and chevron.
fn log_filter_button(
    active: bool,
    menu_open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (border, bg, fg) = if active {
        (PRIMARY, PRIMARY_SOFT, PRIMARY)
    } else if menu_open {
        (PRIMARY, WHITE, PRIMARY)
    } else {
        (BORDER, WHITE, TEXT_SECONDARY)
    };
    h_flex()
        .id("log-filter-button")
        .w(px(STATUS_PRIMARY_SLOT_W))
        .h(px(30.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .text_size(font_px(12.))
        .text_color(rgb(fg))
        .occlude()
        .cursor_pointer()
        .when(!active, |el| {
            el.hover(|s| s.bg(rgb(0xF2F7FC)))
                .active(|s| s.bg(rgb(0xE7F0F9)))
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(
            Icon::new(ExtraIcon::Funnel)
                .size(px(14.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        )
        .child(div().whitespace_nowrap().child("筛选日志"))
        .child(
            Icon::new(IconName::ChevronDown)
                .size(px(12.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        )
        .into_any_element()
}

/// `仅错误/警告` severity toggle (94x24).
fn log_only_errors_button(
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id("log-only-errors")
        .w(px(STATUS_SECONDARY_SLOT_W))
        .h(px(30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .border_1()
        .text_size(font_px(12.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child("仅错误/警告");
    if active {
        el = el
            .border_color(rgb(PRIMARY))
            .bg(rgb(PRIMARY_SOFT))
            .text_color(rgb(PRIMARY));
    } else {
        el = el
            .border_color(rgb(BORDER))
            .bg(rgb(WHITE))
            .text_color(rgb(TEXT_SECONDARY))
            .hover(|s| s.bg(rgb(0xF2F7FC)))
            .active(|s| s.bg(rgb(0xE7F0F9)));
    }
    el.into_any_element()
}

/// Copy-visible-logs icon button (24x24 slot).
fn log_copy_button(
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id("log-copy-button")
        .size(px(STATUS_COPY_SLOT_W))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.));
    if enabled {
        el = el
            .occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xE8F1FA)))
            .active(|s| s.bg(rgb(0xDCE9F7)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(on_click)
            .child(
                Icon::new(IconName::Copy)
                    .size(px(16.))
                    .text_color(rgb(TEXT_SECONDARY)),
            );
    } else {
        el = el.child(
            Icon::new(IconName::Copy)
                .size(px(16.))
                .text_color(rgb(TEXT_DISABLED)),
        );
    }
    el.into_any_element()
}

/// Fixed `日志 ∧` / `日志 ∨` toggle (64x24) at the far right. Collapsed opens
/// the log page; open collapses the drawer.
fn log_toggle_button(open: bool, view: Entity<AppShell>) -> AnyElement {
    let toggle_view = view;
    let el = h_flex()
        .id("log-drawer-toggle")
        .w(px(STATUS_LOG_BUTTON_W))
        .h(px(20.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .rounded(px(7.))
        .occlude()
        .cursor_pointer()
        .text_size(font_px(12.))
        .text_color(rgb(TEXT_SECONDARY))
        .hover(|s| s.bg(rgb(0xE8F1FA)))
        .active(|s| s.bg(rgb(0xDCE9F7)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            toggle_view.update(cx, |this, cx| {
                if open {
                    this.close_bottom_drawer(cx);
                } else {
                    this.open_drawer(DrawerPage::Log, window, cx);
                }
            });
        })
        .child(
            div()
                .line_height(font_px(16.))
                .whitespace_nowrap()
                .child("日志"),
        )
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronUp
            })
            .size(px(12.))
            .flex_shrink_0()
            .text_color(rgb(TEXT_SECONDARY)),
        );
    el.into_any_element()
}

/// Sliding 传输/日志 switch (96x24): light #E6E6E6 track, white 46x20 thumb
/// with a subtle shadow. Switching pages slides the thumb over 180 ms
/// ease-out; opening the drawer from collapsed mounts it statically.
fn drawer_page_switch(
    page: DrawerPage,
    from: Option<DrawerPage>,
    view: Entity<AppShell>,
) -> AnyElement {
    let thumb_x = |target: DrawerPage| {
        if target == DrawerPage::Transfer {
            3.0
        } else {
            DRAWER_SWITCH_W - DRAWER_THUMB_W - 3.0
        }
    };
    let target_x = thumb_x(page);
    let start_x = thumb_x(from.unwrap_or(page));
    let animate = from.is_some_and(|previous| previous != page);
    let thumb = div()
        .absolute()
        .top(px((DRAWER_SWITCH_H - DRAWER_THUMB_H) / 2.0))
        .left(px(target_x))
        .w(px(DRAWER_THUMB_W))
        .h(px(DRAWER_THUMB_H))
        .rounded(px(12.))
        .bg(rgb(WHITE))
        .shadow_sm();
    let thumb_el: AnyElement = if animate {
        thumb
            .with_animation(
                format!("drawer-page-thumb-{}", page.key()),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                move |el, t| el.left(px(start_x + (target_x - start_x) * t)),
            )
            .into_any_element()
    } else {
        thumb.into_any_element()
    };

    let mut segments = h_flex()
        .absolute()
        .top_0()
        .left_0()
        .w(px(DRAWER_SWITCH_W))
        .h(px(DRAWER_SWITCH_H));
    for target in [DrawerPage::Transfer, DrawerPage::Log] {
        let active = page == target;
        let target_view = view.clone();
        let mut segment = div()
            .id(format!("drawer-page-{}", target.key()))
            .w(px(DRAWER_SWITCH_W / 2.0))
            .h(px(DRAWER_SWITCH_H))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .cursor_pointer()
            .text_size(font_px(12.))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                target_view.update(cx, |this, cx| this.open_drawer(target, window, cx));
            })
            .child(target.label());
        if active {
            segment = segment
                .text_color(rgb(TEXT))
                .font_weight(FontWeight::SEMIBOLD);
        } else {
            segment = segment
                .text_color(rgb(TEXT_SECONDARY))
                .font_weight(FontWeight::MEDIUM);
        }
        segments = segments.child(segment);
    }

    div()
        .id("drawer-page-switch")
        .relative()
        .w(px(DRAWER_SWITCH_W))
        .h(px(DRAWER_SWITCH_H))
        .flex_shrink_0()
        .rounded(px(15.))
        .bg(rgb(0xE7EEF6))
        .border_1()
        .border_color(rgb(BORDER))
        .occlude()
        .child(thumb_el)
        .child(segments)
        .into_any_element()
}

fn level_color(level: LogLevel) -> u32 {
    match level {
        LogLevel::Error => DANGER,
        LogLevel::Warn => WARNING,
        LogLevel::Info => TEXT_SECONDARY,
        LogLevel::Debug => TEXT_DISABLED,
    }
}

fn build_log_row(entry: &LogEntry, offset_secs: i64, mono: SharedString) -> AnyElement {
    h_flex()
        .id(("log-row", entry.seq))
        .w_full()
        .h(px(LOG_ROW_HEIGHT))
        .px(px(20.))
        .gap(px(10.))
        .items_center()
        .hover(|s| s.bg(rgb(0xF2F7FC)))
        .block_mouse_except_scroll()
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .font_family(mono)
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_MUTED))
                .whitespace_nowrap()
                .child(format_local_clock(entry.time_secs, offset_secs)),
        )
        .child(
            div()
                .w(px(44.))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(level_color(entry.level)))
                .whitespace_nowrap()
                .child(entry.level.label()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(entry.message.clone()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        LOG_FILTER_MENU_H, LogModuleFilter, log_entry_visible, scrollbar_geometry,
        visible_log_indices,
    };
    use crate::logging::{LogEntry, LogLevel};

    fn entry(seq: u64, level: LogLevel, module: &str) -> LogEntry {
        LogEntry {
            seq,
            time_secs: seq,
            level,
            module: module.to_string(),
            message: format!("event=e{seq}"),
        }
    }

    #[test]
    fn module_filter_groups_cover_all_log_modules() {
        for module in ["connect", "ssh", "hostkey"] {
            assert!(LogModuleFilter::Connection.matches(module));
            assert!(!LogModuleFilter::Files.matches(module));
            assert!(!LogModuleFilter::Transfer.matches(module));
            assert!(!LogModuleFilter::Commands.matches(module));
            assert!(!LogModuleFilter::App.matches(module));
        }
        assert!(LogModuleFilter::Files.matches("fs"));
        assert!(LogModuleFilter::Transfer.matches("transfer"));
        assert!(LogModuleFilter::Commands.matches("exec"));
        for module in ["connect", "ssh", "hostkey", "fs", "transfer", "exec"] {
            assert!(!LogModuleFilter::App.matches(module));
        }
        for module in ["app", "config", "library"] {
            assert!(LogModuleFilter::App.matches(module));
            assert!(!LogModuleFilter::Connection.matches(module));
            assert!(!LogModuleFilter::Commands.matches(module));
        }
        assert!(LogModuleFilter::All.matches("anything"));
        let keys: Vec<_> = LogModuleFilter::ALL.iter().map(|f| f.key()).collect();
        let mut dedup = keys.clone();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(keys.len(), dedup.len());
        let labels: Vec<_> = LogModuleFilter::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(labels, vec!["全部", "连接", "文件", "传输", "命令", "应用"]);
        assert_eq!(
            LOG_FILTER_MENU_H,
            22.0 + LogModuleFilter::ALL.len() as f32 * 30.0 + 12.0
        );
    }

    #[test]
    fn visible_log_indices_apply_module_and_severity_filters_in_order() {
        let entries = vec![
            entry(1, LogLevel::Info, "connect"),
            entry(2, LogLevel::Warn, "connect"),
            entry(3, LogLevel::Error, "fs"),
            entry(4, LogLevel::Debug, "fs"),
            entry(5, LogLevel::Info, "transfer"),
            entry(6, LogLevel::Error, "app"),
            entry(7, LogLevel::Warn, "hostkey"),
            entry(8, LogLevel::Info, "ssh"),
            entry(9, LogLevel::Info, "exec"),
            entry(10, LogLevel::Warn, "exec"),
        ];
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::All, false),
            vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Connection, false),
            vec![0, 1, 6, 7]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Files, false),
            vec![2, 3]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Transfer, false),
            vec![4]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Commands, false),
            vec![8, 9]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::App, false),
            vec![5]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::All, true),
            vec![1, 2, 5, 6, 9]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Connection, true),
            vec![1, 6]
        );
        assert_eq!(
            visible_log_indices(&entries, LogModuleFilter::Commands, true),
            vec![9]
        );
        assert!(
            visible_log_indices(&entries, LogModuleFilter::Files, true)
                .iter()
                .all(|&index| log_entry_visible(&entries[index], LogModuleFilter::Files, true))
        );
        assert!(!log_entry_visible(&entries[0], LogModuleFilter::All, true));
    }

    #[test]
    fn scrollbar_geometry_hides_when_content_fits_and_clamps() {
        assert!(scrollbar_geometry(240.0, 240.0, 0.0).is_none());
        assert!(scrollbar_geometry(0.0, 100.0, 0.0).is_none());
        let half = scrollbar_geometry(240.0, 480.0, 120.0).unwrap();
        assert_eq!(half.thumb_height, 120.0);
        assert_eq!(half.thumb_top, 60.0);
        let bottom = scrollbar_geometry(240.0, 480.0, 9999.0).unwrap();
        assert_eq!(bottom.offset, 240.0);
        assert_eq!(bottom.thumb_top, 120.0);
    }
}
