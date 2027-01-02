//! Title bar geometry, tab strip rendering and window controls.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::tabs::{MAX_TABS, TabDrag, TabId, TabIndicator, TabSlot, tab_title};
use crate::app::AppShell;
use crate::ssh::ConnectionState;
use crate::ui::components::dot;
use crate::ui::connection::state::ConnectionUi;
use crate::ui::icons::{IconSlot, UiIcon, app_logo, icon as render_icon};
use crate::ui::remote::files::RemoteBrowser;
use crate::ui::shell::state::Screen;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// Height of the title/tab bar row (row 1 of the window).
pub(crate) const TAB_BAR_HEIGHT: f32 = 42.0;
/// Whitespace between the top of the title bar and the tab strip.
const TAB_TOP_GAP: f32 = 5.0;
/// Height of one tab inside the bar (bottom-aligned with the title bar).
const TAB_HEIGHT: f32 = TAB_BAR_HEIGHT - TAB_TOP_GAP;
/// Horizontal gap between adjacent tabs.
const TAB_GAP: f32 = 2.0;
/// Gap between the last tab and the `+` button (keeps the curved shoulder
/// clear of the button).
const TAB_PLUS_GAP: f32 = 10.0;
/// Size of the `+` button (Web `.addtab` is 30×30).
const TAB_NEW_SIZE: f32 = 30.0;
/// Size of the `+` glyph inside the add button.
const TAB_NEW_ICON_SIZE: f32 = 19.0;
/// Radius of the active tab's outward-curved bottom shoulders.
const TAB_ARC: f32 = 10.0;
/// Side of the 20×20 rounded block that supplies each [`TAB_ARC`] reverse
/// arc. GPUI caps a corner radius at half the box side, so the block is twice
/// the visible arc to keep the full 10 px curve.
const TAB_ARC_BLOCK_SIZE: f32 = TAB_ARC * 2.0;
/// Height of the short solid light divider between the brand column and tabs.
const TITLE_DIVIDER_HEIGHT: f32 = 21.0;
/// Hard minimum width a tab can shrink to. Tabs keep their preferred 168 px
/// width while space allows and compress as more tabs open, so up to
/// [`MAX_TABS`] tabs stay reachable at the 1040 px minimum window without
/// horizontal scrolling.
const TAB_COMPACT_MIN_WIDTH: f32 = 54.0;
/// Width below which a tab switches to its narrow form: a single leading
/// status dot, truncated title and close button instead of the server glyph
/// plus title-following dot.
const TAB_NARROW_WIDTH: f32 = 120.0;
/// Diameter of the connection status dot.
const TAB_DOT_SIZE: f32 = 7.0;
/// Tab title size (`--rfm-s - 0.5px`) and line-height ratio from the Web
/// prototype.
const TAB_TITLE_OFFSET: f32 = 0.5;
const TAB_TITLE_LINE_HEIGHT: f32 = 1.45;
/// Horizontal metrics of a normal tab matching Web: left/right padding, gap
/// after the leading glyph (and before the trailing dot), gap before the
/// close button and close button side (Web 12 / 6 / 9 / 6 / 23).
const TAB_NORMAL_PAD_LEFT: f32 = 12.0;
const TAB_NORMAL_PAD_RIGHT: f32 = 6.0;
const TAB_NORMAL_GAP: f32 = 9.0;
const TAB_NORMAL_CLOSE: f32 = 23.0;
const TAB_CLOSE_GAP: f32 = 6.0;
/// Horizontal metrics of a narrow tab: the server glyph is dropped for a
/// leading status dot and paddings follow the Web compact tabs (4 px). The
/// close button is smaller than Web so 12 tabs still fit at 1040 px, and
/// inactive, unhovered narrow tabs also collapse it so the truncated title
/// keeps that space.
const TAB_NARROW_PAD_LEFT: f32 = 4.0;
const TAB_NARROW_PAD_RIGHT: f32 = 4.0;
const TAB_NARROW_GAP: f32 = 4.0;
const TAB_NARROW_CLOSE: f32 = 16.0;
/// Close glyph size in normal and narrow tabs (Web `.tab-close` icon is 15).
const TAB_CLOSE_ICON_NORMAL: f32 = 15.0;
const TAB_CLOSE_ICON_NARROW: f32 = 12.0;
/// Left gutter between the title-bar boundary and the first tab; also holds
/// the active tab's left shoulder.
const TAB_STRIP_LEFT_PADDING: f32 = 18.0;
/// Width taken inside the tab strip by the `+` button plus the gap that keeps
/// the curved shoulder clear of the button.
const TAB_PLUS_SLOT_WIDTH: f32 = TAB_NEW_SIZE + TAB_PLUS_GAP;
/// Width taken at the right edge of the tab header by the three native
/// 32 px window controls (96 + 2×2 gap + 4 left / 8 right margins).
const TAB_BAR_CONTROLS_WIDTH: f32 = 112.0;
/// Sub-pixel slack so a full row of 12 tabs never overflows at 1040 px.
const TAB_WIDTH_SLACK: f32 = 0.5;
/// Width of one tab at the current window width: 168 px when space allows,
/// shrinking down to the compact minimum so 12 tabs fit at 1040 px.
pub(crate) fn tab_width(viewport_width: f32, tab_count: usize) -> f32 {
    if tab_count == 0 {
        return TAB_MAX_WIDTH;
    }
    let gaps = TAB_GAP * (tab_count.saturating_sub(1)) as f32;
    let available = viewport_width
        - nav_width(viewport_width)
        - TAB_STRIP_LEFT_PADDING
        - TAB_PLUS_SLOT_WIDTH
        - TAB_BAR_CONTROLS_WIDTH
        - gaps
        - TAB_WIDTH_SLACK;
    (available / tab_count as f32).clamp(TAB_COMPACT_MIN_WIDTH, TAB_MAX_WIDTH)
}

