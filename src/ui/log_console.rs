//! Global bottom status bar and the upward log console drawer.
//!
//! The status bar is rendered on every screen (home / disconnected shows
//! "未连接"); its rightmost "日志" button toggles a full-width console below
//! the bar (opening the console pushes the status bar up to its top edge).
//! Entries come from the shared in-memory [`crate::logging::LogBuffer`].

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::logging::{LOG_BUFFER_CAPACITY, LogEntry, LogLevel};
use crate::ssh::ConnectionState;
use crate::ui::files::selection_summary;
use crate::ui::palette::*;
use crate::ui::remote::match_count;
use crate::ui::state::{RemoteSession, Screen, format_local_clock, local_offset_secs};
use crate::ui::widgets::dot;

/// Default height of the log console drawer below the status bar.
const LOG_CONSOLE_HEIGHT: f32 = 240.0;
/// Smallest height the drawer can be dragged to.
const LOG_CONSOLE_MIN_HEIGHT: f32 = 120.0;
/// Space kept visible at the top of the window when dragging: the 40 px tab
/// bar plus the 48 px remote view top bar, alongside the 28 px status bar
/// sitting directly above the drawer.
const LOG_CONSOLE_TOP_INSET: f32 = 88.0;
/// Height of the drag strip along the drawer's top edge.
const LOG_CONSOLE_RESIZE_HANDLE_HEIGHT: f32 = 6.0;
/// Height of one log row.
const LOG_ROW_HEIGHT: f32 = 24.0;
/// Log console overlay scrollbar metrics (mirrors the remote list).
const LOG_SCROLLBAR_WIDTH: f32 = 12.0;
const LOG_SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const LOG_SCROLLBAR_THUMB_ACTIVE: f32 = 8.0;
const LOG_SCROLLBAR_MIN_THUMB: f32 = 28.0;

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
    /// Current drawer height in px (default 240, draggable between min and max).
    pub(crate) height: f32,
    pub(crate) resize_origin: Option<LogResizeOrigin>,
}

