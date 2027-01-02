//! Remote workspace left rail: connection pill menu, remote locations and
//! quick-access pins.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::DrawerPage;
use crate::sftp::EntryKind;
use crate::ssh::ConnectionState;
use crate::transfer::{
    TransferDirection, TransferStatus, TransferTask, format_bytes, format_eta, format_speed,
};
use crate::ui::components::dot;
use crate::ui::icons::{IconSlot, UiIcon, entry_icon, icon as render_icon};
use crate::ui::shell::state::Screen;
use crate::ui::shell::titlebar::TAB_BAR_HEIGHT;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

const SIDEBAR_PADDING_X: f32 = 12.0;
const SIDEBAR_PADDING_X_COMPACT: f32 = 10.0;
const SIDEBAR_PILL_HEIGHT: f32 = 34.0;
const SIDEBAR_PILL_PADDING_LEFT: f32 = 12.0;
const SIDEBAR_PILL_PADDING_RIGHT: f32 = 10.0;
const SIDEBAR_PILL_PADDING_COMPACT: f32 = 8.0;
const SIDEBAR_PILL_GAP: f32 = 4.0;
const SIDEBAR_PILL_CONTENT_GAP: f32 = 8.0;
const SIDEBAR_PILL_CONTENT_GAP_COMPACT: f32 = 5.0;
const SIDEBAR_SECTION_HEIGHT: f32 = 35.0;
const SIDEBAR_SECTION_MARGIN_TOP: f32 = 9.0;
const SIDEBAR_ITEM_HEIGHT: f32 = 36.0;
const SIDEBAR_ITEM_GAP: f32 = 3.0;
const SIDEBAR_ITEM_PADDING_LEFT: f32 = 11.0;
const SIDEBAR_ITEM_PADDING_RIGHT: f32 = 6.0;
const SIDEBAR_ITEM_GAP_X: f32 = 11.0;
const SIDEBAR_ITEM_RADIUS: f32 = 7.0;
const SIDEBAR_PIN_ADD_SIZE: f32 = 22.0;
const SIDEBAR_PIN_REMOVE_SIZE: f32 = 22.0;
const SIDEBAR_JOB_PADDING_TOP: f32 = 14.0;
const SIDEBAR_JOB_PADDING_BOTTOM: f32 = 19.0;
const SIDEBAR_JOB_PADDING_X: f32 = 6.0;
const SIDEBAR_JOB_CARD_PADDING_TOP: f32 = 2.0;
const SIDEBAR_JOB_CARD_PADDING_BOTTOM: f32 = 4.0;
const SIDEBAR_JOB_CARD_PADDING_X: f32 = 4.0;
const SIDEBAR_JOB_CARD_RADIUS: f32 = 8.0;
const SIDEBAR_JOB_ICON_SIZE: f32 = 15.0;
const SIDEBAR_JOB_BAR_HEIGHT: f32 = 4.0;
const SIDEBAR_JOB_BAR_RADIUS: f32 = 5.0;
const SIDEBAR_JOB_MUTED_BAR: u32 = 0x8798B0;
const SIDEBAR_JOB_TRACK: u32 = 0xE0E7F1;
const PINNED_INDICATOR_COLOR: u32 = 0xEB9B13;

/// Colours ported from Playground `SideBar.vue`.
const SIDEBAR_PILL_BORDER: u32 = 0xD9E2EF;
const SIDEBAR_PILL_HOVER_BORDER: u32 = 0xAAC9FD;
const SIDEBAR_PILL_HOVER_BG: u32 = 0xF1F6FF;
const SIDEBAR_PILL_ACTIVE_BG: u32 = 0xE7F0F9;
const SIDEBAR_PILL_TEXT: u32 = 0x334158;
const SIDEBAR_PILL_CHEVRON: u32 = 0x7B899D;
const SIDEBAR_SECTION_TEXT: u32 = 0x758299;
const SIDEBAR_ITEM_TEXT: u32 = 0x344056;
const SIDEBAR_ITEM_ICON: u32 = 0x5C6B80;
const SIDEBAR_ITEM_HOVER_BG: u32 = 0xECF0F6;
const SIDEBAR_ITEM_SELECTED_BG: u32 = 0xE1EDFF;
const SIDEBAR_ITEM_SELECTED_FG: u32 = 0x185DE0;
const SIDEBAR_PIN_ADD_HOVER_BG: u32 = 0xE4E9F1;
const SIDEBAR_PIN_REMOVE_HOVER_BG: u32 = 0xDBE2EE;
const SIDEBAR_RULE_COLOR: u32 = 0xE4E8EF;
/// Active transfer job state text from Playground `ActiveJob.vue`.
const SIDEBAR_JOB_STATE_TEXT: u32 = 0x43536D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarJobState {
    Running,
    Preparing,
    WaitingReconnect,
    ConflictPending,
    Queued,
}

impl SidebarJobState {
    fn from_task(task: &TransferTask) -> Option<Self> {
        match &task.status {
            TransferStatus::Running => Some(Self::Running),
            TransferStatus::Preparing => Some(Self::Preparing),
            TransferStatus::WaitingReconnect => Some(Self::WaitingReconnect),
            TransferStatus::ConflictPending => Some(Self::ConflictPending),
            TransferStatus::Queued => Some(Self::Queued),
            TransferStatus::Done | TransferStatus::Failed | TransferStatus::Canceled => None,
        }
    }

    /// Higher wins when a tab has several unfinished root tasks.
    fn priority(self) -> u8 {
        match self {
            Self::Running => 5,
            Self::Preparing => 4,
            Self::WaitingReconnect => 3,
            Self::ConflictPending => 2,
            Self::Queued => 1,
        }
    }

    fn label(self, direction: TransferDirection, note: Option<&str>) -> String {
        match self {
            Self::Running => match note {
                Some(note) if note.starts_with("重试") => note.to_string(),
                _ => match direction {
                    TransferDirection::Upload => "正在上传",
                    TransferDirection::Download => "正在下载",
                }
                .to_string(),
            },
            Self::Preparing => "准备中…".to_string(),
            Self::WaitingReconnect => "等待重连".to_string(),
            Self::ConflictPending => "等待确认冲突".to_string(),
            Self::Queued => {
                if note == Some("等待连接") {
                    "等待连接".to_string()
                } else {
                    "排队等待".to_string()
                }
            }
        }
    }

