//! Log page state, filtering, scrolling, filter menu and log rows.

use std::time::Instant;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::drawer::{
    DRAWER_HEADER_PAD_X, DRAWER_SIDE_MARGIN, LOG_CONSOLE_HEIGHT, LogResizeOrigin,
    log_filter_menu_top,
};
use super::status_bar::{
    STATUS_ACTION_GAP, STATUS_COPY_SLOT_W, log_filter_slot_width, log_header_actions_width,
    log_only_errors_slot_width,
};
use crate::app::AppShell;
use crate::config::{DrawerPage, MAX_DRAWER_HEIGHT, MIN_DRAWER_HEIGHT, SettingsStore};
use crate::logging::{LOG_BUFFER_CAPACITY, LogEntry, LogLevel};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::time::{format_local_clock, local_offset_secs};
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

/// Height of one log row.
const LOG_ROW_HEIGHT: f32 = 26.0;
/// Log console overlay scrollbar metrics (mirrors the remote list).
const LOG_SCROLLBAR_WIDTH: f32 = 12.0;
const LOG_SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const LOG_SCROLLBAR_THUMB_ACTIVE: f32 = 8.0;
const LOG_SCROLLBAR_MIN_THUMB: f32 = 28.0;

/// Log filter dropdown menu size (header 22 + six 30 px options + padding).
const LOG_FILTER_MENU_W: f32 = 152.0;
const LOG_FILTER_MENU_H: f32 = 214.0;

/// Module grouping offered by the `筛选日志` dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LogModuleFilter {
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
    const ALL: [Self; 6] = [
        Self::All,
        Self::Connection,
        Self::Files,
        Self::Transfer,
        Self::Commands,
        Self::App,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Connection => "connection",
            Self::Files => "files",
            Self::Transfer => "transfer",
            Self::Commands => "commands",
            Self::App => "app",
        }
    }

    fn label(self) -> &'static str {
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
    fn matches(self, module: &str) -> bool {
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
fn log_entry_visible(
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
fn visible_log_indices(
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
pub(super) struct LogScrollbarDragOrigin {
    start_y: f32,
    start_offset: f32,
    track_height: f32,
    thumb_height: f32,
    max_scroll: f32,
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
    entries: Vec<LogEntry>,
    pub(crate) open: bool,
    last_seen_seq: u64,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) scrollbar_drag: Option<LogScrollbarDragOrigin>,
    /// Current drawer height in px (content only, excluding the status bar),
    /// persisted on drag release.
    pub(super) height: f32,
    pub(super) resize_origin: Option<LogResizeOrigin>,
    /// Active shared drawer page (transfer / log).
    pub(crate) page: DrawerPage,
    /// Module filter chosen in the `筛选日志` dropdown.
    module_filter: LogModuleFilter,
    /// Whether the `仅错误/警告` toggle is active.
    only_errors_warnings: bool,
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
    fn visible_log_indices(&self) -> Vec<usize> {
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

    pub(super) fn scroll_log_to_bottom(&mut self) {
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

    /// Opens or closes the `筛选日志` dropdown (closes any context menu).
    fn toggle_log_filter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    fn close_log_filter_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.log_console.filter_menu_open {
            self.log_console.filter_menu_open = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Applies a module filter and closes the dropdown.
    fn set_log_module_filter(&mut self, filter: LogModuleFilter, cx: &mut Context<Self>) {
        self.log_console.module_filter = filter;
        self.log_console.filter_menu_open = false;
        self.reset_log_scroll_to_bottom();
        cx.notify();
    }

    /// Toggles the `仅错误/警告` severity filter.
    fn toggle_log_only_errors(&mut self, cx: &mut Context<Self>) {
        self.log_console.only_errors_warnings = !self.log_console.only_errors_warnings;
        self.reset_log_scroll_to_bottom();
        cx.notify();
    }

    /// Copies the currently visible log rows as `HH:MM:SS LEVEL message` lines.
    fn copy_visible_logs(&mut self, cx: &mut Context<Self>) {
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

impl AppShell {
    pub(super) fn render_log_header_actions(&self, view: Entity<AppShell>, scale: f32) -> Div {
        let mut actions = h_flex()
            .items_center()
            .gap(px(STATUS_ACTION_GAP))
            .flex_shrink_0();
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
        actions
    }

    pub(super) fn render_log_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let offset = local_offset_secs();
        let mono = cx.theme().mono_font_family.clone();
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
                    render_icon(UiIcon::Log, IconSlot::Custom(26.)).text_color(rgb(TEXT_DISABLED)),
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
    }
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
