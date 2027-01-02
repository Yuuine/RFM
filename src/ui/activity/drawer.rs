//! Bottom drawer geometry, open/close/toggle state, persisted height/page and
//! resize dragging. The transfer and log page bodies live in their own modules.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::status_bar::{
    STATUS_ACTION_GAP, STATUS_CLEAR_SLOT_W, STATUS_CLOSE_SLOT_W, drawer_segment_width,
};
use crate::app::AppShell;
use crate::config::{DEFAULT_DRAWER_HEIGHT, DrawerPage, MIN_DRAWER_HEIGHT};
use crate::ui::components::{SegmentedOption, segmented_control_colored};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

/// Default height of the shared bottom drawer content (excluding status bar).
pub(super) const LOG_CONSOLE_HEIGHT: f32 = DEFAULT_DRAWER_HEIGHT;
/// Smallest height the drawer can be dragged to.
pub(super) const LOG_CONSOLE_MIN_HEIGHT: f32 = MIN_DRAWER_HEIGHT;
/// Main content kept visible below the top bars when dragging.
const DRAWER_BOTTOM_RESERVE: f32 = 120.0;
/// Height of the standalone bottom drawer header while open.
pub(crate) const DRAWER_HEADER_HEIGHT: f32 = 44.0;
/// Horizontal inset of the floating drawer from the window's left/right edges.
pub(super) const DRAWER_SIDE_MARGIN: f32 = 10.0;
/// Vertical gap between the floating drawer panel and the status bar below it.
/// Zero keeps the panel flush on the status bar so no underlying file row shows
/// through; shared with the toast offset in `src/ui/overlays/mod.rs`.
pub(crate) const DRAWER_BOTTOM_GAP: f32 = 0.0;
/// Space kept visible at the top of the window when dragging: the 46 px tab
/// bar plus the 48 px remote view top bar.
const LOG_CONSOLE_TOP_INSET: f32 = 94.0;
/// Height of the drag strip along the drawer's top edge.
const LOG_CONSOLE_RESIZE_HANDLE_HEIGHT: f32 = 6.0;

/// Drawer header horizontal padding.
pub(super) const DRAWER_HEADER_PAD_X: f32 = 12.0;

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

/// Origin of a log console height drag (top edge handle).
#[derive(Clone, Copy, Debug)]
pub(super) struct LogResizeOrigin {
    start_y: f32,
    start_height: f32,
}

/// Drag payload for the log console top-edge height handle.
#[derive(Clone)]
struct LogResizeDrag;

impl Render for LogResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl AppShell {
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
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                std::time::Instant::now(),
            );
        }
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

    fn close_bottom_drawer(&mut self, cx: &mut Context<Self>) {
        if self.log_console.open {
            self.log_console.open = false;
            self.log_console.filter_menu_open = false;
            self.log_console.scrollbar_drag = None;
            self.log_console.resize_origin = None;
            self.persist_drawer();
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
        let page = self.log_console.page;
        let resize_view = view.clone();
        let resize_view_up = view.clone();
        let resize_view_up_out = view.clone();
        let height = self.effective_drawer_height(viewport_height);
        let panel_height = height + DRAWER_HEADER_HEIGHT;
        let scale = current_scale();

        let mut actions = if page == DrawerPage::Transfer {
            let has_finished = self
                .active
                .transfer_snapshot
                .tasks
                .iter()
                .any(|t| t.status.is_finished());
            let clear_view = view.clone();
            h_flex()
                .items_center()
                .gap(px(STATUS_ACTION_GAP))
                .flex_shrink_0()
                .child(drawer_slot_button(
                    "drawer-transfer-clear",
                    "全部清除",
                    has_finished,
                    move |_, _, cx| {
                        clear_view.update(cx, |this, cx| {
                            this.active.transfer.clear_finished();
                            cx.notify();
                        });
                    },
                ))
        } else {
            self.render_log_header_actions(view.clone(), scale)
        };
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
            self.render_log_page(cx)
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
pub(super) fn log_filter_menu_top(viewport_height: f32, drawer_height: f32) -> f32 {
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

#[cfg(test)]
mod tests {
    use super::{
        DRAWER_BOTTOM_GAP, DRAWER_HEADER_HEIGHT, DRAWER_SIDE_MARGIN, DrawerToggleAction,
        LOG_CONSOLE_MIN_HEIGHT, drawer_bottom_offset, drawer_panel_top, drawer_toggle_action,
        effective_drawer_height_for, log_filter_menu_top, max_drawer_content_height,
    };
    use crate::config::{DEFAULT_DRAWER_HEIGHT, DrawerPage, MAX_DRAWER_HEIGHT};
    use crate::ui::style::palette::STATUS_BAR_HEIGHT;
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

        // Toast offsets in overlays/mod.rs use the shared constants: the stack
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
}