    fn progress_color(self) -> u32 {
        match self {
            Self::Running | Self::Preparing => PRIMARY,
            Self::WaitingReconnect | Self::ConflictPending | Self::Queued => SIDEBAR_JOB_MUTED_BAR,
        }
    }
}

/// Display snapshot of the active root task for the sidebar card. Only values
/// actually present on the task are kept; stale speed/ETA values on non-running
/// states degrade to `—`.
#[derive(Clone, Debug, PartialEq)]
struct SidebarJobSummary {
    direction: TransferDirection,
    name: String,
    state: SidebarJobState,
    note: Option<String>,
    percent: u8,
    transferred_bytes: u64,
    total_bytes: u64,
    speed_bps: f64,
    eta_secs: Option<u64>,
}

impl SidebarJobSummary {
    fn from_task(task: &TransferTask) -> Self {
        let state = SidebarJobState::from_task(task).expect("active transfer task");
        let total_bytes = task.total_bytes;
        let transferred_bytes = task.transferred_bytes.min(total_bytes);
        let (speed_bps, eta_secs) = if state == SidebarJobState::Running {
            let speed = if task.speed_bps.is_finite() && task.speed_bps > 0.0 {
                task.speed_bps
            } else {
                0.0
            };
            (speed, task.eta_secs)
        } else {
            (0.0, None)
        };
        Self {
            direction: task.direction,
            name: job_display_name(task),
            state,
            note: task.note.clone(),
            percent: task.percent().min(100),
            transferred_bytes,
            total_bytes,
            speed_bps,
            eta_secs,
        }
    }

    fn state_label(&self) -> String {
        self.state.label(self.direction, self.note.as_deref())
    }

    fn transferred_label(&self) -> String {
        format_bytes(self.transferred_bytes)
    }

    fn total_label(&self) -> String {
        format_bytes(self.total_bytes)
    }

    fn speed_label(&self) -> String {
        format_speed(self.speed_bps)
    }

    fn eta_label(&self) -> String {
        format_eta(self.eta_secs)
    }

    fn eta_value_label(&self) -> String {
        let label = self.eta_label();
        label.strip_prefix("剩 ").unwrap_or(&label).to_string()
    }

    fn progress_fraction(&self) -> f32 {
        (f32::from(self.percent) / 100.0).clamp(0.0, 1.0)
    }
}

fn job_display_name(task: &TransferTask) -> String {
    if !task.name.trim().is_empty() {
        return task.name.clone();
    }
    if let Some(current) = task.current_name.as_deref()
        && !current.trim().is_empty()
    {
        return current.to_string();
    }
    let source = task.source_label.trim();
    if !source.is_empty() {
        return source
            .rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            .unwrap_or(source)
            .to_string();
    }
    "未命名任务".to_string()
}

/// Picks the highest-priority unfinished root task for the active tab; ties
/// keep the earlier task in the snapshot. Finished-only tabs return `None` so
/// the card collapses when idle.
fn active_job_summary(tasks: &[TransferTask]) -> Option<SidebarJobSummary> {
    let mut selected: Option<(u8, &TransferTask)> = None;
    for task in tasks {
        let Some(state) = SidebarJobState::from_task(task) else {
            continue;
        };
        let priority = state.priority();
        if selected.is_none_or(|(best, _)| priority > best) {
            selected = Some((priority, task));
        }
    }
    selected.map(|(_, task)| SidebarJobSummary::from_task(task))
}

/// Fixed window-space anchor for the connection pill menu: left edge of the
/// sidebar pill, just below it.
fn pill_menu_anchor(sidebar_padding_x: f32) -> (Pixels, Pixels) {
    (
        px(sidebar_padding_x),
        px(TAB_BAR_HEIGHT + (REMOTE_TOP_BAR_HEIGHT + SIDEBAR_PILL_HEIGHT) / 2.0 + SIDEBAR_PILL_GAP),
    )
}