/// Left edge of tab `index` inside the tab strip.
fn tab_left(index: usize, tab_width: f32) -> f32 {
    TAB_STRIP_LEFT_PADDING + index as f32 * (tab_width + TAB_GAP)
}

/// Left edge of the `+` button inside the tab strip.
fn plus_left(tab_width: f32, tab_count: usize) -> f32 {
    let tabs_width = tab_width * tab_count as f32 + TAB_GAP * tab_count.saturating_sub(1) as f32;
    TAB_STRIP_LEFT_PADDING + tabs_width + TAB_PLUS_GAP
}
/// Preferred (maximum) width of one tab, matching the prototype.
pub(crate) const TAB_MAX_WIDTH: f32 = 168.0;

/// Tab indicator derived from a tab's connection UI state.
pub(crate) fn tab_indicator(ui: &ConnectionUi) -> TabIndicator {
    let busy = ui.pending.is_some()
        || ui.host_key.is_some()
        || ui.reconnect.is_some()
        || matches!(
            ui.state,
            ConnectionState::Connecting
                | ConnectionState::WaitingHostKey
                | ConnectionState::Authenticating
                | ConnectionState::Reconnecting
                | ConnectionState::Disconnecting
        );
    if busy {
        TabIndicator::Busy
    } else {
        match &ui.screen {
            Screen::Remote(_) => TabIndicator::Connected,
            Screen::RemotePending(_) => TabIndicator::Pending,
            Screen::Settings => TabIndicator::Settings,
            Screen::WhatsNew => TabIndicator::WhatsNew,
            Screen::Home => TabIndicator::Home,
        }
    }
}

/// Colour of the small connection status dot; `None` for non-connection tabs.
fn tab_status_color(indicator: TabIndicator) -> Option<u32> {
    match indicator {
        TabIndicator::Connected => Some(TAB_DOT_CONNECTED),
        TabIndicator::Busy => Some(WARNING),
        TabIndicator::Pending => Some(TEXT_DISABLED),
        TabIndicator::Home | TabIndicator::Settings | TabIndicator::WhatsNew => None,
    }
}

/// Leading glyph for tabs that are not in their narrow form.
fn tab_icon(indicator: TabIndicator) -> UiIcon {
    match indicator {
        TabIndicator::Home => UiIcon::Home,
        TabIndicator::Connected | TabIndicator::Busy | TabIndicator::Pending => UiIcon::Server,
        TabIndicator::Settings => UiIcon::Settings,
        TabIndicator::WhatsNew => UiIcon::Info,
    }
}

/// Whether a tab shows its close button: always on the active tab, and on
/// inactive tabs only while hovered so the collapsed button frees title space.
fn tab_shows_close(active: bool, hovered: bool) -> bool {
    active || hovered
}

/// Tooltip lines for a tab: the full title (so compact tabs whose title is
/// truncated stay readable), `host:port` and the current path or connection
/// progress / host-key wait state.
pub(crate) fn tab_tooltip_lines(ui: &ConnectionUi, remote: &RemoteBrowser) -> Vec<String> {
    let title = tab_title(ui);
    match &ui.screen {
        Screen::Remote(session) => {
            let mut lines = vec![title, format!("{}:{}", session.host, session.port)];
            if ui.host_key.is_some() {
                lines.push("等待确认主机指纹…".to_string());
            } else if let Some(snapshot) = ui.reconnect.as_ref() {
                lines.push(format!("正在重连（第 {} 次）…", snapshot.attempt));
            } else if ui.state == ConnectionState::Disconnecting {
                lines.push("正在断开…".to_string());
            } else {
                lines.push(remote.path.clone());
            }
            lines
        }
        Screen::Home => match &ui.pending {
            Some(pending) => vec![
                title,
                pending.endpoint.clone(),
                if ui.host_key.is_some() {
                    "等待确认主机指纹…".to_string()
                } else {
                    pending.progress_label().to_string()
                },
            ],
            None => vec![title],
        },
        Screen::RemotePending(pending) => {
            vec![title, pending.endpoint.clone(), "待连接".to_string()]
        }
        Screen::Settings | Screen::WhatsNew => vec![title],
    }
}

