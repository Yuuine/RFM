//! Global bottom status bar and the shared bottom drawer (transfer / log).
//!
//! The status bar is a single 32 px row on every screen. On remote tabs its
//! left side is a fixed connection/SFTP rail aligned with the navigation
//! sidebar, followed by the file summary and search feedback; the active
//! transfer summary and always-visible 传输 / 日志 buttons occupy the right
//! side. Each button opens its page, clicking the active page collapses the
//! drawer, and clicking the other page switches it. Open, the separate
//! floating drawer header holds the shared 传输/日志 switch, page actions and
//! close button; the drawer sits flush on the status bar with 10 px side
//! insets, top rounded corners and its body starts directly below the header.
//! Entries come from the shared in-memory [`crate::logging::LogBuffer`].

use std::time::Instant;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::{
    DEFAULT_DRAWER_HEIGHT, DrawerPage, MAX_DRAWER_HEIGHT, MIN_DRAWER_HEIGHT, SettingsStore,
};
use crate::logging::{LOG_BUFFER_CAPACITY, LogEntry, LogLevel};
use crate::ssh::ConnectionState;
use crate::ui::components::{SegmentedOption, segmented_control_colored};
use crate::ui::files::selection_summary;
use crate::ui::font_scale::{current_scale, font_px};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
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
/// Horizontal inset of the floating drawer from the window's left/right edges.
const DRAWER_SIDE_MARGIN: f32 = 10.0;
/// Vertical gap between the floating drawer panel and the status bar below it.
/// Zero keeps the panel flush on the status bar so no underlying file row shows
/// through; shared with the toast offset in `src/ui/overlays.rs`.
pub(crate) const DRAWER_BOTTOM_GAP: f32 = 0.0;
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

/// Status-bar and drawer-header slot widths (1120 px baseline). Text-bearing
/// slots grow with the active font scale so large levels never clip labels.
const STATUS_CLEAR_SLOT_W: f32 = 96.0;
const STATUS_FILTER_SLOT_W: f32 = 112.0;
const STATUS_ONLY_ERRORS_SLOT_W: f32 = 94.0;
const STATUS_COPY_SLOT_W: f32 = 28.0;
const STATUS_CLOSE_SLOT_W: f32 = 28.0;
const STATUS_SPEED_SLOT_W: f32 = 68.0;
const STATUS_SUMMARY_SLOT_W: f32 = 116.0;
const STATUS_ACTION_GAP: f32 = 8.0;
/// Fixed horizontal chrome around the filter and severity labels (icon gaps,
/// chevron, button padding and safety margin).
const STATUS_FILTER_CHROME_W: f32 = 60.0;
const STATUS_ONLY_ERRORS_CHROME_W: f32 = 12.0;
/// Drawer header horizontal padding.
const DRAWER_HEADER_PAD_X: f32 = 12.0;
/// Status-bar spacing constants used by the overflow budget: trailing gap
/// after the connection rail (5 px margin + 8 px bar gap), right inset, outer
/// padding on non-remote screens and the minimum width reserved for the file
/// summary.
const STATUS_RAIL_TRAILING_GAP: f32 = 13.0;
const STATUS_RIGHT_INSET: f32 = 12.0;
const STATUS_BAR_PAD_X: f32 = 16.0;
const STATUS_LEFT_SUMMARY_MIN_W: f32 = 120.0;
/// Icon, gap, horizontal padding, border and safety margin around the
/// centered search pill.
const SEARCH_PILL_CHROME_W: f32 = 48.0;
/// Log filter dropdown menu size (header 22 + six 30 px options + padding).
const LOG_FILTER_MENU_W: f32 = 152.0;
const LOG_FILTER_MENU_H: f32 = 214.0;

/// Approximate rendered width of a short status-bar label at `font_size`.
fn status_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { 0.62 } else { 1.0 })
        .sum::<f32>()
        * font_size
}

fn large_font_scale(scale: f32) -> f32 {
    scale.max(1.0)
}

fn log_filter_slot_width(scale: f32) -> f32 {
    let intrinsic = status_text_width("筛选日志", 12.0 * scale) + STATUS_FILTER_CHROME_W;
    STATUS_FILTER_SLOT_W.max(intrinsic).ceil()
}

fn log_only_errors_slot_width(scale: f32) -> f32 {
    let intrinsic = status_text_width("仅错误/警告", 12.0 * scale) + STATUS_ONLY_ERRORS_CHROME_W;
    STATUS_ONLY_ERRORS_SLOT_W.max(intrinsic).ceil()
}

fn log_header_actions_width(scale: f32) -> f32 {
    log_filter_slot_width(scale)
        + log_only_errors_slot_width(scale)
        + STATUS_COPY_SLOT_W
        + STATUS_CLOSE_SLOT_W
        + STATUS_ACTION_GAP * 3.0
}

fn speed_slot_width(text: &str, scale: f32) -> f32 {
    let base = STATUS_SPEED_SLOT_W * large_font_scale(scale);
    let intrinsic = status_text_width(text, 12.5 * scale) + 2.0;
    base.max(intrinsic).ceil()
}

fn summary_slot_width(text: &str, scale: f32) -> f32 {
    let base = STATUS_SUMMARY_SLOT_W * large_font_scale(scale);
    let intrinsic = status_text_width(text, 12.0 * scale) + 2.0;
    base.max(intrinsic).ceil()
}