impl AppShell {
    pub(super) fn render_remote_sidebar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return div().id("remote-sidebar");
        };
        let session = session.clone();
        let view = cx.entity();
        let visual = crate::theme::visual();
        let section_size = font_px(visual.body_size - 2.0);
        let pill_text_size = font_px(visual.meta_size);
        let job_top_size = font_px(visual.meta_size - 1.0);
        let job_name_size = font_px(visual.meta_size);
        let job_meta_size = job_top_size;
        let viewport_width = f32::from(window.viewport_size().width);
        let compact = nav_width(viewport_width) < NAV_WIDTH;
        let sidebar_padding_x = if compact {
            SIDEBAR_PADDING_X_COMPACT
        } else {
            SIDEBAR_PADDING_X
        };
        let (pill_padding_left, pill_padding_right) = if compact {
            (SIDEBAR_PILL_PADDING_COMPACT, SIDEBAR_PILL_PADDING_COMPACT)
        } else {
            (SIDEBAR_PILL_PADDING_LEFT, SIDEBAR_PILL_PADDING_RIGHT)
        };
        let pill_content_gap = if compact {
            SIDEBAR_PILL_CONTENT_GAP_COMPACT
        } else {
            SIDEBAR_PILL_CONTENT_GAP
        };
        let reconnecting = self.active.ui.reconnect.is_some();
        let effective_path = self
            .active
            .reconnect_target
            .clone()
            .unwrap_or_else(|| self.active.remote.path.clone());
        let current_path = self.active.remote.path.clone();
        let disconnecting = self.active.ui.state == ConnectionState::Disconnecting;
        let display_name = session.display_name.clone();
        let (dot_color, status_label, pill_label) = if disconnecting {
            (
                TEXT_DISABLED,
                "正在断开…".to_string(),
                "正在断开…".to_string(),
            )
        } else if reconnecting {
            (WARNING, "重连中…".to_string(), "重连中…".to_string())
        } else {
            let status_label = "已连接".to_string();
            let pill_label = if compact {
                display_name.clone()
            } else {
                format!("{status_label} · {display_name}")
            };
            (SUCCESS, status_label, pill_label)
        };
        let pill_tooltip: SharedString = format!("{status_label} · {display_name}").into();

        let view_pill = view.clone();
        let (menu_x, menu_y) = pill_menu_anchor(sidebar_padding_x);
        let pill = h_flex()
            .id("remote-connection-pill")
            .w_full()
            .min_w_0()
            .h(px(SIDEBAR_PILL_HEIGHT))
            .pl(px(pill_padding_left))
            .pr(px(pill_padding_right))
            .gap(px(pill_content_gap))
            .items_center()
            .rounded(px(17.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(SIDEBAR_PILL_BORDER))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .hover(|s| {
                s.bg(rgb(SIDEBAR_PILL_HOVER_BG))
                    .border_color(rgb(SIDEBAR_PILL_HOVER_BORDER))
            })
            .active(|s| s.bg(rgb(SIDEBAR_PILL_ACTIVE_BG)))
            .child(dot(7., dot_color).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(pill_text_size)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(SIDEBAR_PILL_TEXT))
                    .whitespace_nowrap()
                    .truncate()
                    .child(pill_label),
            )
            .child(
                render_icon(UiIcon::ChevronDown, IconSlot::Inline)
                    .flex_shrink_0()
                    .text_color(rgb(SIDEBAR_PILL_CHEVRON)),
            )
            .on_click(move |_, window, cx| {
                view_pill.update(cx, |this, cx| {
                    this.open_pill_menu(menu_x, menu_y, window, cx)
                });
            })
            .tooltip(move |window, cx| Tooltip::new(pill_tooltip.clone()).build(window, cx));

        let home_target = self.active.remote.home_dir.clone();
        let home_selected = if reconnecting {
            effective_path == self.active.remote.home_dir
        } else {
            self.active.remote.is_home()
        };
        let root_selected = if reconnecting {
            effective_path == "/"
        } else {
            self.active.remote.is_root()
        };
        let profile_id = session.profile_id.as_str().to_string();
        let pinned_paths: Vec<String> = match self
            .pin_drag
            .as_ref()
            .filter(|drag| drag.profile_id == profile_id)
        {
            Some(drag) => drag.order.clone(),
            None => self
                .settings
                .settings()
                .pinned_paths
                .iter()
                .filter(|entry| entry.profile_id == profile_id)
                .map(|entry| entry.path.clone())
                .collect(),
        };
        let pinned_current = self.is_pinned_remote_path(&current_path);
        let connected = !reconnecting && self.active.ui.state == ConnectionState::Connected;
        let has_path = !current_path.trim().is_empty() && current_path.starts_with('/');
        let pin_can_add = connected && has_path && !pinned_current;

        let view_pin = view.clone();
        let pin_path = current_path.clone();
        let pin_button_base = h_flex()
            .id("remote-pin-add")
            .size(px(SIDEBAR_PIN_ADD_SIZE))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(7.));
        let pin_button = if pinned_current {
            pin_button_base
                .block_mouse_except_scroll()
                .tooltip(|window, cx| Tooltip::new("当前目录已固定到快捷访问").build(window, cx))
                .child(
                    render_icon(UiIcon::Star, IconSlot::Custom(15.))
                        .text_color(rgb(PINNED_INDICATOR_COLOR)),
                )
        } else if pin_can_add {
            pin_button_base
                .block_mouse_except_scroll()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(SIDEBAR_PIN_ADD_HOVER_BG)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, _, cx| {
                    let path = pin_path.clone();
                    view_pin.update(cx, |this, cx| {
                        if this.active.ui.reconnect.is_some()
                            || this.active.ui.state != ConnectionState::Connected
                            || this.is_pinned_remote_path(&path)
                            || path.trim().is_empty()
                            || !path.starts_with('/')
                        {
                            return;
                        }
                        this.toggle_pinned_remote_path(&path, cx);
                    });
                })
                .tooltip(|window, cx| Tooltip::new("固定当前目录").build(window, cx))
                .child(
                    render_icon(UiIcon::Plus, IconSlot::Custom(15.))
                        .text_color(rgb(SIDEBAR_ITEM_ICON)),
                )
        } else {
            pin_button_base.child(
                render_icon(UiIcon::Plus, IconSlot::Custom(15.)).text_color(rgb(TEXT_DISABLED)),
            )
        };

        let mut scroll = v_flex()
            .id("remote-sidebar-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(px(12.))
            .child(
                div()
                    .h(px(SIDEBAR_SECTION_HEIGHT))
                    .mt(px(SIDEBAR_SECTION_MARGIN_TOP))
                    .pl(px(SIDEBAR_ITEM_PADDING_LEFT))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .text_size(section_size)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(SIDEBAR_SECTION_TEXT))
                    .whitespace_nowrap()
                    .child("远程位置"),
            )
            .child(sidebar_row(
                view.clone(),
                "remote-nav-home",
                UiIcon::Home,
                "主目录".into(),
                home_selected,
                home_target,
            ))
            .child(sidebar_row(
                view.clone(),
                "remote-nav-root",
                UiIcon::Root,
                "根目录 /".into(),
                root_selected,
                "/".to_string(),
            ))
            .child(
                div()
                    .mx(px(8.))
                    .mt(px(12.))
                    .h(px(1.))
                    .bg(rgb(SIDEBAR_RULE_COLOR)),
            )
            .child(
                h_flex()
                    .h(px(SIDEBAR_SECTION_HEIGHT))
                    .mt(px(SIDEBAR_SECTION_MARGIN_TOP))
                    .pl(px(SIDEBAR_ITEM_PADDING_LEFT))
                    .pr(px(9.))
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(section_size)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(SIDEBAR_SECTION_TEXT))
                            .whitespace_nowrap()
                            .child("快捷访问"),
                    )
                    .child(pin_button),
            );

        for (index, path) in pinned_paths.into_iter().enumerate() {
            let selected = effective_path == path;
            let lifted = self
                .pin_drag
                .as_ref()
                .is_some_and(|drag| drag.profile_id == profile_id && drag.path == path);
            let over_path = path.clone();
            scroll = scroll.child(
                div()
                    .id(format!("remote-pin-slot-{index}"))
                    .relative()
                    .w_full()
                    .h(px(SIDEBAR_ITEM_HEIGHT + SIDEBAR_ITEM_GAP))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<PinnedDrag>, _window, cx| {
                            this.on_pin_drag_move(&over_path, event, cx);
                        },
                    ))
                    .child(sidebar_pinned_row(
                        view.clone(),
                        index,
                        path,
                        selected,
                        lifted,
                    )),
            );
        }

        let mut sidebar = v_flex()
            .id("remote-sidebar")
            .w(px(nav_width(viewport_width)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(NAV_BG))
            .border_r_1()
            .border_color(rgb(NAV_BORDER))
            .overflow_hidden()
            .px(px(sidebar_padding_x))
            .pt(px(10.))
            .child(div().w_full().pb(px(SIDEBAR_PILL_GAP)).child(pill))
            .child(scroll);
        if let Some(summary) = active_job_summary(&self.active.transfer_snapshot.tasks) {
            sidebar = sidebar.child(sidebar_active_job(
                &summary,
                view.clone(),
                job_top_size,
                job_name_size,
                job_meta_size,
            ));
        }
        sidebar
    }
}