impl Render for TabDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(px(30.))
            .max_w(px(180.))
            .px(px(12.))
            .items_center()
            .rounded(px(9.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(font_px(12.5))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(self.title.clone()),
            )
    }
}

impl AppShell {
    /// Shared settings-gear action for the title-bar button and `Ctrl+,`:
    /// opens or activates the settings tab and, while the update badge is
    /// visible, jumps straight to 关于与更新.
    pub(crate) fn open_settings_from_gear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus_update = self.update_badge_visible();
        self.open_settings_tab(window, cx);
        if focus_update && matches!(self.active.ui.screen, Screen::Settings) {
            self.set_settings_section(crate::ui::settings::SettingsSection::About, cx);
        }
    }

    /// Top row of the window: 42 px, split into a nav-width brand column
    /// (product mark, RFM and settings) and the right tab header (tabs, `+`
    /// and native window controls). Both columns share the title-bar
    /// background and bottom hairline; a short solid light divider marks the
    /// column boundary and the active tab flares outward into the white view.
    pub(crate) fn render_tab_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let active_id = self.active_tab;
        let viewport_width = f32::from(window.viewport_size().width);
        let left_width = nav_width(viewport_width);
        let tab_width = tab_width(viewport_width, self.tabs.len());
        let dragged_id = self.tab_drag.as_ref().map(|drag| drag.id);

        let mut inactive_slots: Vec<AnyElement> = Vec::new();
        let mut active_slot: Option<AnyElement> = None;
        for (index, entry) in self.tabs.iter().enumerate() {
            let slot = if entry.id == active_id {
                &self.active
            } else {
                let Some(slot) = entry.slot.as_ref() else {
                    continue;
                };
                slot
            };
            let id = entry.id;
            let lifted = dragged_id == Some(id);
            let is_active = id == active_id;
            let placement = TabPlacement {
                index,
                width: tab_width,
                active: is_active,
                lifted,
            };
            let element = tab_element(id, slot, placement, cx);
            if is_active {
                active_slot = Some(element);
            } else {
                inactive_slots.push(element);
            }
        }
        // Paint the active slot last so its curved shoulders sit above the
        // adjacent inactive tabs (mirrors the prototype's z-index).
        let mut strip_children = inactive_slots;
        if let Some(active) = active_slot {
            strip_children.push(active);
        }

        let full = self.tabs_full();
        let mut plus = div()
            .id("tab-new")
            .absolute()
            .left(px(plus_left(tab_width, self.tabs.len())))
            .top(px((TAB_BAR_HEIGHT - TAB_NEW_SIZE) / 2.0))
            .size(px(TAB_NEW_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .rounded(px(6.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        if full {
            plus = plus
                .text_color(rgb(TEXT_DISABLED))
                .tooltip(move |window, cx| {
                    Tooltip::new(format!("最多可打开 {MAX_TABS} 个标签页")).build(window, cx)
                })
                .child(
                    render_icon(UiIcon::Plus, IconSlot::Custom(TAB_NEW_ICON_SIZE))
                        .text_color(rgb(TEXT_DISABLED)),
                );
        } else {
            let view_plus = view.clone();
            plus = plus
                .cursor_pointer()
                .text_color(rgb(TAB_TEXT))
                .hover(|s| s.bg(rgb(0xDFE5EE)))
                .on_click(move |_, window, cx| {
                    view_plus.update(cx, |this, cx| {
                        this.new_tab_following_active(window, cx);
                    });
                })
                .tooltip(|window, cx| Tooltip::new("新建标签页 (Ctrl+T)").build(window, cx))
                .child(
                    render_icon(UiIcon::Plus, IconSlot::Custom(TAB_NEW_ICON_SIZE))
                        .text_color(rgb(TAB_TEXT)),
                );
        }

        let settings_view = view.clone();
        let settings_active = matches!(self.active.ui.screen, Screen::Settings);
        let has_update = self.update_badge_visible();
        let settings_button = h_flex()
            .id("settings-button")
            .relative()
            .size(px(28.))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(settings_active, |el| el.bg(rgb(0xDCE9F7)))
            .when(!settings_active, |el| {
                el.hover(|s| s.bg(rgb(0xDFE5EE)))
                    .active(|s| s.bg(rgb(0xDCE9F7)))
            })
            .on_click(move |_, window, cx| {
                settings_view.update(cx, |this, cx| this.open_settings_from_gear(window, cx));
            })
            .tooltip(move |window, cx| {
                let label = if has_update {
                    "设置（有可用更新） (Ctrl+,)"
                } else {
                    "设置 (Ctrl+,)"
                };
                Tooltip::new(label).build(window, cx)
            })
            .child(
                render_icon(UiIcon::Settings, IconSlot::Custom(19.))
                    .text_color(rgb(if settings_active { PRIMARY } else { TAB_TEXT })),
            )
            .when(has_update, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .right(px(3.))
                        .p(px(1.5))
                        .rounded_full()
                        .bg(rgb(WHITE))
                        .child(dot(6., PRIMARY)),
                )
            });

        let (brand_pl, brand_pr) = if viewport_width <= 1080.0 {
            (14., 12.)
        } else {
            (18., 18.)
        };
        let brand = h_flex()
            .relative()
            .h_full()
            .w(px(left_width))
            .flex_shrink_0()
            .items_center()
            .gap(px(7.))
            .pl(px(brand_pl))
            .pr(px(brand_pr))
            .child(app_logo(26.))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(font_px(crate::theme::visual().body_size + 2.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TITLE_TEXT))
                    .child("RFM"),
            )
            .child(div().flex_1())
            .child(settings_button);

        let strip = h_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(strip_children)
            .child(plus);

        let header = h_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .child(strip)
            .child(window_control_buttons(window));

        let hairline = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(1.))
            .bg(rgb(TITLE_BORDER));

        let title_divider = h_flex()
            .absolute()
            .left(px(left_width - 1.0))
            .top(px((TAB_BAR_HEIGHT - TITLE_DIVIDER_HEIGHT) / 2.0))
            .w(px(2.))
            .h(px(TITLE_DIVIDER_HEIGHT))
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .rounded(px(0.5))
                    .bg(rgb(TITLE_DIVIDER)),
            )
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .rounded(px(0.5))
                    .bg(hsla(0., 0., 1., 0.72)),
            );

        TitleBar::new()
            .window_controls(false)
            .h(px(TAB_BAR_HEIGHT))
            .pl(px(0.))
            .pr(px(0.))
            .bg(rgb(BAR_BG))
            .border_b_0()
            .border_color(rgb(BAR_BG))
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(hairline)
                    .child(brand)
                    .child(header)
                    .child(title_divider),
            )
    }
}