fn drawer_button_width(label: &str, scale: f32, badge: Option<usize>) -> f32 {
    let mut width = 14.0 + 6.0 + 15.0 + status_text_width(label, 12.0 * scale) + 2.0;
    if let Some(count) = badge {
        let badge_width = (status_text_width(&count.to_string(), 11.0 * scale) + 8.0).max(17.0);
        width += 6.0 + 2.0 + badge_width;
    }
    width.ceil()
}

fn info_group_width(
    show_speed: bool,
    show_summary: bool,
    speed_width: f32,
    summary_width: f32,
    gap: f32,
) -> f32 {
    match (show_speed, show_summary) {
        (true, true) => speed_width + summary_width + 2.0 + gap * 3.0,
        (true, false) => speed_width + 1.0 + gap,
        (false, true) => summary_width + 1.0 + gap,
        (false, false) => 0.0,
    }
}

/// Chooses which optional transfer details fit beside the two always-visible
/// drawer buttons. The long summary is hidden first, then speed; buttons,
/// badge and centered search status are never part of this decision.
fn fit_transfer_info(
    available_width: f32,
    has_speed: bool,
    has_summary: bool,
    speed_width: f32,
    summary_width: f32,
    buttons_width: f32,
    gap: f32,
) -> (bool, bool) {
    let required = |show_speed: bool, show_summary: bool| {
        if show_speed || show_summary {
            info_group_width(show_speed, show_summary, speed_width, summary_width, gap)
                + gap * 2.0
                + buttons_width
        } else {
            buttons_width + gap
        }
    };
    if has_speed && has_summary && required(true, true) <= available_width {
        return (true, true);
    }
    if has_speed && required(true, false) <= available_width {
        return (true, false);
    }
    if has_summary && required(false, true) <= available_width {
        return (false, true);
    }
    (false, false)
}

/// Width available to the right-side transfer/status cluster. With a centered
/// search pill the two side columns split the leftover width equally; without
/// one, the rail and a minimum file summary are reserved first.
fn status_right_available(
    viewport_width: f32,
    rail_width: Option<f32>,
    center_width: Option<f32>,
    gap: f32,
) -> f32 {
    match center_width {
        Some(center) => ((viewport_width - center - gap * 2.0) / 2.0 - STATUS_RIGHT_INSET).max(0.0),
        None => match rail_width {
            Some(rail) => (viewport_width
                - rail
                - STATUS_RAIL_TRAILING_GAP
                - gap
                - STATUS_RIGHT_INSET
                - STATUS_LEFT_SUMMARY_MIN_W)
                .max(0.0),
            None => {
                (viewport_width - STATUS_BAR_PAD_X * 2.0 - gap * 2.0 - STATUS_LEFT_SUMMARY_MIN_W)
                    .max(0.0)
            }
        },
    }
}

fn search_status_pill_width(text: &str, scale: f32) -> f32 {
    (status_text_width(text, 12.0 * scale) + SEARCH_PILL_CHROME_W).ceil()
}

/// Connection-rail state font size, clamped to the Web rail's 11–13 px range
/// so maximum font scaling still fits the compact 177 px rail.
fn rail_state_font_size(scale: f32) -> f32 {
    (12.5 * scale).clamp(11., 13.)
}

/// Width needed by the remote connection rail's icon, labels, gaps and
/// horizontal padding.
#[cfg(test)]
fn remote_rail_content_width(state_label: &str, sftp_label: &str, scale: f32) -> f32 {
    let pad_left = 12.0;
    let pad_right = 10.0;
    let icon = 15.0;
    let gaps = 6.0 + 6.0 + 2.0;
    icon + gaps
        + status_text_width(state_label, rail_state_font_size(scale))
        + status_text_width(sftp_label, 11.0)
        + pad_left
        + pad_right
}

/// Width of one drawer 传输/日志 tab: leading icon, gap, label and horizontal
/// breathing room; grows with the active font scale.
fn drawer_segment_width(label: &str, scale: f32) -> f32 {
    (14.0 + 5.0 + status_text_width(label, 13.0 * scale) + 20.0).ceil()
}

/// Result of clicking one of the always-visible status-bar drawer buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DrawerToggleAction {
    Open(DrawerPage),
    Close,
}

/// Same page while open collapses; another page (or a closed drawer) opens
/// the clicked page.
fn drawer_toggle_action(
    open: bool,
    current: DrawerPage,
    clicked: DrawerPage,
) -> DrawerToggleAction {
    if open && current == clicked {
        DrawerToggleAction::Close
    } else {
        DrawerToggleAction::Open(clicked)
    }
}