fn sidebar_job_detail_row(label: &'static str, value: String, size: Pixels) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .gap(px(4.))
        .items_center()
        .mt(px(1.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(size)
                .text_color(rgb(TEXT_SECONDARY))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(size)
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(value),
        )
}

fn active_job_tooltip(summary: &SidebarJobSummary) -> String {
    fn push_unique(parts: &mut Vec<String>, part: String) {
        if !part.is_empty() && !parts.contains(&part) {
            parts.push(part);
        }
    }

    let mut parts = Vec::new();
    push_unique(&mut parts, summary.name.clone());
    push_unique(&mut parts, summary.state_label());
    if let Some(note) = summary.note.as_deref()
        && note.starts_with("重试")
    {
        push_unique(&mut parts, note.to_string());
    }
    push_unique(
        &mut parts,
        format!(
            "{} / {}",
            summary.transferred_label(),
            summary.total_label()
        ),
    );
    push_unique(&mut parts, summary.speed_label());
    push_unique(&mut parts, summary.eta_label());
    parts.join(" · ")
}

/// Active transfer card pinned below 快捷访问 and above the bottom status bar.
/// Clicking it opens/switches to the shared transfer drawer without toggling a
/// pause/resume action.
fn sidebar_active_job(
    summary: &SidebarJobSummary,
    view: Entity<AppShell>,
    top_size: Pixels,
    name_size: Pixels,
    meta_size: Pixels,
) -> Div {
    let direction_icon = match summary.direction {
        TransferDirection::Upload => UiIcon::Upload,
        TransferDirection::Download => UiIcon::Download,
    };
    let state_label = summary.state_label();
    let percent = summary.percent;
    let bar_color = summary.state.progress_color();
    let fraction = summary.progress_fraction();
    let transferred = summary.transferred_label();
    let total = format!("/ {}", summary.total_label());
    let speed = summary.speed_label();
    let eta = summary.eta_value_label();
    let tooltip_text = active_job_tooltip(summary);
    let view_open = view;
    let card = v_flex()
        .id("remote-sidebar-active-job")
        .w_full()
        .min_w_0()
        .px(px(SIDEBAR_JOB_CARD_PADDING_X))
        .pt(px(SIDEBAR_JOB_CARD_PADDING_TOP))
        .pb(px(SIDEBAR_JOB_CARD_PADDING_BOTTOM))
        .rounded(px(SIDEBAR_JOB_CARD_RADIUS))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SECONDARY_BG)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            view_open.update(cx, |this, cx| {
                this.open_drawer(DrawerPage::Transfer, window, cx);
            });
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(7.))
                .mb(px(6.))
                .child(
                    render_icon(direction_icon, IconSlot::Custom(SIDEBAR_JOB_ICON_SIZE))
                        .flex_shrink_0()
                        .text_color(rgb(PRIMARY)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(top_size)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(SIDEBAR_JOB_STATE_TEXT))
                        .whitespace_nowrap()
                        .child(state_label),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(name_size)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child(summary.name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(name_size)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(PRIMARY))
                        .whitespace_nowrap()
                        .child(format!("{percent}%")),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(SIDEBAR_JOB_BAR_HEIGHT))
                .mt(px(9.))
                .mb(px(7.))
                .rounded(px(SIDEBAR_JOB_BAR_RADIUS))
                .bg(rgb(SIDEBAR_JOB_TRACK))
                .overflow_hidden()
                .child(
                    div()
                        .w(relative(fraction))
                        .min_w(px(if percent > 0 { 2.0 } else { 0.0 }))
                        .h_full()
                        .rounded(px(SIDEBAR_JOB_BAR_RADIUS))
                        .bg(rgb(bar_color)),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap(px(4.))
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(meta_size)
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child(transferred),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(meta_size)
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child(total),
                ),
        )
        .child(sidebar_job_detail_row("速度", speed, meta_size))
        .child(sidebar_job_detail_row("剩余", eta, meta_size));
    v_flex()
        .w_full()
        .flex_shrink_0()
        .pt(px(SIDEBAR_JOB_PADDING_TOP))
        .pb(px(SIDEBAR_JOB_PADDING_BOTTOM))
        .px(px(SIDEBAR_JOB_PADDING_X))
        .child(card)
}