/// Custom square window-control buttons (32×32, rounded 6) replacing the
/// built-in portrait controls. On Windows the native caption hit-test areas
/// handle the actions; other platforms use direct click handlers.
fn window_control_button(
    id: &'static str,
    icon: UiIcon,
    area: WindowControlArea,
    close: bool,
    icon_slot: IconSlot,
    action: fn(&mut Window),
) -> Stateful<Div> {
    let _ = action;
    let base = div()
        .id(id)
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(6.))
        .occlude()
        .text_color(rgb(TAB_TEXT));
    let base = if close {
        base.hover(|s| s.bg(rgb(0xE81123)).text_color(rgb(WHITE)))
            .active(|s| s.bg(rgb(0xC50F1F)).text_color(rgb(WHITE)))
    } else {
        base.hover(|s| s.bg(rgb(0xDFE5EE)).text_color(rgb(TITLE_TEXT)))
            .active(|s| s.bg(rgb(0xE7EBF2)))
    };
    #[cfg(windows)]
    let base = base.window_control_area(area);
    #[cfg(not(windows))]
    let base = {
        let _ = area;
        base.occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, _| action(window))
    };
    base.child(render_icon(icon, icon_slot))
}

fn window_control_buttons(window: &Window) -> impl IntoElement {
    let (maximize_icon, maximize_slot) = if window.is_maximized() {
        (UiIcon::Restore, IconSlot::Toolbar)
    } else {
        (UiIcon::Maximize, IconSlot::Custom(15.))
    };
    h_flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(2.))
        .ml(px(4.))
        .mr(px(8.))
        .child(window_control_button(
            "window-minimize",
            UiIcon::Minimize,
            WindowControlArea::Min,
            false,
            IconSlot::Menu,
            |window| window.minimize_window(),
        ))
        .child(window_control_button(
            "window-maximize",
            maximize_icon,
            WindowControlArea::Max,
            false,
            maximize_slot,
            |window| window.zoom_window(),
        ))
        .child(window_control_button(
            "window-close",
            UiIcon::Close,
            WindowControlArea::Close,
            true,
            IconSlot::Toolbar,
            |window| window.remove_window(),
        ))
}

/// Placement and visual state of one tab slot within the title bar.
struct TabPlacement {
    index: usize,
    width: f32,
    active: bool,
    lifted: bool,
}

