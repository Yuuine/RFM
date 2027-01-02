//! Global bottom status bar: connection/SFTP rail, file/search summary,
//! transfer cluster and drawer buttons, plus the status-bar width budgets.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::transfer::{has_active_transfer, total_transfer_speed, transfer_summary};
use crate::app::AppShell;
use crate::config::DrawerPage;
use crate::ssh::ConnectionState;
use crate::ui::components::{dot, spinner};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::remote::files::selection_summary;
use crate::ui::remote::match_count;
use crate::ui::remote::search::{SearchState, selected_summary, status_summary};
use crate::ui::shell::state::Screen;
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

/// Status-bar and drawer-header slot widths (1120 px baseline). Text-bearing
/// slots grow with the active font scale so large levels never clip labels.
pub(super) const STATUS_CLEAR_SLOT_W: f32 = 96.0;
const STATUS_FILTER_SLOT_W: f32 = 112.0;
const STATUS_ONLY_ERRORS_SLOT_W: f32 = 94.0;
pub(super) const STATUS_COPY_SLOT_W: f32 = 28.0;
pub(super) const STATUS_CLOSE_SLOT_W: f32 = 28.0;
const STATUS_SPEED_SLOT_W: f32 = 68.0;
const STATUS_SUMMARY_SLOT_W: f32 = 116.0;
pub(super) const STATUS_ACTION_GAP: f32 = 8.0;
/// Fixed horizontal chrome around the filter and severity labels (icon gaps,
/// chevron, button padding and safety margin).
const STATUS_FILTER_CHROME_W: f32 = 60.0;
const STATUS_ONLY_ERRORS_CHROME_W: f32 = 12.0;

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

pub(super) fn log_filter_slot_width(scale: f32) -> f32 {
    let intrinsic = status_text_width("筛选日志", 12.0 * scale) + STATUS_FILTER_CHROME_W;
    STATUS_FILTER_SLOT_W.max(intrinsic).ceil()
}

pub(super) fn log_only_errors_slot_width(scale: f32) -> f32 {
    let intrinsic = status_text_width("仅错误/警告", 12.0 * scale) + STATUS_ONLY_ERRORS_CHROME_W;
    STATUS_ONLY_ERRORS_SLOT_W.max(intrinsic).ceil()
}

pub(super) fn log_header_actions_width(scale: f32) -> f32 {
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
pub(super) fn drawer_segment_width(label: &str, scale: f32) -> f32 {
    (14.0 + 5.0 + status_text_width(label, 13.0 * scale) + 20.0).ceil()
}

/// Centered recursive-search pill together with its estimated width for the
/// status-bar overflow budget.
struct CenteredSearchStatus {
    element: AnyElement,
    width: f32,
}

impl AppShell {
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
        let remote_rail_width = crate::ui::style::palette::nav_width(viewport_width);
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

#[cfg(test)]
mod tests {
    use super::{
        STATUS_ACTION_GAP, STATUS_FILTER_SLOT_W, STATUS_ONLY_ERRORS_SLOT_W, STATUS_SPEED_SLOT_W,
        STATUS_SUMMARY_SLOT_W, drawer_button_width, drawer_segment_width, fit_transfer_info,
        log_filter_slot_width, log_header_actions_width, log_only_errors_slot_width,
        rail_state_font_size, remote_rail_content_width, search_status_pill_width,
        speed_slot_width, status_right_available, status_text_width, summary_slot_width,
    };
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
        let rail = crate::ui::style::palette::nav_width(viewport);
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
        let rail = crate::ui::style::palette::nav_width(viewport);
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
}