fn sidebar_row(
    view: Entity<AppShell>,
    id: &'static str,
    icon: UiIcon,
    label: SharedString,
    selected: bool,
    target: String,
) -> Stateful<Div> {
    let item_size = font_px(crate::theme::visual().body_size - 0.5);
    let base = h_flex()
        .id(id)
        .relative()
        .w_full()
        .h(px(SIDEBAR_ITEM_HEIGHT))
        .mb(px(SIDEBAR_ITEM_GAP))
        .pl(px(SIDEBAR_ITEM_PADDING_LEFT))
        .pr(px(SIDEBAR_ITEM_PADDING_RIGHT))
        .gap(px(SIDEBAR_ITEM_GAP_X))
        .items_center()
        .rounded(px(SIDEBAR_ITEM_RADIUS))
        // Rows live inside the sidebar scroll viewport: block clicks/hover
        // from reaching content behind, but let the wheel reach the scroll
        // container (`occlude` would stop scroll handling at this hitbox).
        .block_mouse_except_scroll()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SIDEBAR_ITEM_HOVER_BG)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
    let base = if selected {
        base.bg(rgb(SIDEBAR_ITEM_SELECTED_BG))
    } else {
        base
    };
    base.child(
        render_icon(icon, IconSlot::Navigation).text_color(rgb(if selected {
            SIDEBAR_ITEM_SELECTED_FG
        } else {
            SIDEBAR_ITEM_ICON
        })),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(item_size)
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgb(if selected {
                SIDEBAR_ITEM_SELECTED_FG
            } else {
                SIDEBAR_ITEM_TEXT
            }))
            .whitespace_nowrap()
            .child(label),
    )
    .on_click(move |_, window, cx| {
        let target = target.clone();
        view.update(cx, |this, cx| this.remote_navigate_to(&target, window, cx));
    })
}

/// Drag payload for reordering a pinned folder in 快捷访问.
#[derive(Clone)]
struct PinnedDrag {
    path: String,
    label: String,
}

/// Active 快捷访问 pin drag: dragged path, owning profile and the working
/// order of that profile's pins. The working order lives here (not in
/// `settings.json`) until the drop, so dragging never writes the file on every
/// swap; `moved` blocks more than one swap until the next frame.
#[derive(Clone, Debug)]
pub(crate) struct PinDragState {
    pub(crate) profile_id: String,
    pub(crate) path: String,
    pub(crate) order: Vec<String>,
    pub(crate) moved: bool,
    pub(crate) changed: bool,
}

impl AppShell {
    /// A pinned row drag started (`on_drag`): snapshot the visible pin order
    /// and hide the original row while its copy follows the pointer.
    fn begin_pin_drag(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        if self
            .pin_drag
            .as_ref()
            .is_some_and(|drag| drag.profile_id == profile_id && drag.path == path)
        {
            return;
        }
        let order: Vec<String> = self
            .settings
            .settings()
            .pinned_paths
            .iter()
            .filter(|entry| entry.profile_id == profile_id)
            .map(|entry| entry.path.clone())
            .collect();
        if !order.iter().any(|pinned| pinned == path) {
            return;
        }
        self.pin_drag = Some(PinDragState {
            profile_id,
            path: path.to_string(),
            order,
            moved: false,
            changed: false,
        });
        cx.notify();
    }

    /// `on_drag_move` for one pinned slot. Every slot listener is invoked on
    /// every mouse move, so it only reacts when the pointer is inside this
    /// slot and has crossed that row's midline in the direction of travel.
    fn on_pin_drag_move(
        &mut self,
        over_path: &str,
        event: &DragMoveEvent<PinnedDrag>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.pin_drag.as_ref() else {
            return;
        };
        if drag.moved || drag.path != event.drag(cx).path {
            return;
        }
        let position = event.event.position;
        if !event.bounds.contains(&position) {
            return;
        }
        let Some(from) = drag.order.iter().position(|pinned| *pinned == drag.path) else {
            return;
        };
        let Some(over) = drag.order.iter().position(|pinned| pinned == over_path) else {
            return;
        };
        if from == over {
            return;
        }
        let pos = f32::from(position.y);
        let start = f32::from(event.bounds.origin.y);
        let len = f32::from(event.bounds.size.height);
        if !crate::ui::shell::tabs::crosses_midline(from, over, pos, start, len) {
            return;
        }
        if let Some(drag) = self.pin_drag.as_mut() {
            crate::ui::shell::tabs::move_item(&mut drag.order, from, over);
            drag.moved = true;
            drag.changed = true;
        }
        cx.notify();
    }
}

impl Render for PinnedDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(px(32.))
            .max_w(px(180.))
            .px(px(10.))
            .gap(px(8.))
            .items_center()
            .rounded(px(9.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md()
            .child(entry_icon(
                EntryKind::Directory,
                &self.label,
                IconSlot::Navigation.px(),
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(font_px(crate::theme::visual().body_size - 0.5))
                    .text_color(rgb(SIDEBAR_ITEM_TEXT))
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
    }
}

fn sidebar_pinned_row(
    view: Entity<AppShell>,
    index: usize,
    path: String,
    selected: bool,
    lifted: bool,
) -> Stateful<Div> {
    let item_size = font_px(crate::theme::visual().body_size - 0.5);
    let view_open = view.clone();
    let view_remove = view.clone();
    let view_drag = view.clone();
    let target = path.clone();
    let remove_path = path.clone();
    let tooltip_path = path.clone();
    let label = if path == "/" {
        "/".to_string()
    } else {
        path.rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(path.as_str())
            .to_string()
    };
    let drag = PinnedDrag {
        path: path.clone(),
        label: label.clone(),
    };
    let hover_group: SharedString = format!("remote-pin-hover-{index}").into();
    h_flex()
        .id(format!("remote-pin-{index}"))
        .group(hover_group.clone())
        .relative()
        .w_full()
        .h(px(SIDEBAR_ITEM_HEIGHT))
        .mb(px(SIDEBAR_ITEM_GAP))
        .pl(px(SIDEBAR_ITEM_PADDING_LEFT))
        .pr(px(SIDEBAR_ITEM_PADDING_RIGHT))
        .gap(px(SIDEBAR_ITEM_GAP_X))
        .items_center()
        .rounded(px(SIDEBAR_ITEM_RADIUS))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SIDEBAR_ITEM_HOVER_BG)))
        .when(selected, |el| el.bg(rgb(SIDEBAR_ITEM_SELECTED_BG)))
        .when(lifted, |el| el.invisible())
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_drag(drag, move |drag, _, _, cx| {
            cx.stop_propagation();
            let payload = drag.clone();
            let path = payload.path.clone();
            view_drag.update(cx, |this, cx| this.begin_pin_drag(&path, cx));
            cx.new(|_| payload)
        })
        .child(entry_icon(
            EntryKind::Directory,
            &label,
            IconSlot::Navigation.px(),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(item_size)
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if selected {
                    SIDEBAR_ITEM_SELECTED_FG
                } else {
                    SIDEBAR_ITEM_TEXT
                }))
                .whitespace_nowrap()
                .child(label),
        )
        .child(
            div()
                .id(format!("remote-pin-remove-{index}"))
                .size(px(SIDEBAR_PIN_REMOVE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded(px(7.))
                .block_mouse_except_scroll()
                .cursor_pointer()
                .invisible()
                .group_hover(hover_group, |s| s.visible())
                .hover(|s| s.bg(rgb(SIDEBAR_PIN_REMOVE_HOVER_BG)))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    view_remove.update(cx, |this, cx| {
                        this.remove_pinned_remote_path(&remove_path, cx);
                    });
                })
                .child(
                    render_icon(UiIcon::Close, IconSlot::Inline).text_color(rgb(SIDEBAR_ITEM_ICON)),
                ),
        )
        .on_click(move |_, window, cx| {
            view_open.update(cx, |this, cx| {
                this.remote_navigate_to(&target, window, cx);
            });
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip_path.clone()).build(window, cx))
}