/// Renders one tab slot: leading glyph or status dot, title, connection dot,
/// close button and — for the active tab — the two underside cut-outs that
/// curve its base outward into the white view.
fn tab_element(
    id: TabId,
    slot: &TabSlot,
    placement: TabPlacement,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let TabPlacement {
        index,
        width: tab_width,
        active,
        lifted,
    } = placement;
    let view = cx.entity();
    let title = tab_title(&slot.ui);
    let indicator = tab_indicator(&slot.ui);
    let tooltip_lines = tab_tooltip_lines(&slot.ui, &slot.remote);
    let close_shown = tab_shows_close(active, slot.tab_hovered);
    let narrow = tab_width < TAB_NARROW_WIDTH;
    let (pad_left, pad_right, gap, close_size) = if narrow {
        (
            TAB_NARROW_PAD_LEFT,
            TAB_NARROW_PAD_RIGHT,
            TAB_NARROW_GAP,
            TAB_NARROW_CLOSE,
        )
    } else {
        (
            TAB_NORMAL_PAD_LEFT,
            TAB_NORMAL_PAD_RIGHT,
            TAB_NORMAL_GAP,
            TAB_NORMAL_CLOSE,
        )
    };
    let status_color = tab_status_color(indicator);
    // Web tab label: `--rfm-s - 0.5px` at the 14 px body base, 1.45 line
    // height, active 600 / inactive 500.
    let title_size = crate::theme::visual().body_size - TAB_TITLE_OFFSET;
    let title_color = if active { TITLE_TEXT } else { TAB_TEXT };
    // Normal connection tabs lead with the server glyph and keep the status
    // dot right after the title; narrow tabs drop the glyph and show only the
    // leading dot so the truncated title keeps as much room as possible.
    let leading_dot = if narrow { status_color } else { None };
    let trailing_dot = if narrow { None } else { status_color };
    let leading: AnyElement = match leading_dot {
        Some(color) => dot(TAB_DOT_SIZE, color).into_any_element(),
        None => render_icon(
            tab_icon(indicator),
            if narrow {
                IconSlot::Inline
            } else {
                IconSlot::Menu
            },
        )
        .text_color(rgb(title_color))
        .into_any_element(),
    };

    let view_activate = view.clone();
    let view_middle_content = view.clone();
    let content = h_flex()
        .id(format!("tab-content-{}", id.raw()))
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(gap))
        .pl(px(pad_left))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_middle_content.update(cx, |this, cx| this.close_tab(id, window, cx));
        })
        .on_click(move |_, window, cx| {
            view_activate.update(cx, |this, cx| this.activate_tab(id, window, cx));
        })
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .mt(px(2.))
                .child(leading),
        )
        .child(
            div()
                .min_w_0()
                .text_size(font_px(title_size))
                .line_height(font_px(title_size * TAB_TITLE_LINE_HEIGHT))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(title_color))
                .whitespace_nowrap()
                .truncate()
                .child(title.clone()),
        )
        .when_some(trailing_dot, |el, color| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .mt(px(2.))
                    .child(dot(TAB_DOT_SIZE, color)),
            )
        });

    let view_close = view.clone();
    let view_close_middle = view.clone();
    let close = h_flex()
        .id(format!("tab-close-{}", id.raw()))
        .size(px(close_size))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_close_middle.update(cx, |this, cx| this.close_tab(id, window, cx));
        })
        .when(active, |el| el.hover(|s| s.bg(rgb(0xECF0F6))))
        .when(!active, |el| el.hover(|s| s.bg(rgb(0xDFE5EE))))
        .on_click(move |_, window, cx| {
            view_close.update(cx, |this, cx| this.close_tab(id, window, cx));
        })
        .tooltip(|window, cx| Tooltip::new("关闭标签页").build(window, cx))
        .child(
            render_icon(
                UiIcon::Close,
                if narrow {
                    IconSlot::Custom(TAB_CLOSE_ICON_NARROW)
                } else {
                    IconSlot::Custom(TAB_CLOSE_ICON_NORMAL)
                },
            )
            .text_color(rgb(title_color)),
        )
        // Inactive, unhovered tabs hide the close button and collapse its
        // width so the invisible button does not take title space; hovering
        // the tab expands it again.
        .when(!close_shown, |el| el.invisible().w(px(0.)).min_w_0());

    let view_middle = view.clone();
    let view_drag = view.clone();
    let drag = TabDrag {
        id,
        title: title.clone().into(),
    };
    let mut tab = h_flex()
        .id(format!("rfm-tab-{}", id.raw()))
        .relative()
        .size_full()
        .items_center()
        .rounded_tl(px(10.))
        .rounded_tr(px(10.))
        .border_1()
        .border_b_0()
        // Web gap (6 px) between the content and the close button; dropped
        // while the close button is collapsed or in narrow tabs.
        .gap(px(if close_shown && !narrow {
            TAB_CLOSE_GAP
        } else {
            0.
        }))
        .pr(px(pad_right))
        .occlude()
        .when(active, |el| {
            el.bg(rgb(WHITE)).border_color(rgb(TITLE_BORDER))
        })
        .when(!active, |el| {
            el.bg(rgba(0x00000000))
                .border_color(rgba(0x00000000))
                .hover(|s| s.bg(rgb(TAB_HOVER_BG)))
        })
        .when(lifted, |el| el.invisible())
        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
            this.set_tab_hovered(id, *hovered, cx);
        }))
        .on_drag(drag, move |drag, _, _, cx| {
            cx.stop_propagation();
            let payload = drag.clone();
            let dragged_id = payload.id;
            view_drag.update(cx, |this, cx| this.begin_tab_drag(dragged_id, cx));
            cx.new(|_| payload)
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_middle.update(cx, |this, cx| this.close_tab(id, window, cx));
        })
        .child(content)
        .child(close);

    if !tooltip_lines.is_empty() {
        tab = tab.tooltip(move |window, cx| {
            let lines = tooltip_lines.clone();
            Tooltip::element(move |_, _| {
                v_flex().gap(px(2.)).children(lines.iter().map(|line| {
                    div()
                        .text_size(font_px(12.))
                        .whitespace_nowrap()
                        .child(line.clone())
                }))
            })
            .build(window, cx)
        });
    }

    let mut slot_el = div()
        .id(format!("tab-slot-{}", id.raw()))
        .absolute()
        .left(px(tab_left(index, tab_width)))
        .bottom_0()
        .w(px(tab_width))
        .h(px(TAB_HEIGHT))
        .on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<TabDrag>, _window, cx| {
                this.on_tab_drag_move(id, event, cx);
            }),
        )
        .child(tab);

    if active {
        // Each shoulder flares the active tab's base outward over the
        // title-bar hairline into the white view. A 10×10 white window clips
        // a 20×20 header-coloured block whose rounded corner supplies the
        // reverse arc: a 10×10 block would have its radius capped at half its
        // side (5 px), flattening the curve. Only the block's 10 px arc and
        // 1 px border show inside the window; both layers are plain divs (no
        // hitboxes) and hide together with the tab while dragging.
        let shoulder = |left_side: bool| {
            let block = div()
                .absolute()
                .top(px(-TAB_ARC))
                .w(px(TAB_ARC_BLOCK_SIZE))
                .h(px(TAB_ARC_BLOCK_SIZE))
                .bg(rgb(BAR_BG))
                .border_1()
                .border_color(rgb(TITLE_BORDER));
            let block = if left_side {
                block.left(px(-TAB_ARC)).rounded_br(px(TAB_ARC))
            } else {
                block.right(px(-TAB_ARC)).rounded_bl(px(TAB_ARC))
            };
            let window = div()
                .absolute()
                .bottom_0()
                .w(px(TAB_ARC))
                .h(px(TAB_ARC))
                .overflow_hidden()
                .bg(rgb(WHITE))
                .child(block);
            let window = if left_side {
                window.left(px(1.0 - TAB_ARC))
            } else {
                window.right(px(1.0 - TAB_ARC))
            };
            window.when(lifted, |el| el.invisible())
        };
        slot_el = slot_el.child(shoulder(true)).child(shoulder(false));
    }

    slot_el.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        TAB_ARC, TAB_ARC_BLOCK_SIZE, TAB_BAR_CONTROLS_WIDTH, TAB_BAR_HEIGHT, TAB_CLOSE_GAP,
        TAB_COMPACT_MIN_WIDTH, TAB_DOT_SIZE, TAB_HEIGHT, TAB_MAX_WIDTH, TAB_NARROW_CLOSE,
        TAB_NARROW_GAP, TAB_NARROW_PAD_LEFT, TAB_NARROW_PAD_RIGHT, TAB_NARROW_WIDTH, TAB_NEW_SIZE,
        TAB_NORMAL_CLOSE, TAB_NORMAL_GAP, TAB_NORMAL_PAD_LEFT, TAB_PLUS_SLOT_WIDTH,
        TAB_STRIP_LEFT_PADDING, TAB_TITLE_LINE_HEIGHT, TAB_TITLE_OFFSET, TAB_TOP_GAP, plus_left,
        tab_icon, tab_indicator, tab_left, tab_shows_close, tab_status_color, tab_tooltip_lines,
        tab_width,
    };
    use crate::config::Settings;
    use crate::ssh::{ConnectedInfo, ConnectionState, HostKeyPrompt, HostKeyPromptKind};
    use crate::ui::connection::state::{ConnectSource, ConnectionUi};
    use crate::ui::icons::{IconSlot, UiIcon};
    use crate::ui::remote::files::RemoteBrowser;
    use crate::ui::shell::tabs::{MAX_TABS, TabIndicator, followed_profile, tab_title};
    use crate::ui::shell::test_support::demo_profile;
    use crate::ui::style::palette::{TAB_DOT_CONNECTED, TEXT_DISABLED, WARNING, nav_width};

    /// Sub-pixel tolerance for f32 geometry sums: rounding accumulated over 12
    /// tabs stays around 1e-4 px, far below anything visible or layout-relevant.
    const LAYOUT_EPSILON: f32 = 0.001;
    /// Minimum title width left in a resting narrow tab (close collapsed):
    /// two 13.5 px CJK glyphs or about four Latin characters stay readable.
    const MIN_RESTING_TITLE_WIDTH: f32 = 27.0;
    /// Minimum title width left while a narrow tab shows its close button:
    /// the truncated title still keeps an ellipsis and part of a glyph.
    const MIN_OPEN_TITLE_WIDTH: f32 = 10.0;
    /// Left + right 1 px outline of the tab sit inside its width.
    const TAB_BORDER_SIDES: f32 = 2.0;

    /// Title width left in a narrow tab, where the close button takes layout
    /// space only while shown (active tab, or hovered inactive tab).
    fn narrow_title_width(tab_width: f32, leading: f32, close_shown: bool) -> f32 {
        let mut chrome = TAB_BORDER_SIDES
            + TAB_NARROW_PAD_LEFT
            + leading
            + TAB_NARROW_GAP
            + TAB_NARROW_PAD_RIGHT;
        if close_shown {
            chrome += TAB_NARROW_CLOSE;
        }
        tab_width - chrome
    }

    fn demo_browser() -> RemoteBrowser {
        let settings = Settings::default();
        RemoteBrowser::new(
            "/home/user",
            settings.sort,
            settings.show_hidden,
            settings.column_widths,
        )
    }

    #[test]
    fn title_bar_metrics_follow_the_workspace_contract() {
        assert_eq!(TAB_BAR_HEIGHT, 42.0);
        assert_eq!(TAB_TOP_GAP, 5.0);
        assert_eq!(TAB_HEIGHT, 37.0);
        assert_eq!(TAB_ARC, 10.0);
        assert_eq!(TAB_ARC_BLOCK_SIZE, 20.0);
        assert_eq!(TAB_MAX_WIDTH, 168.0);
        assert_eq!(TAB_NARROW_WIDTH, 120.0);
        assert_eq!(nav_width(1120.0), 196.0);
        assert_eq!(nav_width(1040.0), 177.0);
    }

    #[test]
    fn tab_icons_map_to_ui_icons() {
        assert_eq!(tab_icon(TabIndicator::Home), UiIcon::Home);
        assert_eq!(tab_icon(TabIndicator::Connected), UiIcon::Server);
        assert_eq!(tab_icon(TabIndicator::Busy), UiIcon::Server);
        assert_eq!(tab_icon(TabIndicator::Pending), UiIcon::Server);
        assert_eq!(tab_icon(TabIndicator::Settings), UiIcon::Settings);
        assert_eq!(tab_icon(TabIndicator::WhatsNew), UiIcon::Info);
    }

    #[test]
    fn tab_title_and_metrics_match_the_web_titlebar() {
        let body_size = crate::theme::visual().body_size;
        let title_size = body_size - TAB_TITLE_OFFSET;
        assert_eq!(title_size, 13.5);
        assert_eq!(title_size * TAB_TITLE_LINE_HEIGHT, 13.5 * 1.45);
        assert_eq!(IconSlot::Menu.px(), 16.0);
        assert_eq!(IconSlot::Inline.px(), 14.0);
        assert_eq!(TAB_NORMAL_PAD_LEFT, 12.0);
        assert_eq!(TAB_NORMAL_GAP, 9.0);
        assert_eq!(TAB_NORMAL_CLOSE, 23.0);
        assert_eq!(TAB_CLOSE_GAP, 6.0);
        assert_eq!(TAB_NEW_SIZE, 30.0);
    }

    #[test]
    fn tab_width_prefers_168_and_fits_twelve_tabs() {
        assert_eq!(tab_width(1120.0, 3), TAB_MAX_WIDTH);
        assert_eq!(tab_width(1120.0, 4), TAB_MAX_WIDTH);
        assert_eq!(tab_width(1040.0, 4), TAB_MAX_WIDTH);

        // Normal-width tabs keep the server glyph + trailing dot; once the
        // computed width drops below the narrow threshold only the leading
        // status dot remains.
        let six_roomy = tab_width(1120.0, 6);
        assert!(
            (TAB_NARROW_WIDTH..TAB_MAX_WIDTH).contains(&six_roomy),
            "six_roomy={six_roomy}"
        );
        let seven_roomy = tab_width(1120.0, 7);
        assert!(seven_roomy < TAB_NARROW_WIDTH, "seven_roomy={seven_roomy}");
        let six_min = tab_width(1040.0, 6);
        assert!(six_min < TAB_NARROW_WIDTH, "six_min={six_min}");
        let eight = tab_width(1120.0, 8);
        assert!(
            (TAB_COMPACT_MIN_WIDTH..TAB_NARROW_WIDTH).contains(&eight),
            "eight={eight}"
        );

        for viewport in [1120.0, 1081.0, 1080.0, 1040.0] {
            let width = tab_width(viewport, MAX_TABS);
            assert!(
                (TAB_COMPACT_MIN_WIDTH..TAB_NARROW_WIDTH).contains(&width),
                "viewport={viewport} width={width}"
            );
            let strip_width = viewport - nav_width(viewport) - TAB_BAR_CONTROLS_WIDTH;
            let tabs_total = width * MAX_TABS as f32 + 2.0 * (MAX_TABS as f32 - 1.0);
            let available = strip_width - TAB_STRIP_LEFT_PADDING - TAB_PLUS_SLOT_WIDTH;
            assert!(
                tabs_total <= available + LAYOUT_EPSILON,
                "viewport={viewport} tabs_total={tabs_total} available={available}"
            );
            assert_eq!(tab_left(0, width), TAB_STRIP_LEFT_PADDING);
            let last_right = tab_left(MAX_TABS - 1, width) + width;
            let plus_x = plus_left(width, MAX_TABS);
            assert!(
                plus_x - last_right >= TAB_ARC - LAYOUT_EPSILON,
                "plus must clear the curved shoulder: {plus_x} vs {last_right}"
            );
            assert!(
                plus_x + super::TAB_NEW_SIZE <= strip_width + LAYOUT_EPSILON,
                "plus must stay inside the tab strip at {viewport}px"
            );
        }
    }

    #[test]
    fn close_button_is_collapsed_only_on_inactive_unhovered_tabs() {
        assert!(tab_shows_close(true, false));
        assert!(tab_shows_close(true, true));
        assert!(tab_shows_close(false, true));
        assert!(!tab_shows_close(false, false));
    }

    #[test]
    fn compact_twelve_tab_titles_stay_readable_with_the_invisible_close_collapsed() {
        for viewport in [1120.0, 1081.0, 1080.0, 1040.0] {
            let width = tab_width(viewport, MAX_TABS);
            assert!(
                width < TAB_NARROW_WIDTH,
                "viewport={viewport} width={width}"
            );
            // Connection tabs lead with the 7 px status dot; home, settings
            // and what's-new tabs keep their 14 px icon, the tightest case.
            for leading in [TAB_DOT_SIZE, IconSlot::Inline.px()] {
                let resting = narrow_title_width(width, leading, false);
                assert!(
                    resting >= MIN_RESTING_TITLE_WIDTH,
                    "viewport={viewport} leading={leading} resting title={resting}"
                );
                let open = narrow_title_width(width, leading, true);
                assert!(
                    open >= MIN_OPEN_TITLE_WIDTH,
                    "viewport={viewport} leading={leading} open title={open}"
                );
            }
        }
    }

    #[test]
    fn status_dots_track_connection_state_and_skip_non_connection_tabs() {
        assert_eq!(
            tab_status_color(TabIndicator::Connected),
            Some(TAB_DOT_CONNECTED)
        );
        assert_eq!(tab_status_color(TabIndicator::Busy), Some(WARNING));
        assert_eq!(tab_status_color(TabIndicator::Pending), Some(TEXT_DISABLED));
        assert_eq!(tab_status_color(TabIndicator::Home), None);
        assert_eq!(tab_status_color(TabIndicator::Settings), None);
        assert_eq!(tab_status_color(TabIndicator::WhatsNew), None);
    }

    #[test]
    fn title_and_indicator_track_connection_lifecycle() {
        let profile = demo_profile();
        let mut ui = ConnectionUi::new();
        let mut browser = demo_browser();

        assert_eq!(tab_title(&ui), "首页");
        assert_eq!(tab_indicator(&ui), TabIndicator::Home);
        assert_eq!(tab_tooltip_lines(&ui, &browser), vec!["首页".to_string()]);

        assert!(ui.start_attempt(&profile, profile.display_name(), ConnectSource::Home));
        assert_eq!(tab_title(&ui), "linux-lab");
        assert_eq!(tab_indicator(&ui), TabIndicator::Busy);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser),
            vec![
                "linux-lab".to_string(),
                "192.0.2.10:22".to_string(),
                "正在连接…".to_string()
            ]
        );

        ui.on_event(&crate::ssh::Event::HostKeyPrompt(HostKeyPrompt {
            profile_id: profile.id.clone(),
            host: profile.host.clone(),
            port: profile.port,
            algorithm: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:demo".to_string(),
            kind: HostKeyPromptKind::Unknown,
        }));
        assert_eq!(tab_indicator(&ui), TabIndicator::Busy);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser).last().map(String::as_str),
            Some("等待确认主机指纹…")
        );

        ui.on_event(&crate::ssh::Event::Connected(ConnectedInfo {
            profile_id: profile.id.clone(),
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            home_dir: "/home/user".to_string(),
        }));
        assert_eq!(tab_title(&ui), "linux-lab");
        assert_eq!(tab_indicator(&ui), TabIndicator::Connected);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser),
            vec![
                "linux-lab".to_string(),
                "192.0.2.10:22".to_string(),
                "/home/user".to_string()
            ]
        );

        browser.path = "/home/user/project".to_string();
        ui.on_event(&crate::ssh::Event::StateChanged(
            ConnectionState::Disconnecting,
        ));
        assert_eq!(tab_indicator(&ui), TabIndicator::Busy);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser).last().map(String::as_str),
            Some("正在断开…")
        );
    }

    #[test]
    fn pending_remote_tab_shows_profile_title_and_pending_state() {
        use crate::ui::shell::state::{PendingRemote, Screen};
        let profile = demo_profile();
        let mut ui = ConnectionUi::new();
        ui.screen = Screen::RemotePending(PendingRemote {
            profile_id: profile.id.clone(),
            display_name: profile.display_name(),
            endpoint: profile.endpoint(),
        });
        let browser = demo_browser();
        assert_eq!(tab_title(&ui), "linux-lab");
        assert_eq!(tab_indicator(&ui), TabIndicator::Pending);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser),
            vec![
                "linux-lab".to_string(),
                "192.0.2.10:22".to_string(),
                "待连接".to_string()
            ]
        );
        assert_eq!(followed_profile(&ui), None);
    }
}