/// Centered recursive-search pill together with its estimated width for the
/// status-bar overflow budget.
struct CenteredSearchStatus {
    element: AnyElement,
    width: f32,
}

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

    /// Drawer content height clamped to the current viewport (excluding the
    /// drawer header). Shared by the drawer render, filter-menu anchoring and
    /// external overlay callers such as toolbar toasts.
    pub(crate) fn effective_drawer_height(&self, viewport_height: f32) -> f32 {
        effective_drawer_height_for(self.log_console.height, viewport_height)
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
    /// open. Already showing `page` keeps it open unchanged.
    pub(crate) fn open_drawer(
        &mut self,
        page: DrawerPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.log_console.open || self.log_console.page != page {
            self.log_console.open = true;
            self.log_console.page = page;
            self.log_console.filter_menu_open = false;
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
        match drawer_toggle_action(self.log_console.open, self.log_console.page, page) {
            DrawerToggleAction::Close => self.close_bottom_drawer(cx),
            DrawerToggleAction::Open(target) => self.open_drawer(target, window, cx),
        }
    }

    /// Esc closes the shared bottom drawer when no higher modal/menu is open.
    pub(crate) fn close_log_console(&mut self, cx: &mut Context<Self>) -> bool {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.filter_menu_open = false;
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

    /// Global bottom status bar shown on every screen (32 px). On remote tabs
    /// a fixed rail aligned with the navigation sidebar shows connection and
    /// SFTP state; the right side keeps the live transfer cluster and two
    /// always-visible 传输 / 日志 buttons. Each button opens its page, clicking
    /// the active page collapses the drawer, and clicking the other switches.
    pub(crate) fn render_global_status_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let open = self.log_console.open;
        let page = self.log_console.page;
        let corner_radii = gpui_kit::component::window_corner_radii(window, cx);
        let remote = matches!(self.active.ui.screen, Screen::Remote(_));
        let viewport_width = f32::from(window.viewport_size().width);
        let remote_rail_width = crate::ui::palette::nav_width(viewport_width);
        let scale = current_scale();
        let mut bar = h_flex()
            .id("global-status-bar")
            .relative()
            .items_center()
            .w_full()
            .h(px(STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(STATUS_BG))
            .rounded_bl(corner_radii.bottom_left)
            .rounded_br(corner_radii.bottom_right)
            .border_t_1()
            .border_color(rgb(STATUS_BORDER))
            .overflow_hidden()
            .gap(px(STATUS_ACTION_GAP));
        if remote {
            bar = bar.pl(px(0.)).pr(px(0.));
        } else {
            bar = bar.pl(px(16.)).pr(px(16.));
        }

        let mut rail =
            remote.then(|| self.status_bar_remote_rail(remote_rail_width, viewport_width, scale));
        let mut left = h_flex().items_center().gap(px(STATUS_ACTION_GAP)).min_w_0();
        let mut center_status: Option<AnyElement> = None;
        let mut center_width: Option<f32> = None;
        match &self.active.ui.screen {
            Screen::Remote(_) => {
                let (items, status) = self.status_bar_remote_left(scale);
                if let Some(status) = status {
                    center_width = Some(status.width);
                    center_status = Some(status.element);
                }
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
                        render_icon(UiIcon::Settings, IconSlot::Inline)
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
                        render_icon(UiIcon::Info, IconSlot::Inline).text_color(rgb(TEXT_SECONDARY)),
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
        let unfinished = tasks
            .iter()
            .filter(|task| !task.status.is_finished())
            .count();
        let transfer_badge = (unfinished > 0).then_some(unfinished);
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
        let speed_slot_w = speed_slot_width(&speed_text, scale);
        let summary_slot_w = summary
            .as_ref()
            .map(|(text, _)| summary_slot_width(text, scale))
            .unwrap_or(0.0);
        let buttons_width = drawer_button_width("传输", scale, transfer_badge)
            + drawer_button_width("日志", scale, None);
        let available_right = status_right_available(
            viewport_width,
            remote.then_some(remote_rail_width),
            center_width,
            STATUS_ACTION_GAP,
        );
        let (show_speed, show_summary) = fit_transfer_info(
            available_right,
            has_active,
            summary.is_some(),
            speed_slot_w,
            summary_slot_w,
            buttons_width,
            STATUS_ACTION_GAP,
        );

        let mut right = h_flex()
            .items_center()
            .gap(px(STATUS_ACTION_GAP))
            .flex_shrink_0();
        if show_speed || show_summary {
            right = right.child(transfer_info_group_collapsed(
                show_speed,
                speed_positive,
                speed_text,
                speed_slot_w,
                show_summary,
                summary,
                summary_slot_w,
            ));
        }
        let transfer_view = view.clone();
        right = right.child(status_drawer_button(
            "transfer-drawer-toggle",
            "传输",
            UiIcon::Transfer,
            open && page == DrawerPage::Transfer,
            transfer_badge,
            move |_, window, cx| {
                transfer_view.update(cx, |this, cx| {
                    this.toggle_drawer_page(DrawerPage::Transfer, window, cx);
                });
            },
        ));
        let log_view = view;
        right = right.child(status_drawer_button(
            "log-drawer-toggle",
            "日志",
            UiIcon::Log,
            open && page == DrawerPage::Log,
            None,
            move |_, window, cx| {
                log_view.update(cx, |this, cx| {
                    this.toggle_drawer_page(DrawerPage::Log, window, cx);
                });
            },
        ));

        if let Some(center) = center_status {
            // Equal-flex side columns keep the search status pill centered in
            // the full status bar. The rail lives in the left column so it
            // stays flush with the window edge; the right column adds its own
            // inset so both columns keep the same width.
            let mut left_column = h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(STATUS_ACTION_GAP))
                .overflow_hidden();
            if let Some(rail) = rail.take() {
                left_column = left_column.child(rail);
            }
            left_column = left_column.child(left);
            bar.child(left_column).child(center).child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .child(right.pr(px(STATUS_RIGHT_INSET))),
            )
        } else if let Some(rail) = rail {
            bar.child(rail)
                .child(left.flex_1().min_w_0().overflow_hidden())
                .child(right.pr(px(STATUS_RIGHT_INSET)))
        } else {
            bar.child(left).child(div().flex_1()).child(right)
        }
    }

    /// Fixed connection/SFTP status rail under the left navigation column on
    /// remote tabs.
    fn status_bar_remote_rail(
        &self,
        rail_width: f32,
        viewport_width: f32,
        scale: f32,
    ) -> AnyElement {
        let reconnecting = self.active.ui.reconnect.is_some();
        let disconnecting = self.active.ui.state == ConnectionState::Disconnecting;
        let connected = !reconnecting && !disconnecting;
        let (state_label, state_color, sftp_label, sftp_color) = if connected {
            ("已连接", TEXT_SECONDARY, "SFTP 就绪", TEXT_MUTED)
        } else if reconnecting {
            ("重连中", WARNING, "SFTP 不可用", WARNING)
        } else {
            ("正在断开", TEXT_DISABLED, "SFTP 不可用", TEXT_DISABLED)
        };
        let icon_color = if connected {
            SUCCESS
        } else if reconnecting {
            WARNING
        } else {
            TEXT_DISABLED
        };
        let pad_left = if viewport_width <= 1080.0 { 12. } else { 14. };
        h_flex()
            .id("status-connection-rail")
            .h_full()
            .w(px(rail_width))
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .pl(px(pad_left))
            .pr(px(10.))
            .mr(px(5.))
            .bg(rgb(NAV_BG))
            .border_r_1()
            .border_color(rgb(NAV_BORDER))
            .overflow_hidden()
            .child(
                render_icon(UiIcon::Shield, IconSlot::Custom(15.))
                    .flex_shrink_0()
                    .text_color(rgb(icon_color)),
            )
            .child(
                div()
                    .text_size(px(rail_state_font_size(scale)))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(16.))
                    .text_color(rgb(state_color))
                    .whitespace_nowrap()
                    .child(state_label),
            )
            .child(
                div()
                    .ml(px(2.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(rgb(sftp_color))
                    .whitespace_nowrap()
                    .child(sftp_label),
            )
            .into_any_element()
    }

    fn status_bar_remote_left(
        &self,
        scale: f32,
    ) -> (Vec<AnyElement>, Option<CenteredSearchStatus>) {
        let total = self.active.remote.visible_unfiltered_len();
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
            .map(|text| CenteredSearchStatus {
                width: search_status_pill_width(&text, scale),
                element: search_status_pill(&self.active.search, text, scale),
            })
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
            div()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(format!("{total} 项"))
                .into_any_element(),
        ];
        if !selected.is_empty() {
            items.push(status_bar_divider());
            items.push(
                div()
                    .text_size(font_px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(PRIMARY))
                    .whitespace_nowrap()
                    .child(selected)
                    .into_any_element(),
            );
        }
        if let Some(text) = filter_text {
            items.push(status_bar_divider());
            items.push(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(text)
                    .into_any_element(),
            );
        }
        (items, center_status)
    }

    /// Shared bottom drawer (transfer / log pages), rendered only when open,
    /// flush above the persistent 32 px status bar. It keeps 10 px horizontal
    /// insets, top-only rounded corners and the floating shadow, while the
    /// square bottom edge meets the status bar without exposing file rows.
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
        let height = self.effective_drawer_height(viewport_height);
        let panel_height = height + DRAWER_HEADER_HEIGHT;
        let tasks = self.active.transfer_snapshot.tasks.clone();
        let scale = current_scale();

        let mut actions = h_flex()
            .items_center()
            .gap(px(STATUS_ACTION_GAP))
            .flex_shrink_0();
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
            let filter_label = if self.log_console.module_filter == LogModuleFilter::All {
                "筛选日志"
            } else {
                self.log_console.module_filter.label()
            };
            actions = actions.child(log_filter_button(
                filter_label,
                log_filter_slot_width(scale),
                self.log_console.module_filter != LogModuleFilter::All,
                self.log_console.filter_menu_open,
                move |_, window, cx| {
                    filter_view.update(cx, |this, cx| this.toggle_log_filter_menu(window, cx));
                },
            ));
            let only_view = view.clone();
            actions = actions.child(log_only_errors_button(
                log_only_errors_slot_width(scale),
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
        let close_view = view.clone();
        actions = actions.child(drawer_close_button(move |_, _, cx| {
            close_view.update(cx, |this, cx| this.close_bottom_drawer(cx));
        }));
        let header = h_flex()
            .id("drawer-header")
            .h(px(DRAWER_HEADER_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap(px(STATUS_ACTION_GAP))
            .px(px(DRAWER_HEADER_PAD_X))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(drawer_page_switch(page, view.clone(), scale))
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
                    .gap(px(10.))
                    .child(
                        render_icon(UiIcon::Log, IconSlot::Custom(26.))
                            .text_color(rgb(TEXT_DISABLED)),
                    )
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
            drawer_content = drawer_content.pb(px(12.));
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
                .bottom(px(drawer_bottom_offset()))
                .child(
                    v_flex()
                        .id("bottom-drawer-panel")
                        .relative()
                        .w_full()
                        .h(px(panel_height))
                        .rounded_tl(px(12.))
                        .rounded_tr(px(12.))
                        .bg(rgb(WHITE))
                        .border_1()
                        .border_color(rgb(INPUT_BORDER))
                        .shadow_md()
                        .overflow_hidden()
                        .occlude()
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
        let drawer_height = self.effective_drawer_height(vh);
        // Actions are right-aligned inside the drawer header at
        // `DRAWER_HEADER_PAD_X`: filter + severity + copy + close and gaps.
        // Their widths grow with the active font scale, so anchor the menu
        // with the same dynamic total.
        let actions_width = log_header_actions_width(current_scale());
        let x = (vw - DRAWER_SIDE_MARGIN - DRAWER_HEADER_PAD_X - actions_width)
            .clamp(8.0, (vw - LOG_FILTER_MENU_W - 8.0).max(8.0));
        let top = log_filter_menu_top(vh, drawer_height);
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
                    render_icon(UiIcon::Check, IconSlot::Inline)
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
fn search_status_pill(search: &SearchState, text: String, scale: f32) -> AnyElement {
    let failed = search.error.is_some();
    let pending = search.is_pending();
    let (bg, border, fg) = if failed {
        (WARNING_BG, 0xF1D08A, WARNING)
    } else {
        (PRIMARY_SOFT, PRIMARY_BORDER, PRIMARY)
    };
    let pill_height = (20.0 * large_font_scale(scale)).ceil();
    let mut pill = h_flex()
        .id("remote-search-status")
        .h(px(pill_height))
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
            render_icon(UiIcon::Warning, IconSlot::Custom(12.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        );
    } else if pending {
        pill = pill.child(spinner("spinner-search-status", 12., rgb(fg)));
    } else {
        pill = pill.child(
            render_icon(UiIcon::Search, IconSlot::Custom(12.))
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
        .bg(rgb(STATUS_BORDER))
        .into_any_element()
}

/// Bottom offset of the floating drawer from the window bottom: it rests on
/// top of the persistent status bar with no extra vertical gap.
fn drawer_bottom_offset() -> f32 {
    STATUS_BAR_HEIGHT + DRAWER_BOTTOM_GAP
}

/// Top edge of the floating drawer panel for a viewport and panel height.
fn drawer_panel_top(viewport_height: f32, panel_height: f32) -> f32 {
    viewport_height - drawer_bottom_offset() - panel_height
}

/// Anchor Y for the log filter dropdown below the drawer header.
fn log_filter_menu_top(viewport_height: f32, drawer_height: f32) -> f32 {
    drawer_panel_top(viewport_height, drawer_height + DRAWER_HEADER_HEIGHT)
        + DRAWER_HEADER_HEIGHT
        + 4.0
}

fn max_drawer_content_height(viewport_height: f32) -> f32 {
    (viewport_height
        - drawer_bottom_offset()
        - DRAWER_HEADER_HEIGHT
        - LOG_CONSOLE_TOP_INSET
        - DRAWER_BOTTOM_RESERVE)
        .max(LOG_CONSOLE_MIN_HEIGHT)
}

fn effective_drawer_height_for(stored_height: f32, viewport_height: f32) -> f32 {
    stored_height.clamp(
        LOG_CONSOLE_MIN_HEIGHT,
        max_drawer_content_height(viewport_height),
    )
}

fn speed_slot(show: bool, positive: bool, text: String, slot_width: f32) -> AnyElement {
    div()
        .w(px(slot_width))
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

fn summary_slot(summary: Option<(String, bool)>, slot_width: f32) -> AnyElement {
    div()
        .id("status-transfer-summary")
        .w(px(slot_width))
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

/// Transfer status cluster: speed (when shown), the read-only summary (when
/// shown), and dividers between present items.
fn transfer_info_group_collapsed(
    show_speed: bool,
    speed_positive: bool,
    speed_text: String,
    speed_width: f32,
    show_summary: bool,
    summary: Option<(String, bool)>,
    summary_width: f32,
) -> AnyElement {
    let summary = if show_summary { summary } else { None };
    let has_summary = summary.is_some();
    let mut group = h_flex().items_center().gap(px(8.)).flex_shrink_0();
    if show_speed {
        group = group.child(speed_slot(true, speed_positive, speed_text, speed_width));
    }
    if has_summary {
        if show_speed {
            group = group.child(status_bar_divider());
        }
        group = group.child(summary_slot(summary, summary_width));
        group = group.child(status_bar_divider());
    } else if show_speed {
        group = group.child(status_bar_divider());
    }
    group.into_any_element()
}

/// Always-visible status-bar drawer button: icon, label and optional unfinished
/// task badge. Shows the active page with the shared blue soft highlight.
fn status_drawer_button(
    id: &'static str,
    label: &'static str,
    icon: UiIcon,
    active: bool,
    badge: Option<usize>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let fg = if active { PRIMARY } else { TEXT_SECONDARY };
    let mut el = h_flex()
        .id(id)
        .h(px(25.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(7.))
        .rounded(px(6.))
        .occlude()
        .cursor_pointer()
        .text_size(font_px(12.))
        .text_color(rgb(fg))
        .when(active, |el| {
            el.bg(rgb(PRIMARY_SOFT)).font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |el| {
            el.hover(|s| s.bg(rgb(0xEAF2FB)))
                .active(|s| s.bg(rgb(0xE1ECF8)))
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(
            render_icon(icon, IconSlot::Custom(15.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        )
        .child(
            div()
                .line_height(font_px(16.))
                .whitespace_nowrap()
                .child(label),
        );
    if let Some(count) = badge {
        el = el.child(
            div()
                .min_w(px(17.))
                .h(px(16.))
                .ml(px(2.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .bg(rgb(if active { 0xD6E7FB } else { PRIMARY_SOFT }))
                .text_size(font_px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(16.))
                .text_color(rgb(PRIMARY))
                .child(count.to_string()),
        );
    }
    el.into_any_element()
}

/// Fixed-width outlined drawer-header action (`全部清除`).
fn drawer_slot_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id(id)
        .w(px(STATUS_CLEAR_SLOT_W))
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .border_1()
        .text_size(font_px(12.))
        .child(label);
    if enabled {
        el = el
            .occlude()
            .cursor_pointer()
            .border_color(rgb(BORDER))
            .bg(rgb(WHITE))
            .text_color(rgb(TEXT_SECONDARY))
            .hover(|s| {
                s.bg(rgb(SECONDARY_BG))
                    .border_color(rgb(INPUT_BORDER))
                    .text_color(rgb(TEXT))
            })
            .active(|s| s.bg(rgb(0xE7F0F9)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(on_click);
    } else {
        el = el
            .border_color(rgb(DIVIDER))
            .bg(rgb(0xF8FAFC))
            .text_color(rgb(TEXT_DISABLED));
    }
    el.into_any_element()
}

/// `筛选日志 ▾` / active-module dropdown trigger (112 px baseline, widening
/// with the active font scale): funnel icon, label and chevron.
fn log_filter_button(
    label: &'static str,
    slot_width: f32,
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
        .w(px(slot_width))
        .h(px(28.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .text_size(font_px(12.))
        .text_color(rgb(fg))
        .occlude()
        .cursor_pointer()
        .when(!active, |el| {
            el.hover(|s| {
                s.bg(rgb(SECONDARY_BG))
                    .border_color(rgb(INPUT_BORDER))
                    .text_color(rgb(TEXT))
            })
            .active(|s| s.bg(rgb(0xE7F0F9)))
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(
            render_icon(UiIcon::Filter, IconSlot::Inline)
                .flex_shrink_0()
                .text_color(rgb(fg)),
        )
        .child(div().whitespace_nowrap().child(label))
        .child(
            render_icon(UiIcon::ChevronDown, IconSlot::Custom(12.))
                .flex_shrink_0()
                .text_color(rgb(fg)),
        )
        .into_any_element()
}

/// `仅错误/警告` severity toggle (94 px baseline, widening with large fonts).
fn log_only_errors_button(
    slot_width: f32,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id("log-only-errors")
        .w(px(slot_width))
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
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
            .hover(|s| {
                s.bg(rgb(SECONDARY_BG))
                    .border_color(rgb(INPUT_BORDER))
                    .text_color(rgb(TEXT))
            })
            .active(|s| s.bg(rgb(0xE7F0F9)));
    }
    el.into_any_element()
}

/// Copy-visible-logs icon button (28x28).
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
        .rounded(px(7.));
    if enabled {
        el = el
            .occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(SECONDARY_BG)).text_color(rgb(TEXT)))
            .active(|s| s.bg(rgb(0xDCE9F7)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(on_click)
            .child(
                render_icon(UiIcon::Copy, IconSlot::Custom(15.)).text_color(rgb(TEXT_SECONDARY)),
            );
    } else {
        el = el
            .child(render_icon(UiIcon::Copy, IconSlot::Custom(15.)).text_color(rgb(TEXT_DISABLED)));
    }
    el.into_any_element()
}

/// Drawer-header close icon button (28x28), matching the prototype header.
fn drawer_close_button(
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    h_flex()
        .id("drawer-close-button")
        .size(px(STATUS_CLOSE_SLOT_W))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SECONDARY_BG)))
        .active(|s| s.bg(rgb(0xDCE9F7)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(render_icon(UiIcon::Close, IconSlot::Menu).text_color(rgb(TEXT_SECONDARY)))
        .into_any_element()
}

/// 传输/日志 switch using the shared segmented control with distinct leading
/// icons and a blue-active label (matches the Web drawer header).
fn drawer_page_switch(page: DrawerPage, view: Entity<AppShell>, scale: f32) -> Div {
    let options = [
        SegmentedOption {
            id: "drawer-page-transfer".to_string(),
            value: DrawerPage::Transfer,
            label: DrawerPage::Transfer.label().into(),
            width: drawer_segment_width(DrawerPage::Transfer.label(), scale),
            icon: Some(UiIcon::Transfer),
        },
        SegmentedOption {
            id: "drawer-page-log".to_string(),
            value: DrawerPage::Log,
            label: DrawerPage::Log.label().into(),
            width: drawer_segment_width(DrawerPage::Log.label(), scale),
            icon: Some(UiIcon::Log),
        },
    ];
    segmented_control_colored(&options, page, true, PRIMARY, move |target, window, cx| {
        view.update(cx, |this, cx| this.open_drawer(target, window, cx));
    })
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
        .px(px(16.))
        .gap(px(10.))
        .items_center()
        .font_family(mono)
        .hover(|s| s.bg(rgb(SECONDARY_BG)))
        .block_mouse_except_scroll()
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .line_height(font_px(18.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(format_local_clock(entry.time_secs, offset_secs)),
        )
        .child(
            div()
                .w(px(44.))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .line_height(font_px(18.))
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
                .line_height(font_px(18.))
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
        DRAWER_BOTTOM_GAP, DRAWER_HEADER_HEIGHT, DRAWER_SIDE_MARGIN, DrawerToggleAction,
        LOG_CONSOLE_MIN_HEIGHT, LOG_FILTER_MENU_H, LogModuleFilter, STATUS_ACTION_GAP,
        STATUS_FILTER_SLOT_W, STATUS_ONLY_ERRORS_SLOT_W, STATUS_SPEED_SLOT_W,
        STATUS_SUMMARY_SLOT_W, drawer_bottom_offset, drawer_button_width, drawer_panel_top,
        drawer_segment_width, drawer_toggle_action, effective_drawer_height_for, fit_transfer_info,
        log_entry_visible, log_filter_menu_top, log_filter_slot_width, log_header_actions_width,
        log_only_errors_slot_width, max_drawer_content_height, rail_state_font_size,
        remote_rail_content_width, scrollbar_geometry, search_status_pill_width, speed_slot_width,
        status_right_available, status_text_width, summary_slot_width, visible_log_indices,
    };
    use crate::config::{DEFAULT_DRAWER_HEIGHT, DrawerPage, MAX_DRAWER_HEIGHT};
    use crate::logging::{LogEntry, LogLevel};
    use crate::ui::palette::STATUS_BAR_HEIGHT;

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
    fn status_bar_buttons_open_switch_and_collapse_the_shared_drawer() {
        assert_eq!(
            drawer_toggle_action(false, DrawerPage::Transfer, DrawerPage::Transfer),
            DrawerToggleAction::Open(DrawerPage::Transfer)
        );
        assert_eq!(
            drawer_toggle_action(false, DrawerPage::Transfer, DrawerPage::Log),
            DrawerToggleAction::Open(DrawerPage::Log)
        );
        assert_eq!(
            drawer_toggle_action(true, DrawerPage::Transfer, DrawerPage::Log),
            DrawerToggleAction::Open(DrawerPage::Log)
        );
        assert_eq!(
            drawer_toggle_action(true, DrawerPage::Log, DrawerPage::Transfer),
            DrawerToggleAction::Open(DrawerPage::Transfer)
        );
        assert_eq!(
            drawer_toggle_action(true, DrawerPage::Transfer, DrawerPage::Transfer),
            DrawerToggleAction::Close
        );
        assert_eq!(
            drawer_toggle_action(true, DrawerPage::Log, DrawerPage::Log),
            DrawerToggleAction::Close
        );
    }

    #[test]
    fn effective_drawer_height_clamps_to_the_viewport() {
        assert_eq!(max_drawer_content_height(720.0), 430.0);
        assert_eq!(max_drawer_content_height(640.0), 350.0);
        assert_eq!(
            effective_drawer_height_for(DEFAULT_DRAWER_HEIGHT, 720.0),
            DEFAULT_DRAWER_HEIGHT
        );
        assert_eq!(effective_drawer_height_for(MAX_DRAWER_HEIGHT, 720.0), 430.0);
        assert_eq!(effective_drawer_height_for(MAX_DRAWER_HEIGHT, 640.0), 350.0);
        assert_eq!(
            effective_drawer_height_for(10.0, 720.0),
            LOG_CONSOLE_MIN_HEIGHT
        );
    }

    #[test]
    fn drawer_sits_flush_on_status_bar_and_overlay_offsets_follow() {
        assert_eq!(DRAWER_BOTTOM_GAP, 0.0);
        assert_eq!(drawer_bottom_offset(), STATUS_BAR_HEIGHT);
        assert_eq!(drawer_bottom_offset(), 32.0);
        assert_eq!(DRAWER_SIDE_MARGIN, 10.0);

        // Maximum and default-height panels at both supported viewport sizes
        // keep their bottom edge exactly on the status bar top.
        for (
            viewport,
            max_height,
            expected_max_top,
            expected_default_top,
            expected_default_filter_top,
        ) in [
            (720.0, 430.0, 214.0, 364.0, 412.0),
            (640.0, 350.0, 214.0, 284.0, 332.0),
        ] {
            assert_eq!(max_drawer_content_height(viewport), max_height);
            let max_panel_height = max_height + DRAWER_HEADER_HEIGHT;
            assert_eq!(
                drawer_panel_top(viewport, max_panel_height) + max_panel_height,
                viewport - STATUS_BAR_HEIGHT
            );
            assert_eq!(
                drawer_panel_top(viewport, max_panel_height),
                expected_max_top
            );
            let default_panel_height = DEFAULT_DRAWER_HEIGHT + DRAWER_HEADER_HEIGHT;
            assert_eq!(
                drawer_panel_top(viewport, default_panel_height),
                expected_default_top
            );
            assert_eq!(
                log_filter_menu_top(viewport, DEFAULT_DRAWER_HEIGHT),
                expected_default_filter_top
            );
        }

        // Toast offsets in overlays.rs use the shared constants: the stack
        // bottom clears the status bar, drawer header, drawer content and the
        // zero gap, then adds its own 12 px margin.
        assert_eq!(
            STATUS_BAR_HEIGHT
                + DRAWER_BOTTOM_GAP
                + DRAWER_HEADER_HEIGHT
                + DEFAULT_DRAWER_HEIGHT
                + 12.0,
            368.0
        );
    }

    #[test]
    fn tight_status_bar_hides_summary_then_speed_before_buttons() {
        let gap = STATUS_ACTION_GAP;
        let fit =
            |available: f32| fit_transfer_info(available, true, true, 80.0, 140.0, 160.0, gap);
        let full = 80.0 + 140.0 + 2.0 + gap * 3.0 + gap * 2.0 + 160.0;
        assert_eq!(fit(full), (true, true));
        // Hiding the long summary recovers the space first.
        assert_eq!(fit(full - 1.0), (true, false));
        let speed_only = 80.0 + 1.0 + gap + gap * 2.0 + 160.0;
        assert_eq!(fit(speed_only), (true, false));
        // When even speed no longer fits, only the buttons/badge remain.
        assert_eq!(fit(speed_only - 1.0), (false, false));
        // A finished-only summary has no speed slot and hides on its own.
        let summary_only = 140.0 + 1.0 + gap + gap * 2.0 + 160.0;
        assert_eq!(
            fit_transfer_info(summary_only, false, true, 0.0, 140.0, 160.0, gap),
            (false, true)
        );
        assert_eq!(
            fit_transfer_info(summary_only - 1.0, false, true, 0.0, 140.0, 160.0, gap),
            (false, false)
        );
    }

    #[test]
    fn centered_search_keeps_buttons_and_pill_clear_at_1040() {
        let viewport = 1040.0;
        let rail = crate::ui::palette::nav_width(viewport);
        let pill_text = "匹配 2000 个 （显示前 2000 个） 已扫描 1234567 个项目";
        let pill = search_status_pill_width(pill_text, 1.0);
        let available = status_right_available(viewport, Some(rail), Some(pill), STATUS_ACTION_GAP);
        let expected = ((viewport - pill - STATUS_ACTION_GAP * 2.0) / 2.0 - 12.0).max(0.0);
        assert!((available - expected).abs() < 0.01);

        let buttons =
            drawer_button_width("传输", 1.0, Some(2)) + drawer_button_width("日志", 1.0, None);
        assert!(
            buttons + STATUS_ACTION_GAP <= available,
            "buttons and badge must fit beside the centered search pill"
        );

        let speed = speed_slot_width("12.5 MB/s", 1.0);
        let summary = summary_slot_width("↑1 ↓1 进行中 42%", 1.0);
        let (show_speed, show_summary) = fit_transfer_info(
            available,
            true,
            true,
            speed,
            summary,
            buttons,
            STATUS_ACTION_GAP,
        );
        assert!(show_speed);
        assert!(
            !show_summary,
            "long transfer summary must yield to the centered search pill"
        );
        assert!(speed + 1.0 + STATUS_ACTION_GAP + STATUS_ACTION_GAP * 2.0 + buttons <= available);
    }

    #[test]
    fn large_fonts_adapt_filter_severity_speed_and_summary_slots() {
        let scale = 16.0 / 13.0;
        assert_eq!(log_filter_slot_width(1.0), STATUS_FILTER_SLOT_W);
        assert_eq!(log_only_errors_slot_width(1.0), STATUS_ONLY_ERRORS_SLOT_W);
        let big_filter = log_filter_slot_width(scale);
        assert!(big_filter > STATUS_FILTER_SLOT_W);
        assert!(
            big_filter
                >= status_text_width("筛选日志", 12.0 * scale) + super::STATUS_FILTER_CHROME_W
        );
        assert!(log_only_errors_slot_width(scale) > STATUS_ONLY_ERRORS_SLOT_W);
        assert!(log_header_actions_width(scale) > log_header_actions_width(1.0));

        assert_eq!(speed_slot_width("1.2 MB/s", 1.0), STATUS_SPEED_SLOT_W);
        let big_speed = speed_slot_width("1.2 MB/s", scale);
        assert!(big_speed > STATUS_SPEED_SLOT_W);
        assert!(big_speed >= status_text_width("1.2 MB/s", 12.5 * scale));
        assert!(
            speed_slot_width("1023.9 MB/s", 1.0) > STATUS_SPEED_SLOT_W,
            "long speed text widens the slot even at the baseline font level"
        );
        let big_summary = summary_slot_width("↑1 ↓1 进行中 42%", scale);
        assert!(big_summary > STATUS_SUMMARY_SLOT_W);
        assert!(
            drawer_button_width("传输", scale, Some(2)) > drawer_button_width("传输", 1.0, Some(2))
        );
    }

    #[test]
    fn large_fonts_fit_the_rail_and_bottom_bar_at_the_minimum_window() {
        let viewport = 1040.0;
        let scale = 16.0 / 13.0;
        let rail = crate::ui::palette::nav_width(viewport);
        assert_eq!(rail, 177.0);
        for (state, sftp) in [
            ("已连接", "SFTP 就绪"),
            ("重连中", "SFTP 不可用"),
            ("正在断开", "SFTP 不可用"),
        ] {
            let needed = remote_rail_content_width(state, sftp, scale);
            assert!(
                needed <= rail,
                "rail state {state} needs {needed}px, only {rail}px available"
            );
        }
        assert!(rail_state_font_size(scale) <= 13.0);

        let segment = drawer_segment_width("传输", scale);
        assert!(segment > drawer_segment_width("传输", 1.0));
        assert!(segment >= 14.0 + 5.0 + status_text_width("传输", 13.0 * scale));

        let pill_text = "匹配 2000 个 （显示前 2000 个） 已扫描 1234567 个项目";
        let pill = search_status_pill_width(pill_text, scale);
        let available = status_right_available(viewport, Some(rail), Some(pill), STATUS_ACTION_GAP);
        let buttons =
            drawer_button_width("传输", scale, Some(12)) + drawer_button_width("日志", scale, None);
        assert!(
            buttons + STATUS_ACTION_GAP <= available,
            "buttons and badge must fit at max font scale"
        );
        let speed = speed_slot_width("12.5 MB/s", scale);
        let summary = summary_slot_width("↑1 ↓1 进行中 42%", scale);
        let (show_speed, show_summary) = fit_transfer_info(
            available,
            true,
            true,
            speed,
            summary,
            buttons,
            STATUS_ACTION_GAP,
        );
        assert!(!show_summary);
        if show_speed {
            assert!(
                speed + 1.0 + STATUS_ACTION_GAP + STATUS_ACTION_GAP * 2.0 + buttons <= available
            );
        }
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