#[cfg(test)]
mod tests {
    use super::{
        PINNED_INDICATOR_COLOR, SIDEBAR_ITEM_GAP, SIDEBAR_ITEM_GAP_X, SIDEBAR_ITEM_HEIGHT,
        SIDEBAR_ITEM_HOVER_BG, SIDEBAR_ITEM_PADDING_LEFT, SIDEBAR_ITEM_PADDING_RIGHT,
        SIDEBAR_ITEM_RADIUS, SIDEBAR_ITEM_SELECTED_BG, SIDEBAR_ITEM_SELECTED_FG, SIDEBAR_ITEM_TEXT,
        SIDEBAR_JOB_BAR_HEIGHT, SIDEBAR_JOB_CARD_PADDING_BOTTOM, SIDEBAR_JOB_CARD_PADDING_TOP,
        SIDEBAR_JOB_CARD_PADDING_X, SIDEBAR_JOB_CARD_RADIUS, SIDEBAR_JOB_ICON_SIZE,
        SIDEBAR_JOB_MUTED_BAR, SIDEBAR_JOB_PADDING_BOTTOM, SIDEBAR_JOB_PADDING_TOP,
        SIDEBAR_JOB_PADDING_X, SIDEBAR_JOB_STATE_TEXT, SIDEBAR_JOB_TRACK, SIDEBAR_PADDING_X,
        SIDEBAR_PADDING_X_COMPACT, SIDEBAR_PILL_CONTENT_GAP, SIDEBAR_PILL_CONTENT_GAP_COMPACT,
        SIDEBAR_PILL_HEIGHT, SIDEBAR_PIN_ADD_SIZE, SIDEBAR_PIN_REMOVE_SIZE, SIDEBAR_SECTION_HEIGHT,
        SIDEBAR_SECTION_MARGIN_TOP, SidebarJobState, active_job_summary, active_job_tooltip,
    };
    use crate::transfer::{
        TransferDirection, TransferError, TransferErrorKind, TransferStage, TransferStatus,
        TransferTask,
    };
    use crate::ui::icons::IconSlot;
    use crate::ui::style::palette::PRIMARY;

    fn task(
        id: u64,
        direction: TransferDirection,
        status: TransferStatus,
        name: &str,
    ) -> TransferTask {
        TransferTask {
            id,
            direction,
            name: name.to_string(),
            is_folder: false,
            source_label: String::new(),
            target_label: String::new(),
            status,
            total_bytes: 0,
            transferred_bytes: 0,
            speed_bps: 0.0,
            eta_secs: None,
            items: Vec::new(),
            skipped: 0,
            failed_items: 0,
            finished_items: 0,
            scan_items: 0,
            error: None,
            note: None,
            current_name: None,
        }
    }

    #[test]
    fn sidebar_quick_access_matches_web_spec() {
        assert_eq!(SIDEBAR_PADDING_X, 12.0);
        assert_eq!(SIDEBAR_PADDING_X_COMPACT, 10.0);
        assert_eq!(SIDEBAR_PILL_HEIGHT, 34.0);
        assert_eq!(SIDEBAR_SECTION_HEIGHT, 35.0);
        assert_eq!(SIDEBAR_SECTION_MARGIN_TOP, 9.0);
        assert_eq!(SIDEBAR_ITEM_HEIGHT, 36.0);
        assert_eq!(SIDEBAR_ITEM_GAP, 3.0);
        assert_eq!(SIDEBAR_ITEM_PADDING_LEFT, 11.0);
        assert_eq!(SIDEBAR_ITEM_PADDING_RIGHT, 6.0);
        assert_eq!(SIDEBAR_ITEM_GAP_X, 11.0);
        assert_eq!(SIDEBAR_ITEM_RADIUS, 7.0);
        assert_eq!(IconSlot::Navigation.px(), 18.0);
        assert_eq!(SIDEBAR_PIN_ADD_SIZE, 22.0);
        assert_eq!(SIDEBAR_PIN_REMOVE_SIZE, 22.0);
        assert_eq!(SIDEBAR_ITEM_TEXT, 0x344056);
        assert_eq!(SIDEBAR_ITEM_HOVER_BG, 0xECF0F6);
        assert_eq!(SIDEBAR_ITEM_SELECTED_BG, 0xE1EDFF);
        assert_eq!(SIDEBAR_ITEM_SELECTED_FG, 0x185DE0);
        assert_eq!(PINNED_INDICATOR_COLOR, 0xEB9B13);
        assert_eq!(SIDEBAR_PILL_CONTENT_GAP, 8.0);
        assert_eq!(SIDEBAR_PILL_CONTENT_GAP_COMPACT, 5.0);
    }