impl LogConsoleState {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            open: false,
            last_seen_seq: 0,
            scroll: UniformListScrollHandle::new(),
            scrollbar_drag: None,
            height: LOG_CONSOLE_HEIGHT,
            resize_origin: None,
        }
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
        self.log_console.entries.extend(new_entries);
        if self.log_console.entries.len() > LOG_BUFFER_CAPACITY {
            let overflow = self.log_console.entries.len() - LOG_BUFFER_CAPACITY;
            self.log_console.entries.drain(0..overflow);
        }
        if self.log_console.open && !self.log_console.entries.is_empty() {
            let last = self.log_console.entries.len() - 1;
            self.log_console
                .scroll
                .scroll_to_item(last, ScrollStrategy::Bottom);
        }
        // Keep `cx` used for symmetry with other poll helpers.
        let _ = cx;
        true
    }

    pub(crate) fn toggle_log_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.scrollbar_drag = None;
            self.log_console.resize_origin = None;
        } else {
            self.log_console.open = true;
            self.poll_logs(cx);
            self.log_console.scroll = UniformListScrollHandle::new();
            if !self.log_console.entries.is_empty() {
                let last = self.log_console.entries.len() - 1;
                self.log_console
                    .scroll
                    .scroll_to_item(last, ScrollStrategy::Bottom);
            }
            window.focus(&self.root_focus, cx);
        }
        cx.notify();
    }

    /// Esc closes the log console when no higher modal/menu is open.
    pub(crate) fn close_log_console(&mut self, cx: &mut Context<Self>) -> bool {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.scrollbar_drag = None;
            self.log_console.resize_origin = None;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Clears only the console view; the log file is left untouched.
    pub(crate) fn clear_log_console(&mut self, cx: &mut Context<Self>) {
        self.log_console.entries.clear();
        self.log_console.last_seen_seq = self.log.buffer().latest_seq();
        self.log_console.scroll = UniformListScrollHandle::new();
        self.log_console.scrollbar_drag = None;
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
        let max_height = (viewport_height - STATUS_BAR_HEIGHT - LOG_CONSOLE_TOP_INSET)
            .max(LOG_CONSOLE_MIN_HEIGHT);
        let target = (origin.start_height + origin.start_y - pointer_y)
            .clamp(LOG_CONSOLE_MIN_HEIGHT, max_height);
        if (target - self.log_console.height).abs() > 0.5 {
            self.log_console.height = target;
            cx.notify();
        }
    }

    fn finish_log_resize(&mut self, cx: &mut Context<Self>) {
        if self.log_console.resize_origin.take().is_some() {
            cx.notify();
        }
    }

    /// Global bottom status bar shown on every screen (28 px). While the log
    /// console is open it is pushed up above the console and doubles as its
    /// header (`清空` / `日志` toggle in this single row); its top edge carries
    /// the resize strip for the whole lower drawer.
    pub(crate) fn render_global_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let open = self.log_console.open;
        let resizing = self.log_console.resize_origin.is_some();
        let resize_view = view.clone();
        let resize_view_up = view.clone();
        let resize_view_up_out = view.clone();
        let view_toggle = view.clone();

        let mut bar = h_flex()
            .id("global-status-bar")
            .relative()
            .items_center()
            .w_full()
            .h(px(STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(BAR_BG))
            .border_t_1()
            .border_color(rgb(BORDER))
            .pl(px(16.))
            .pr(px(16.))
            .gap(px(8.));

        match &self.active.ui.screen {
            Screen::Remote(session) => {
                bar = bar.children(self.status_bar_remote_left(session, &mono));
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
                    bar = bar.child(dot(7., WARNING)).child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child(label),
                    );
                } else {
                    bar = bar.child(dot(7., TEXT_DISABLED)).child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child("未连接"),
                    );
                }
            }
        }

        let chevron = if open {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        let mut right = h_flex().items_center().gap(px(8.));
        if open {
            // The pushed-up status bar doubles as the log console header:
            // 清空 lives here instead of in a second stacked bar.
            let count = self.log_console.entries.len();
            let mut clear = div()
                .id("log-console-clear")
                .h(px(24.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .text_size(px(12.))
                .child("清空");
            if count > 0 {
                let view_clear = view.clone();
                clear = clear
                    .occlude()
                    .cursor_pointer()
                    .text_color(rgb(TEXT_SECONDARY))
                    .hover(|s| s.bg(rgb(0xE8E8E8)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _window, cx| {
                        view_clear.update(cx, |this, cx| this.clear_log_console(cx));
                    });
            } else {
                clear = clear.text_color(rgb(TEXT_DISABLED));
            }
            right = right.child(clear);
        }
        right = right.child(
            h_flex()
                .id("status-log-toggle")
                .h(px(24.))
                .px(px(8.))
                .gap(px(4.))
                .items_center()
                .rounded(px(4.))
                .occlude()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xE8E8E8)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| {
                    view_toggle.update(cx, |this, cx| this.toggle_log_console(window, cx));
                })
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child("日志"),
                )
                .child(
                    Icon::new(chevron)
                        .size(px(12.))
                        .text_color(rgb(TEXT_SECONDARY)),
                ),
        );
        let bar = bar
            .child(div().flex_1())
            // Future transfer speed/summary cluster goes here (M3).
            .child(right);
        // While open, the drag strip sits on the top edge of the pushed-up
        // status bar (not inside the log body), so dragging moves the status
        // bar and resizes the log area beneath it.
        let resize_handle = open.then(|| {
            div()
                .id("log-console-resize-handle")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(LOG_CONSOLE_RESIZE_HANDLE_HEIGHT))
                .block_mouse_except_scroll()
                .cursor_ns_resize()
                .when(resizing, |el| el.bg(rgb(SCROLLBAR_THUMB_ACTIVE)))
                .when(!resizing, |el| {
                    el.hover(|s| s.bg(rgb(SCROLLBAR_THUMB_HOVER)))
                })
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
                .on_drag_move(cx.listener(
                    |this, event: &DragMoveEvent<LogResizeDrag>, window, cx| {
                        let viewport_height = f32::from(window.viewport_size().height);
                        this.drag_log_resize_to(
                            f32::from(event.event.position.y),
                            viewport_height,
                            cx,
                        );
                    },
                ))
                .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                    resize_view_up.update(cx, |this, cx| this.finish_log_resize(cx));
                })
                .on_mouse_up_out(MouseButton::Left, move |_, _window, cx| {
                    resize_view_up_out.update(cx, |this, cx| this.finish_log_resize(cx));
                })
        });
        bar.children(resize_handle)
    }

    fn status_bar_remote_left(
        &self,
        session: &RemoteSession,
        mono: &SharedString,
    ) -> Vec<AnyElement> {
        let disconnecting = self.active.ui.state == ConnectionState::Disconnecting;
        let total = self.active.remote.total_len();
        let selected = selection_summary(&self.active.remote);
        let filter_text = self
            .active
            .remote
            .has_filter()
            .then(|| match_count(&self.active.remote));
        let mut items: Vec<AnyElement> = vec![
            dot(
                7.,
                if disconnecting {
                    TEXT_DISABLED
                } else {
                    SUCCESS
                },
            )
            .into_any_element(),
            div()
                .text_size(px(12.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .child(format!("已连接 {}", session.display_name))
                .into_any_element(),
            div()
                .ml(px(8.))
                .min_w_0()
                .font_family(mono.clone())
                .text_size(px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .truncate()
                .child(self.active.remote.path.clone())
                .into_any_element(),
            div()
                .text_size(px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(format!("· {total} 项"))
                .into_any_element(),
        ];
        if !selected.is_empty() {
            items.push(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format!("· {selected}"))
                    .into_any_element(),
            );
        }
        if let Some(text) = filter_text {
            items.push(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format!("· {text}"))
                    .into_any_element(),
            );
        }
        items
    }

    /// Bottom log console body. Rendered only when open, directly below the
    /// pushed-up status bar (which serves as its header).
    pub(crate) fn render_log_console(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.log_console.open {
            return None;
        }
        let view = cx.entity();
        let offset = local_offset_secs();
        let mono = cx.theme().mono_font_family.clone();
        let count = self.log_console.entries.len();

        let body = if count == 0 {
            v_flex()
                .id("log-console-empty")
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(TEXT_MUTED))
                        .child("暂无日志"),
                )
        } else {
            let scroll = self.log_console.scroll.clone();
            let row_view = view.clone();
            let row_mono = mono.clone();
            let list = uniform_list("log-console-list", count, move |range, _window, cx| {
                let this = row_view.read(cx);
                range
                    .filter_map(|index| this.log_console.entries.get(index).cloned())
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

        Some(
            v_flex()
                .id("log-console")
                .flex_shrink_0()
                .w_full()
                .h(px(self.log_console.height))
                .bg(rgb(WHITE))
                .border_t_1()
                .border_color(rgb(BORDER))
                .block_mouse_except_scroll()
                .child(body)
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
        .hover(|s| s.bg(rgb(0xF7F7F7)))
        .block_mouse_except_scroll()
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .font_family(mono)
                .text_size(px(12.))
                .text_color(rgb(TEXT_MUTED))
                .whitespace_nowrap()
                .child(format_local_clock(entry.time_secs, offset_secs)),
        )
        .child(
            div()
                .w(px(44.))
                .flex_shrink_0()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(level_color(entry.level)))
                .whitespace_nowrap()
                .child(entry.level.label()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(entry.message.clone()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::scrollbar_geometry;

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