    #[test]
    fn active_job_is_hidden_when_tasks_are_empty_or_finished() {
        assert!(active_job_summary(&[]).is_none());
        let finished = [
            task(
                1,
                TransferDirection::Upload,
                TransferStatus::Done,
                "done.zip",
            ),
            task(
                2,
                TransferDirection::Download,
                TransferStatus::Failed,
                "failed.bin",
            ),
            task(
                3,
                TransferDirection::Upload,
                TransferStatus::Canceled,
                "canceled.txt",
            ),
        ];
        assert!(active_job_summary(&finished).is_none());
    }

    #[test]
    fn active_job_priority_prefers_running_then_other_unfinished_states() {
        let running = task(
            5,
            TransferDirection::Download,
            TransferStatus::Running,
            "running.zip",
        );
        let preparing = task(
            4,
            TransferDirection::Upload,
            TransferStatus::Preparing,
            "preparing",
        );
        let waiting = task(
            3,
            TransferDirection::Upload,
            TransferStatus::WaitingReconnect,
            "waiting",
        );
        let conflict = task(
            2,
            TransferDirection::Download,
            TransferStatus::ConflictPending,
            "conflict",
        );
        let queued = task(
            1,
            TransferDirection::Upload,
            TransferStatus::Queued,
            "queued",
        );
        let done = task(0, TransferDirection::Upload, TransferStatus::Done, "done");

        let summary = active_job_summary(&[
            done.clone(),
            queued.clone(),
            conflict.clone(),
            waiting.clone(),
            preparing.clone(),
            running.clone(),
        ])
        .expect("running task");
        assert_eq!(summary.name, "running.zip");
        assert_eq!(summary.direction, TransferDirection::Download);
        assert_eq!(summary.state, SidebarJobState::Running);
        assert_eq!(summary.state_label(), "正在下载");
        assert_eq!(summary.state.progress_color(), PRIMARY);

        let summary = active_job_summary(&[
            queued.clone(),
            conflict.clone(),
            waiting.clone(),
            preparing.clone(),
        ])
        .expect("preparing task");
        assert_eq!(summary.state, SidebarJobState::Preparing);
        assert_eq!(summary.state_label(), "准备中…");

        let summary = active_job_summary(&[queued.clone(), conflict.clone(), waiting.clone()])
            .expect("waiting task");
        assert_eq!(summary.state, SidebarJobState::WaitingReconnect);
        assert_eq!(summary.state_label(), "等待重连");
        assert_eq!(summary.state.progress_color(), SIDEBAR_JOB_MUTED_BAR);

        let summary =
            active_job_summary(&[queued.clone(), conflict.clone()]).expect("conflict task");
        assert_eq!(summary.state, SidebarJobState::ConflictPending);
        assert_eq!(summary.state_label(), "等待确认冲突");

        let summary = active_job_summary(&[queued]).expect("queued task");
        assert_eq!(summary.state, SidebarJobState::Queued);
        assert_eq!(summary.state_label(), "排队等待");

        // Ties keep the earlier root task in the snapshot.
        let first = task(
            8,
            TransferDirection::Upload,
            TransferStatus::Running,
            "first.bin",
        );
        let second = task(
            9,
            TransferDirection::Download,
            TransferStatus::Running,
            "second.bin",
        );
        assert_eq!(
            active_job_summary(&[first, second])
                .expect("first running")
                .name,
            "first.bin"
        );
    }

    #[test]
    fn active_job_labels_cover_direction_and_waiting_connection() {
        let mut upload = task(
            1,
            TransferDirection::Upload,
            TransferStatus::Running,
            "up.bin",
        );
        assert_eq!(
            active_job_summary(std::slice::from_ref(&upload))
                .expect("upload")
                .state_label(),
            "正在上传"
        );
        upload.note = Some("重试中（第 2 次）…".to_string());
        assert_eq!(
            active_job_summary(&[upload])
                .expect("upload retry")
                .state_label(),
            "重试中（第 2 次）…"
        );

        let mut waiting_connection = task(
            2,
            TransferDirection::Upload,
            TransferStatus::Queued,
            "offline.bin",
        );
        waiting_connection.note = Some("等待连接".to_string());
        assert_eq!(
            active_job_summary(&[waiting_connection])
                .expect("queued offline")
                .state_label(),
            "等待连接"
        );
    }

    #[test]
    fn active_job_progress_handles_zero_and_clamps_transferred_bytes() {
        let mut job = task(
            1,
            TransferDirection::Download,
            TransferStatus::Running,
            "file.bin",
        );
        job.total_bytes = 200;
        job.transferred_bytes = 50;
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.percent, 25);
        assert_eq!(summary.transferred_bytes, 50);
        assert_eq!(summary.total_bytes, 200);
        assert_eq!(summary.transferred_label(), "50 B");
        assert_eq!(summary.total_label(), "200 B");
        assert!((summary.progress_fraction() - 0.25).abs() < f32::EPSILON);

        job.transferred_bytes = 999;
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.percent, 100);
        assert_eq!(summary.transferred_bytes, 200);
        assert_eq!(summary.transferred_label(), "200 B");
        assert!((summary.progress_fraction() - 1.0).abs() < f32::EPSILON);

        job.total_bytes = 0;
        job.transferred_bytes = 128;
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.percent, 0);
        assert_eq!(summary.transferred_bytes, 0);
        assert_eq!(summary.total_bytes, 0);
        assert_eq!(summary.transferred_label(), "0 B");
        assert_eq!(summary.total_label(), "0 B");
        assert_eq!(summary.progress_fraction(), 0.0);
    }

    #[test]
    fn active_job_speed_and_eta_only_use_live_running_values() {
        let mut job = task(
            1,
            TransferDirection::Upload,
            TransferStatus::Running,
            "up.bin",
        );
        job.total_bytes = 4096;
        job.transferred_bytes = 1024;
        job.speed_bps = 1024.0;
        job.eta_secs = Some(90);
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.speed_label(), "1.0 KB/s");
        assert_eq!(summary.eta_label(), "剩 1 分");
        assert_eq!(summary.eta_value_label(), "1 分");

        job.speed_bps = 0.0;
        job.eta_secs = None;
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.speed_label(), "—");
        assert_eq!(summary.eta_label(), "—");
        assert_eq!(summary.eta_value_label(), "—");

        job.speed_bps = f64::NAN;
        job.eta_secs = Some(0);
        let summary = active_job_summary(std::slice::from_ref(&job)).expect("running");
        assert_eq!(summary.speed_label(), "—");
        assert_eq!(summary.eta_label(), "剩 0 秒");
        assert_eq!(summary.eta_value_label(), "0 秒");

        let mut waiting = task(
            2,
            TransferDirection::Download,
            TransferStatus::WaitingReconnect,
            "waiting.bin",
        );
        waiting.speed_bps = 2048.0;
        waiting.eta_secs = Some(30);
        let summary = active_job_summary(&[waiting]).expect("waiting");
        assert_eq!(summary.speed_label(), "—");
        assert_eq!(summary.eta_label(), "—");
        assert_eq!(summary.eta_value_label(), "—");
    }

    #[test]
    fn active_job_name_falls_back_when_task_name_is_empty() {
        let mut job = task(1, TransferDirection::Upload, TransferStatus::Running, "");
        job.current_name = Some("inner.txt".to_string());
        assert_eq!(
            active_job_summary(std::slice::from_ref(&job))
                .expect("current")
                .name,
            "inner.txt"
        );

        job.current_name = None;
        job.source_label = "/home/user/report.pdf".to_string();
        assert_eq!(
            active_job_summary(std::slice::from_ref(&job))
                .expect("source")
                .name,
            "report.pdf"
        );

        job.source_label.clear();
        assert_eq!(
            active_job_summary(std::slice::from_ref(&job))
                .expect("fallback")
                .name,
            "未命名任务"
        );
    }

    #[test]
    fn active_job_tooltip_adds_state_and_retry_note_without_duplicating_or_leaking_detail() {
        let mut upload = task(
            1,
            TransferDirection::Upload,
            TransferStatus::Running,
            "up.bin",
        );
        upload.total_bytes = 4096;
        upload.transferred_bytes = 1024;
        upload.speed_bps = 1024.0;
        upload.eta_secs = Some(90);
        let summary = active_job_summary(std::slice::from_ref(&upload)).expect("running");
        assert_eq!(
            active_job_tooltip(&summary),
            "up.bin · 正在上传 · 1.0 KB / 4.0 KB · 1.0 KB/s · 剩 1 分"
        );

        upload.note = Some("重试中（第 2 次）…".to_string());
        let summary = active_job_summary(&[upload]).expect("retrying");
        let tooltip = active_job_tooltip(&summary);
        assert_eq!(
            tooltip,
            "up.bin · 重试中（第 2 次）… · 1.0 KB / 4.0 KB · 1.0 KB/s · 剩 1 分"
        );
        assert_eq!(tooltip.matches("重试中（第 2 次）…").count(), 1);
        assert!(!tooltip.contains("正在上传"));

        let mut queued = task(
            2,
            TransferDirection::Download,
            TransferStatus::Queued,
            "queued.bin",
        );
        queued.note = Some("重试中（第 1 次）…".to_string());
        let summary = active_job_summary(&[queued]).expect("queued retry note");
        assert_eq!(
            active_job_tooltip(&summary),
            "queued.bin · 排队等待 · 重试中（第 1 次）… · 0 B / 0 B · —"
        );

        let mut waiting = task(
            3,
            TransferDirection::Download,
            TransferStatus::WaitingReconnect,
            "waiting.bin",
        );
        waiting.total_bytes = 4096;
        waiting.transferred_bytes = 1024;
        waiting.note = Some("源文件已变化，已重新传输".to_string());
        waiting.error = Some(TransferError::with_detail(
            TransferErrorKind::PermissionDenied,
            TransferStage::Read,
            "/home/user/secret-token",
        ));
        let summary = active_job_summary(&[waiting]).expect("waiting");
        let tooltip = active_job_tooltip(&summary);
        assert_eq!(tooltip, "waiting.bin · 等待重连 · 1.0 KB / 4.0 KB · —");
        assert!(!tooltip.contains("secret-token"));
        assert!(!tooltip.contains("源文件已变化"));
    }

    #[test]
    fn sidebar_active_job_card_metrics_fit_minimum_width_and_font_scale() {
        assert_eq!(SIDEBAR_JOB_PADDING_TOP, 14.0);
        assert_eq!(SIDEBAR_JOB_PADDING_BOTTOM, 19.0);
        assert_eq!(SIDEBAR_JOB_PADDING_X, 6.0);
        assert_eq!(SIDEBAR_JOB_CARD_PADDING_TOP, 2.0);
        assert_eq!(SIDEBAR_JOB_CARD_PADDING_BOTTOM, 4.0);
        assert_eq!(SIDEBAR_JOB_CARD_PADDING_X, 4.0);
        assert_eq!(SIDEBAR_JOB_CARD_RADIUS, 8.0);
        assert_eq!(SIDEBAR_JOB_ICON_SIZE, 15.0);
        assert_eq!(IconSlot::Custom(SIDEBAR_JOB_ICON_SIZE).px(), 15.0);
        assert_eq!(SIDEBAR_JOB_BAR_HEIGHT, 4.0);
        assert_eq!(SIDEBAR_JOB_TRACK, 0xE0E7F1);
        assert_eq!(SIDEBAR_JOB_STATE_TEXT, 0x43536D);
        // Minimum 177 px rail keeps a positive card content width at compact padding.
        let content_width = crate::ui::style::palette::NAV_WIDTH_COMPACT
            - 2.0 * SIDEBAR_PADDING_X_COMPACT
            - 2.0 * SIDEBAR_JOB_PADDING_X
            - 2.0 * SIDEBAR_JOB_CARD_PADDING_X;
        assert_eq!(content_width, 137.0);
    }
}
