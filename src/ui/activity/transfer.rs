//! Transfer panel page (inside the shared bottom drawer), speed/summary
//! status-bar helpers, conflict dialog (board 07) and file-drop upload layer.

use std::collections::HashSet;
use std::time::Instant;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::DrawerPage;
use crate::transfer::{
    ConflictChoice, TransferDirection, TransferStatus, TransferTask, format_bytes, format_eta,
    format_speed,
};
use crate::ui::components::{BtnKind, btn, checkbox, modal_layer};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;
use crate::ui::shell::time::{format_local_minute, local_offset_secs};
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

/// Height of one root transfer row (uniform list row height).
pub(crate) const TRANSFER_ROOT_ROW_HEIGHT: f32 = 46.0;
/// Height of the transfer list header row.
const TRANSFER_HEADER_HEIGHT: f32 = 32.0;
/// Table columns mirror the ActivityDrawer grid: two flexible columns
/// (name/target at a 1.5:1.1 ratio) followed by fixed progress/speed/ETA/
/// status/actions columns.
const TRANSFER_COLUMN_GAP: f32 = 8.0;
const TRANSFER_NAME_MIN_W: f32 = 110.0;
const TRANSFER_NAME_GROW: f32 = 1.5;
const TRANSFER_TARGET_MIN_W: f32 = 100.0;
const TRANSFER_TARGET_GROW: f32 = 1.1;
const TRANSFER_PROGRESS_W: f32 = 140.0;
const TRANSFER_SPEED_W: f32 = 80.0;
const TRANSFER_ETA_W: f32 = 72.0;
const TRANSFER_STATUS_W: f32 = 100.0;
const TRANSFER_ACTIONS_W: f32 = 128.0;
/// Short failure label that the status column must fit at every font level.
const TRANSFER_STATUS_SHORT_TEXT: &str = "失败：权限不足";

/// Status column width: 100 px baseline, growing with the active font scale so
/// common short failure labels stay fully readable at the minimum window.
fn transfer_status_width(scale: f32) -> f32 {
    let text_width = TRANSFER_STATUS_SHORT_TEXT
        .chars()
        .map(|ch| if ch.is_ascii() { 0.62 } else { 1.0 })
        .sum::<f32>()
        * 12.0
        * scale;
    TRANSFER_STATUS_W.max((text_width + 4.0).ceil())
}
/// Hairline divider between transfer rows (matches the Web job table).
const TRANSFER_ROW_BORDER: u32 = 0xEFF2F7;
/// Indent of child rows so item names line up under the root task name.
const TRANSFER_ITEM_INDENT: f32 = 52.0;

/// GPUI-side transfer page state (belongs to a tab; the drawer itself is global).
pub(crate) struct TransferUi {
    /// Root task ids whose child rows are expanded.
    pub(crate) expanded: HashSet<u64>,
    pub(crate) scroll: UniformListScrollHandle,
    /// Whether the conflict dialog's "apply to all" checkbox is checked.
    pub(crate) conflict_apply_all: bool,
    /// An external file drag is currently hovering the window.
    pub(crate) drop_hover: bool,
}

impl TransferUi {
    pub(crate) fn new() -> Self {
        Self {
            expanded: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            conflict_apply_all: false,
            drop_hover: false,
        }
    }

    pub(crate) fn toggle_expanded(&mut self, root_id: u64) {
        if !self.expanded.insert(root_id) {
            self.expanded.remove(&root_id);
        }
    }
}

/// One flattened transfer page row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TransferRow {
    pub(crate) root_index: usize,
    pub(crate) item_index: Option<usize>,
}

/// Flattens tasks into page rows (roots in order, expanded folder children after).
pub(crate) fn flatten_rows(tasks: &[TransferTask], expanded: &HashSet<u64>) -> Vec<TransferRow> {
    let mut rows = Vec::new();
    for (root_index, task) in tasks.iter().enumerate() {
        rows.push(TransferRow {
            root_index,
            item_index: None,
        });
        if task.is_folder && expanded.contains(&task.id) {
            for item_index in 0..task.items.len() {
                rows.push(TransferRow {
                    root_index,
                    item_index: Some(item_index),
                });
            }
        }
    }
    rows
}

/// Aggregated status-bar transfer state, computed in one pass over tasks.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TransferStatusSummary {
    pub(crate) has_active: bool,
    pub(crate) unfinished: usize,
    pub(crate) speed_bps: f64,
    pub(crate) summary: Option<(String, bool)>,
}

/// Collects the status-bar fields and summary text with a single task scan.
pub(crate) fn summarize_transfer_status(tasks: &[TransferTask]) -> TransferStatusSummary {
    if tasks.is_empty() {
        return TransferStatusSummary::default();
    }
    let mut unfinished = 0usize;
    let mut speed_bps = 0.0;
    let mut has_conflict = false;
    let mut running = 0usize;
    let mut waiting = 0usize;
    let mut active_up = 0usize;
    let mut active_down = 0usize;
    let mut active_total = 0u64;
    let mut active_transferred = 0u64;
    let mut failed = 0usize;
    let mut queued = 0usize;
    let mut finished = 0usize;
    for task in tasks {
        if !task.status.is_finished() {
            unfinished += 1;
        }
        match task.status {
            TransferStatus::Running => {
                speed_bps += task.speed_bps;
                running += 1;
            }
            TransferStatus::Preparing => running += 1,
            TransferStatus::WaitingReconnect => waiting += 1,
            TransferStatus::ConflictPending => has_conflict = true,
            TransferStatus::Failed => failed += 1,
            TransferStatus::Queued => queued += 1,
            TransferStatus::Done | TransferStatus::Canceled => finished += 1,
        }
        if matches!(
            task.status,
            TransferStatus::Running | TransferStatus::Preparing | TransferStatus::WaitingReconnect
        ) {
            match task.direction {
                TransferDirection::Upload => active_up += 1,
                TransferDirection::Download => active_down += 1,
            }
            active_total += task.total_bytes;
            active_transferred += task.transferred_bytes.min(task.total_bytes);
        }
    }
    let summary = if has_conflict && running + waiting == 0 {
        Some(("等待确认冲突".to_string(), false))
    } else if running + waiting > 0 {
        let percent = active_transferred
            .saturating_mul(100)
            .checked_div(active_total)
            .unwrap_or(0)
            .min(100);
        let label = if running > 0 {
            "进行中"
        } else {
            "等待重连"
        };
        Some((
            format!("↑{active_up} ↓{active_down} {label} {percent}%"),
            false,
        ))
    } else if failed > 0 {
        Some((format!("{failed} 个失败"), true))
    } else if queued > 0 {
        Some(("等待连接".to_string(), false))
    } else if finished > 0 {
        Some((format!("{finished} 个已完成"), false))
    } else {
        None
    };
    TransferStatusSummary {
        has_active: unfinished > 0,
        unfinished,
        speed_bps,
        summary,
    }
}

/// Status bar summary text and whether it uses the danger colour.
#[cfg(test)]
pub(crate) fn transfer_summary(tasks: &[TransferTask]) -> Option<(String, bool)> {
    summarize_transfer_status(tasks).summary
}

fn status_color(status: &TransferStatus) -> u32 {
    match status {
        TransferStatus::Running | TransferStatus::Preparing | TransferStatus::Queued => PRIMARY,
        TransferStatus::Done => SUCCESS,
        TransferStatus::Failed | TransferStatus::Canceled => DANGER,
        TransferStatus::WaitingReconnect | TransferStatus::ConflictPending => WARNING,
    }
}

fn status_label(status: &TransferStatus, note: Option<&str>, error: Option<&str>) -> String {
    match status {
        TransferStatus::Queued => {
            if note == Some("等待连接") {
                "等待连接".to_string()
            } else {
                "等待中".to_string()
            }
        }
        TransferStatus::Preparing => "准备中…".to_string(),
        TransferStatus::ConflictPending => "等待确认冲突".to_string(),
        TransferStatus::Running => match note {
            Some(note) if note.starts_with("重试") => note.to_string(),
            _ => "进行中".to_string(),
        },
        TransferStatus::WaitingReconnect => "等待重连".to_string(),
        TransferStatus::Done => match note {
            Some("已跳过") => "已跳过".to_string(),
            Some(note) if note.starts_with("源文件已变化") || note.starts_with("已取消") => {
                note.to_string()
            }
            _ => "已完成".to_string(),
        },
        TransferStatus::Failed => match error {
            Some(message) => format!("失败：{message}"),
            None => "失败".to_string(),
        },
        TransferStatus::Canceled => "已取消".to_string(),
    }
}

fn progress_bar(percent: u8, color: u32) -> impl IntoElement {
    let fraction = (f32::from(percent) / 100.0).clamp(0., 1.);
    div()
        .flex_1()
        .min_w(px(36.))
        .h(px(6.))
        .rounded(px(3.))
        .bg(rgb(BORDER))
        .overflow_hidden()
        .child(
            div()
                .w(relative(fraction))
                .min_w(px(if percent > 0 { 2. } else { 0. }))
                .h_full()
                .rounded(px(3.))
                .bg(rgb(color)),
        )
}

fn action_button(
    id: ElementId,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut el = div()
        .id(id)
        .h(px(24.))
        .min_w(px(44.))
        .flex_shrink_0()
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .text_size(font_px(12.))
        .whitespace_nowrap()
        .child(label);
    if enabled {
        el = el
            .occlude()
            .cursor_pointer()
            .text_color(rgb(PRIMARY))
            .hover(|s| s.bg(rgb(PRIMARY_SOFT)))
            .active(|s| s.bg(rgb(0xD6E7FB)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(on_click);
    } else {
        el = el.text_color(rgb(TEXT_DISABLED));
    }
    el.into_any_element()
}

impl AppShell {
    /// Renders the transfer page body (inside the shared bottom drawer).
    pub(crate) fn render_transfer_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        if self.active.transfer_snapshot.tasks.is_empty() {
            return v_flex()
                .id("transfer-empty")
                .size_full()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(
                    render_icon(UiIcon::Transfer, IconSlot::Custom(26.))
                        .text_color(rgb(TEXT_DISABLED)),
                )
                .child(
                    div()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_MUTED))
                        .child("暂无传输任务"),
                )
                .into_any_element();
        }
        let header = h_flex()
            .id("transfer-header")
            .w_full()
            .h(px(TRANSFER_HEADER_HEIGHT))
            .flex_shrink_0()
            .px(px(16.))
            .gap(px(TRANSFER_COLUMN_GAP))
            .border_b_1()
            .border_color(rgb(BORDER))
            .text_size(font_px(12.))
            .text_color(rgb(TEXT_SECONDARY))
            .child(
                div()
                    .flex_grow(TRANSFER_NAME_GROW)
                    .flex_basis(px(0.))
                    .flex_shrink(1.)
                    .min_w(px(TRANSFER_NAME_MIN_W))
                    .child("名称"),
            )
            .child(
                div()
                    .flex_grow(TRANSFER_TARGET_GROW)
                    .flex_basis(px(0.))
                    .flex_shrink(1.)
                    .min_w(px(TRANSFER_TARGET_MIN_W))
                    .child("目标"),
            )
            .child(
                div()
                    .w(px(TRANSFER_PROGRESS_W))
                    .flex_shrink_0()
                    .child("进度"),
            )
            .child(div().w(px(TRANSFER_SPEED_W)).flex_shrink_0().child("速度"))
            .child(
                div()
                    .w(px(TRANSFER_ETA_W))
                    .flex_shrink_0()
                    .child("剩余时间"),
            )
            .child(
                div()
                    .w(px(transfer_status_width(current_scale())))
                    .flex_shrink_0()
                    .child("状态"),
            )
            .child(
                div()
                    .w(px(TRANSFER_ACTIONS_W))
                    .flex_shrink_0()
                    .text_right()
                    .child("操作"),
            );

        let rows = flatten_rows(
            &self.active.transfer_snapshot.tasks,
            &self.active.transfer_ui.expanded,
        );
        let count = rows.len();
        let scroll = self.active.transfer_ui.scroll.clone();
        let row_view = view.clone();
        let list = uniform_list("transfer-list", count, move |range, _window, cx| {
            let this = row_view.read(cx);
            let tasks = &this.active.transfer_snapshot.tasks;
            let expanded = &this.active.transfer_ui.expanded;
            let rows = flatten_rows(tasks, expanded);
            range
                .filter_map(|index| rows.get(index).copied())
                .filter_map(|row| {
                    let task = tasks.get(row.root_index)?;
                    Some(build_transfer_row(
                        row,
                        task,
                        &row_view,
                        expanded.contains(&task.id),
                    ))
                })
                .collect::<Vec<AnyElement>>()
        })
        .track_scroll(&scroll)
        .size_full();

        v_flex()
            .id("transfer-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .block_mouse_except_scroll()
            .child(header)
            .child(
                div()
                    .id("transfer-list-wrap")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pb(px(12.))
                    .child(list),
            )
            .into_any_element()
    }

    /// Conflict dialog (design 07) for the active tab's pending conflict.
    pub(crate) fn render_conflict_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = self.active.transfer_snapshot.pending_conflict.clone()?;
        let view = cx.entity();
        let offset = local_offset_secs();
        let apply_all = self.active.transfer_ui.conflict_apply_all;

        let mtime_text = |ts: Option<u64>| match ts {
            Some(ts) => format_local_minute(ts as i64, offset),
            None => "—".to_string(),
        };

        let mutate = |choice: ConflictChoice| {
            let view = view.clone();
            let root_id = prompt.root_id;
            let item_id = prompt.item_id;
            move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| {
                    this.active.transfer.resolve_conflict(
                        root_id,
                        item_id,
                        choice,
                        this.active.transfer_ui.conflict_apply_all,
                    );
                    this.active.transfer_ui.conflict_apply_all = false;
                    cx.notify();
                });
            }
        };
        let close_view = view.clone();
        let toggle_view = view.clone();
        let root_id = prompt.root_id;
        let item_id = prompt.item_id;

        let table_cell = |label: &'static str, value: String, muted: bool| {
            v_flex()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(font_px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(if muted { TEXT_SECONDARY } else { TEXT }))
                        .child(value),
                )
        };

        let mut card = v_flex()
            .id("conflict-dialog")
            .w(px(480.))
            .bg(rgb(WHITE))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(BORDER))
            .p(px(24.))
            .gap(px(16.))
            .occlude()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(font_px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("文件已存在"),
                    )
                    .child(
                        div()
                            .id("conflict-close")
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0xE8E8E8)))
                            .on_click(move |_, _window, cx| {
                                close_view.update(cx, |this, cx| {
                                    this.active.transfer.resolve_conflict(
                                        root_id,
                                        item_id,
                                        ConflictChoice::Cancel,
                                        false,
                                    );
                                    this.active.transfer_ui.conflict_apply_all = false;
                                    cx.notify();
                                });
                            })
                            .child(
                                render_icon(UiIcon::Close, IconSlot::Inline)
                                    .text_color(rgb(TEXT_SECONDARY)),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("目标位置已存在同名项目：{}", prompt.name)),
            )
            .child(
                v_flex()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(DIVIDER))
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(180.))
                                    .text_size(font_px(11.))
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("此文件"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(font_px(11.))
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("目标已有"),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .child(
                                v_flex()
                                    .w(px(180.))
                                    .gap(px(2.))
                                    .child(table_cell("名称", prompt.name.clone(), false))
                                    .child(table_cell(
                                        "大小",
                                        format_bytes(prompt.source_size),
                                        false,
                                    ))
                                    .child(table_cell(
                                        "修改时间",
                                        mtime_text(prompt.source_mtime),
                                        prompt.source_mtime.is_none(),
                                    )),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(2.))
                                    .child(table_cell("名称", prompt.name.clone(), false))
                                    .child(table_cell(
                                        "大小",
                                        format_bytes(prompt.target_size),
                                        false,
                                    ))
                                    .child(table_cell(
                                        "修改时间",
                                        mtime_text(prompt.target_mtime),
                                        prompt.target_mtime.is_none(),
                                    )),
                            ),
                    ),
            );
        if prompt.warning_type_mismatch || prompt.target_is_dir {
            card = card.child(
                div()
                    .rounded(px(4.))
                    .bg(rgb(WARNING_BG))
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(font_px(12.))
                    .text_color(rgb(WARNING))
                    .child("类型不同：用文件替换文件夹将递归删除目标文件夹"),
            );
        }
        let apply_view = view.clone();
        card = card
            .child(
                checkbox("conflict-apply-all", "对之后所有冲突应用此选择", apply_all).on_click(
                    move |_, _, cx| {
                        apply_view.update(cx, |this, cx| {
                            this.active.transfer_ui.conflict_apply_all =
                                !this.active.transfer_ui.conflict_apply_all;
                            cx.notify();
                        });
                    },
                ),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        btn("conflict-cancel", "取消", BtnKind::Secondary, 32., 16.)
                            .on_click(mutate(ConflictChoice::Cancel)),
                    )
                    .child(
                        btn("conflict-skip", "跳过", BtnKind::Secondary, 32., 16.)
                            .on_click(mutate(ConflictChoice::Skip)),
                    )
                    .child(
                        btn("conflict-rename", "重命名", BtnKind::Secondary, 32., 16.)
                            .on_click(mutate(ConflictChoice::Rename)),
                    )
                    .child(
                        btn("conflict-overwrite", "覆盖", BtnKind::Danger, 32., 16.)
                            .on_click(mutate(ConflictChoice::Overwrite)),
                    ),
            );
        // The checkbox is wired here to keep the borrow of `apply_all` simple.
        let _ = toggle_view;
        Some(
            modal_layer("conflict-modal", true)
                .child(card)
                .into_any_element(),
        )
    }

    /// Resolves the active conflict as "cancel" (Esc / backdrop close).
    pub(crate) fn cancel_active_conflict(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(prompt) = self.active.transfer_snapshot.pending_conflict.clone() else {
            return false;
        };
        self.active.transfer.resolve_conflict(
            prompt.root_id,
            prompt.item_id,
            ConflictChoice::Cancel,
            false,
        );
        self.active.transfer_ui.conflict_apply_all = false;
        cx.notify();
        true
    }

    /// Full-window highlight while external files are dragged over RFM.
    pub(crate) fn render_drop_overlay(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.active.transfer_ui.drop_hover {
            return None;
        }
        let target = match &self.active.ui.screen {
            Screen::Remote(_) => self.active.remote.path.clone(),
            Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => {
                "（未连接）".to_string()
            }
        };
        let connected = matches!(self.active.ui.screen, Screen::Remote(_));
        Some(
            div()
                .id("transfer-drop-overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0067C026))
                .child(
                    v_flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(24.))
                        .py(px(18.))
                        .rounded(px(8.))
                        .bg(rgb(WHITE))
                        .border_1()
                        .border_color(rgb(if connected { PRIMARY } else { DANGER }))
                        .child(
                            render_icon(
                                if connected {
                                    UiIcon::Up
                                } else {
                                    UiIcon::Warning
                                },
                                IconSlot::Custom(24.),
                            )
                            .text_color(rgb(if connected {
                                PRIMARY
                            } else {
                                DANGER
                            })),
                        )
                        .child(div().text_size(font_px(13.)).text_color(rgb(TEXT)).child(
                            if connected {
                                format!("释放以上传到 {target}")
                            } else {
                                "当前未连接，无法上传".to_string()
                            },
                        )),
                )
                .into_any_element(),
        )
    }

    /// Handles an external file drop: queues uploads into the active tab's
    /// current remote directory.
    pub(crate) fn handle_external_drop(
        &mut self,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active.transfer_ui.drop_hover = false;
        let paths: Vec<std::path::PathBuf> =
            paths.iter().filter(|path| path.exists()).cloned().collect();
        if paths.is_empty() {
            cx.notify();
            return;
        }
        if !matches!(self.active.ui.screen, Screen::Remote(_)) || self.active.ui.reconnect.is_some()
        {
            self.toasts.push(
                ToastKind::Warning,
                "当前未连接，无法上传".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        let remote_dir = self.active.remote.path.clone();
        let count = paths.len();
        self.active.transfer.enqueue_uploads(paths, remote_dir);
        let _ = self.log.record(
            LogLevel::Info,
            "transfer",
            &raw_event("transfer_drop", &[("items", &count.to_string())]),
        );
        self.open_drawer(DrawerPage::Transfer, window, cx);
    }

    /// "打开位置" action for a finished root task.
    pub(crate) fn transfer_open_location(
        &mut self,
        root_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .active
            .transfer_snapshot
            .tasks
            .iter()
            .find(|task| task.id == root_id)
            .cloned()
        else {
            return;
        };
        match task.direction {
            TransferDirection::Upload => {
                if matches!(self.active.ui.screen, Screen::Remote(_)) {
                    self.remote_navigate_to(&task.target_label, window, cx);
                } else {
                    self.toasts.push(
                        ToastKind::Warning,
                        "当前未连接，无法打开远程位置".to_string(),
                        Instant::now(),
                    );
                    cx.notify();
                }
            }
            TransferDirection::Download => {
                let path = std::path::PathBuf::from(&task.target_label);
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = &path;
                }
            }
        }
    }
}

use crate::logging::LogLevel;
use crate::logging::raw_event;

fn build_transfer_row(
    row: TransferRow,
    task: &TransferTask,
    view: &Entity<AppShell>,
    expanded: bool,
) -> AnyElement {
    match row.item_index {
        None => build_root_row(task, view, expanded),
        Some(item_index) => match task.items.get(item_index) {
            Some(item) => build_item_row(task, item_index, item, view),
            None => div().into_any_element(),
        },
    }
}

fn action_cell(buttons: Vec<AnyElement>) -> AnyElement {
    let mut cell = h_flex()
        .w(px(TRANSFER_ACTIONS_W))
        .flex_shrink_0()
        .gap(px(2.))
        .justify_end()
        .items_center();
    for button in buttons {
        cell = cell.child(button);
    }
    cell.into_any_element()
}

fn build_root_row(task: &TransferTask, view: &Entity<AppShell>, expanded: bool) -> AnyElement {
    let root_id = task.id;
    let status = task.status.clone();
    let color = status_color(&status);
    let direction_icon = match task.direction {
        TransferDirection::Upload => UiIcon::Upload,
        TransferDirection::Download => UiIcon::Download,
    };
    let mut name_cell = h_flex()
        .flex_grow(TRANSFER_NAME_GROW)
        .flex_basis(px(0.))
        .flex_shrink(1.)
        .min_w(px(TRANSFER_NAME_MIN_W))
        .gap(px(7.))
        .items_center();
    if task.is_folder {
        let view_toggle = view.clone();
        name_cell = name_cell.child(
            div()
                .id(("transfer-expand", root_id))
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xE8F1FA)))
                .on_click(move |_, _, cx| {
                    view_toggle.update(cx, |this, cx| {
                        this.active.transfer_ui.toggle_expanded(root_id);
                        cx.notify();
                    });
                })
                .child(
                    render_icon(
                        if expanded {
                            UiIcon::ChevronDown
                        } else {
                            UiIcon::ChevronRight
                        },
                        IconSlot::Custom(12.),
                    )
                    .text_color(rgb(TEXT_SECONDARY)),
                ),
        );
    } else {
        name_cell = name_cell.child(div().w(px(16.)).flex_shrink_0());
    }
    name_cell = name_cell
        .child(
            div()
                .w(px(22.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(render_icon(direction_icon, IconSlot::Toolbar).text_color(rgb(PRIMARY))),
        )
        .child(
            v_flex()
                .min_w_0()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .truncate()
                        .child(task.name.clone()),
                )
                .child(
                    div()
                        .text_size(font_px(11.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .truncate()
                        .child(root_subline(task)),
                ),
        );

    let percent = task.percent();
    let mut progress_cell = h_flex()
        .w(px(TRANSFER_PROGRESS_W))
        .flex_shrink_0()
        .gap(px(8.))
        .items_center();
    if matches!(status, TransferStatus::Queued | TransferStatus::Preparing) {
        progress_cell = progress_cell.child(
            div()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_DISABLED))
                .child(if status == TransferStatus::Preparing {
                    "准备中…"
                } else {
                    "—"
                }),
        );
    } else {
        progress_cell = progress_cell.child(progress_bar(percent, color)).child(
            div()
                .flex_shrink_0()
                .min_w(px(34.))
                .text_right()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .child(format!("{percent}%")),
        );
    }

    let speed_text = if status == TransferStatus::Running {
        format_speed(task.speed_bps)
    } else {
        "—".to_string()
    };
    let eta_text = if status == TransferStatus::Running {
        format_eta(task.eta_secs)
    } else {
        "—".to_string()
    };
    let error_text = task.error.as_ref().map(|error| error.user_message());
    let state_text = status_label(&status, task.note.as_deref(), error_text.as_deref());
    let status_tooltip = state_text.clone();

    // Actions.
    let mut actions: Vec<AnyElement> = Vec::new();
    let skipped = task.note.as_deref() == Some("已跳过");
    match status {
        TransferStatus::Done if !skipped => {
            let view_open = view.clone();
            actions.push(action_button(
                format!("transfer-open-{root_id}-0").into(),
                "打开位置",
                true,
                move |_, window, cx| {
                    view_open.update(cx, |this, cx| {
                        this.transfer_open_location(root_id, window, cx);
                    });
                },
            ));
            let view_remove = view.clone();
            actions.push(action_button(
                format!("transfer-remove-{root_id}-0").into(),
                "移除",
                true,
                move |_, _, cx| {
                    view_remove.update(cx, |this, cx| {
                        this.active.transfer.remove_root(root_id);
                        cx.notify();
                    });
                },
            ));
        }
        TransferStatus::Failed => {
            let view_retry = view.clone();
            actions.push(action_button(
                format!("transfer-retry-{root_id}-0").into(),
                "重试",
                true,
                move |_, _, cx| {
                    view_retry.update(cx, |this, cx| {
                        this.active.transfer.retry_root(root_id);
                        cx.notify();
                    });
                },
            ));
            let view_remove = view.clone();
            actions.push(action_button(
                format!("transfer-remove-{root_id}-0").into(),
                "移除",
                true,
                move |_, _, cx| {
                    view_remove.update(cx, |this, cx| {
                        this.active.transfer.remove_root(root_id);
                        cx.notify();
                    });
                },
            ));
        }
        TransferStatus::Canceled | TransferStatus::Done => {
            let view_remove = view.clone();
            actions.push(action_button(
                format!("transfer-remove-{root_id}-0").into(),
                "移除",
                true,
                move |_, _, cx| {
                    view_remove.update(cx, |this, cx| {
                        this.active.transfer.remove_root(root_id);
                        cx.notify();
                    });
                },
            ));
        }
        _ => {
            if matches!(status, TransferStatus::Queued) {
                // Queued tasks also support direct cancellation.
            }
            let view_cancel = view.clone();
            actions.push(action_button(
                format!("transfer-cancel-{root_id}-0").into(),
                "取消",
                !matches!(status, TransferStatus::ConflictPending),
                move |_, _, cx| {
                    view_cancel.update(cx, |this, cx| {
                        this.active.transfer.cancel_root(root_id);
                        cx.notify();
                    });
                },
            ));
        }
    }

    h_flex()
        .id(("transfer-root-row", root_id))
        .w_full()
        .h(px(TRANSFER_ROOT_ROW_HEIGHT))
        .px(px(16.))
        .gap(px(TRANSFER_COLUMN_GAP))
        .items_center()
        .border_b_1()
        .border_color(rgb(TRANSFER_ROW_BORDER))
        .hover(|s| s.bg(rgb(SECONDARY_BG)))
        .block_mouse_except_scroll()
        .child(name_cell)
        .child(
            div()
                .flex_grow(TRANSFER_TARGET_GROW)
                .flex_basis(px(0.))
                .flex_shrink(1.)
                .min_w(px(TRANSFER_TARGET_MIN_W))
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .truncate()
                .child(task.target_label.clone()),
        )
        .child(progress_cell)
        .child(
            div()
                .w(px(TRANSFER_SPEED_W))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(if status == TransferStatus::Running {
                    TEXT
                } else {
                    TEXT_DISABLED
                }))
                .whitespace_nowrap()
                .child(speed_text),
        )
        .child(
            div()
                .w(px(TRANSFER_ETA_W))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(if status == TransferStatus::Running {
                    TEXT_SECONDARY
                } else {
                    TEXT_DISABLED
                }))
                .whitespace_nowrap()
                .child(eta_text),
        )
        .child(
            div()
                .id(("transfer-status", root_id))
                .w(px(transfer_status_width(current_scale())))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .truncate()
                .tooltip(move |window, cx| Tooltip::new(status_tooltip.clone()).build(window, cx))
                .child(state_text),
        )
        .child(action_cell(actions))
        .into_any_element()
}

fn root_subline(task: &TransferTask) -> String {
    if task.is_folder {
        if task.status == TransferStatus::Preparing && task.items.is_empty() {
            return format!("已发现 {} 项 · {}", task.scan_items, task.display_size());
        }
        let mut text = format!(
            "{} / {} · {} 项",
            task.display_transferred(),
            task.display_size(),
            task.items.len()
        );
        if let Some(current) = task.current_name.as_deref() {
            text.push_str(&format!(" · {current}"));
        }
        if task.skipped > 0 {
            text.push_str(&format!(" · 已跳过 {} 项", task.skipped));
        }
        text
    } else if task.skipped > 0 {
        format!("{} · 已跳过 {} 项", task.display_size(), task.skipped)
    } else {
        format!("{} · {}", task.display_size(), task.source_label)
    }
}

fn build_item_row(
    task: &TransferTask,
    item_index: usize,
    item: &crate::transfer::TransferItem,
    view: &Entity<AppShell>,
) -> AnyElement {
    let root_id = task.id;
    let item_id = item.id;
    let status = item.status.clone();
    let color = status_color(&status);
    let error_text = item.error.as_ref().map(|error| error.user_message());
    let state_text = status_label(&status, item.note.as_deref(), error_text.as_deref());
    let status_tooltip = state_text.clone();
    let percent = item.percent();
    let speed_text = if status == TransferStatus::Running {
        format_speed(item.speed_bps)
    } else {
        "—".to_string()
    };
    let eta_text = if status == TransferStatus::Running {
        format_eta(crate::transfer::model::eta_secs(
            item.size.saturating_sub(item.transferred),
            item.speed_bps,
        ))
    } else {
        "—".to_string()
    };

    let mut actions: Vec<AnyElement> = Vec::new();
    let skipped = item.note.as_deref() == Some("已跳过");
    match status {
        TransferStatus::Failed => {
            let view_retry = view.clone();
            actions.push(action_button(
                format!("transfer-item-retry-{root_id}-{item_id}").into(),
                "重试",
                true,
                move |_, _, cx| {
                    view_retry.update(cx, |this, cx| {
                        this.active.transfer.retry_item(root_id, item_id);
                        cx.notify();
                    });
                },
            ));
        }
        TransferStatus::Done | TransferStatus::Canceled => {
            let _ = skipped;
        }
        _ => {
            let view_cancel = view.clone();
            actions.push(action_button(
                format!("transfer-item-cancel-{root_id}-{item_id}").into(),
                "取消",
                true,
                move |_, _, cx| {
                    view_cancel.update(cx, |this, cx| {
                        this.active.transfer.cancel_item(root_id, item_id);
                        cx.notify();
                    });
                },
            ));
        }
    }

    let _ = item_index;
    h_flex()
        .id(("transfer-item-row", item_id))
        .w_full()
        .h(px(TRANSFER_ROOT_ROW_HEIGHT))
        .px(px(16.))
        .gap(px(TRANSFER_COLUMN_GAP))
        .items_center()
        .border_b_1()
        .border_color(rgb(TRANSFER_ROW_BORDER))
        .bg(rgb(SECONDARY_BG))
        .hover(|s| s.bg(rgb(0xEFF6FD)))
        .block_mouse_except_scroll()
        .child(
            h_flex()
                .flex_grow(TRANSFER_NAME_GROW)
                .flex_basis(px(0.))
                .flex_shrink(1.)
                .min_w(px(TRANSFER_NAME_MIN_W))
                .pl(px(TRANSFER_ITEM_INDENT))
                .gap(px(7.))
                .items_center()
                .child(
                    v_flex()
                        .min_w_0()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(font_px(12.))
                                .text_color(rgb(TEXT))
                                .whitespace_nowrap()
                                .truncate()
                                .child(item.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(font_px(11.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!(
                                    "{} / {}",
                                    format_bytes(item.transferred),
                                    format_bytes(item.size)
                                )),
                        ),
                ),
        )
        .child(
            div()
                .flex_grow(TRANSFER_TARGET_GROW)
                .flex_basis(px(0.))
                .flex_shrink(1.)
                .min_w(px(TRANSFER_TARGET_MIN_W))
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .truncate()
                .child(item.target_label.clone()),
        )
        .child(
            h_flex()
                .w(px(TRANSFER_PROGRESS_W))
                .flex_shrink_0()
                .gap(px(8.))
                .items_center()
                .child(progress_bar(percent, color))
                .child(
                    div()
                        .flex_shrink_0()
                        .min_w(px(34.))
                        .text_right()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(format!("{percent}%")),
                ),
        )
        .child(
            div()
                .w(px(TRANSFER_SPEED_W))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(if status == TransferStatus::Running {
                    TEXT
                } else {
                    TEXT_DISABLED
                }))
                .whitespace_nowrap()
                .child(speed_text),
        )
        .child(
            div()
                .w(px(TRANSFER_ETA_W))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(if status == TransferStatus::Running {
                    TEXT_SECONDARY
                } else {
                    TEXT_DISABLED
                }))
                .whitespace_nowrap()
                .child(eta_text),
        )
        .child(
            div()
                .id(("transfer-item-status", item_id))
                .w(px(transfer_status_width(current_scale())))
                .flex_shrink_0()
                .text_size(font_px(12.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .truncate()
                .tooltip(move |window, cx| Tooltip::new(status_tooltip.clone()).build(window, cx))
                .child(state_text),
        )
        .child(action_cell(actions))
        .into_any_element()
}

/// Deterministic demo tasks for `--automation-scenario transfer-panel`.
pub(crate) fn demo_transfer_snapshot() -> crate::transfer::TransferSnapshot {
    use crate::transfer::model::{TransferItem, TransferSnapshot, TransferTask};
    use crate::transfer::{TransferError, TransferErrorKind, TransferStage};
    let folder = TransferTask {
        id: 1,
        direction: TransferDirection::Upload,
        name: "release-2026".to_string(),
        is_folder: true,
        source_label: r"D:\builds\release-2026".to_string(),
        target_label: "/home/user/builds".to_string(),
        status: TransferStatus::Running,
        total_bytes: 105_906_176,
        transferred_bytes: 19_083_264,
        speed_bps: 12_500_000.0,
        eta_secs: Some(7),
        items: vec![
            TransferItem {
                id: 11,
                name: "app.exe".to_string(),
                size: 52_428_800,
                transferred: 19_083_264,
                status: TransferStatus::Running,
                speed_bps: 12_500_000.0,
                error: None,
                note: None,
                target_label: "/home/user/builds/release-2026".to_string(),
            },
            TransferItem {
                id: 12,
                name: "docs/manual.pdf".to_string(),
                size: 53_477_376,
                transferred: 0,
                status: TransferStatus::Queued,
                speed_bps: 0.0,
                error: None,
                note: None,
                target_label: "/home/user/builds/release-2026/docs".to_string(),
            },
        ],
        skipped: 0,
        failed_items: 0,
        finished_items: 0,
        scan_items: 0,
        error: None,
        note: None,
        current_name: Some("app.exe".to_string()),
    };
    let done = TransferTask {
        id: 2,
        direction: TransferDirection::Download,
        name: "report.pdf".to_string(),
        is_folder: false,
        source_label: "/home/user/report.pdf".to_string(),
        target_label: r"C:\Users\demo\Downloads".to_string(),
        status: TransferStatus::Done,
        total_bytes: 2_400_000,
        transferred_bytes: 2_400_000,
        speed_bps: 0.0,
        eta_secs: None,
        items: vec![TransferItem {
            id: 21,
            name: "report.pdf".to_string(),
            size: 2_400_000,
            transferred: 2_400_000,
            status: TransferStatus::Done,
            speed_bps: 0.0,
            error: None,
            note: None,
            target_label: r"C:\Users\demo\Downloads".to_string(),
        }],
        skipped: 0,
        failed_items: 0,
        finished_items: 1,
        scan_items: 0,
        error: None,
        note: None,
        current_name: None,
    };
    let failed = TransferTask {
        id: 3,
        direction: TransferDirection::Upload,
        name: "notes.txt".to_string(),
        is_folder: false,
        source_label: r"D:\notes.txt".to_string(),
        target_label: "/home/user".to_string(),
        status: TransferStatus::Failed,
        total_bytes: 12_000,
        transferred_bytes: 4_096,
        speed_bps: 0.0,
        eta_secs: None,
        items: vec![TransferItem {
            id: 31,
            name: "notes.txt".to_string(),
            size: 12_000,
            transferred: 4_096,
            status: TransferStatus::Failed,
            speed_bps: 0.0,
            error: Some(TransferError::new(
                TransferErrorKind::PermissionDenied,
                TransferStage::Write,
            )),
            note: None,
            target_label: "/home/user".to_string(),
        }],
        skipped: 0,
        failed_items: 1,
        finished_items: 0,
        scan_items: 0,
        error: Some(TransferError::new(
            TransferErrorKind::PermissionDenied,
            TransferStage::Write,
        )),
        note: None,
        current_name: None,
    };
    let waiting = TransferTask {
        id: 4,
        direction: TransferDirection::Download,
        name: "logs".to_string(),
        is_folder: true,
        source_label: "/var/log".to_string(),
        target_label: r"C:\Users\demo\Downloads".to_string(),
        status: TransferStatus::WaitingReconnect,
        total_bytes: 40_960_000,
        transferred_bytes: 14_336_000,
        speed_bps: 0.0,
        eta_secs: None,
        items: Vec::new(),
        skipped: 1,
        failed_items: 0,
        finished_items: 0,
        scan_items: 0,
        error: None,
        note: None,
        current_name: None,
    };
    TransferSnapshot {
        tasks: vec![folder, done, failed, waiting],
        pending_conflict: None,
        channel_ready: true,
    }
}

/// Deterministic demo state for `--automation-scenario transfer-conflict`.
pub(crate) fn demo_conflict_snapshot() -> crate::transfer::TransferSnapshot {
    use crate::transfer::model::{ConflictPrompt, TransferSnapshot, TransferTask};
    let task = TransferTask {
        id: 1,
        direction: TransferDirection::Upload,
        name: "report.pdf".to_string(),
        is_folder: false,
        source_label: r"D:\report.pdf".to_string(),
        target_label: "/home/user".to_string(),
        status: TransferStatus::ConflictPending,
        total_bytes: 2_400_000,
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
    };
    TransferSnapshot {
        tasks: vec![task],
        pending_conflict: Some(ConflictPrompt {
            root_id: 1,
            item_id: 11,
            name: "report.pdf".to_string(),
            source_size: 2_400_000,
            source_mtime: Some(1_767_225_600),
            target_size: 1_950_000,
            target_mtime: Some(1_766_966_400),
            source_is_dir: false,
            target_is_dir: false,
            warning_type_mismatch: false,
        }),
        channel_ready: true,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TRANSFER_ACTIONS_W, TRANSFER_COLUMN_GAP, TRANSFER_ETA_W, TRANSFER_NAME_MIN_W,
        TRANSFER_PROGRESS_W, TRANSFER_ROOT_ROW_HEIGHT, TRANSFER_SPEED_W, TRANSFER_STATUS_W,
        TRANSFER_TARGET_MIN_W, flatten_rows, summarize_transfer_status, transfer_status_width,
        transfer_summary,
    };
    use crate::transfer::model::{TransferItem, TransferTask};
    use crate::transfer::{TransferDirection, TransferStatus};
    use std::collections::HashSet;

    fn task(id: u64, direction: TransferDirection, status: TransferStatus) -> TransferTask {
        TransferTask {
            id,
            direction,
            name: format!("task-{id}"),
            is_folder: false,
            source_label: String::new(),
            target_label: "/home/user".to_string(),
            status,
            total_bytes: 100,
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
    fn summary_covers_running_waiting_failed_and_done() {
        assert!(transfer_summary(&[]).is_none());
        let mut running = task(1, TransferDirection::Upload, TransferStatus::Running);
        running.transferred_bytes = 25;
        let done = task(2, TransferDirection::Download, TransferStatus::Done);
        let summary = transfer_summary(&[running.clone(), done.clone()]).unwrap();
        assert_eq!(summary, ("↑1 ↓0 进行中 25%".to_string(), false));

        let mut waiting = running.clone();
        waiting.status = TransferStatus::WaitingReconnect;
        let summary = transfer_summary(&[waiting]).unwrap();
        assert_eq!(summary, ("↑1 ↓0 等待重连 25%".to_string(), false));

        let failed = task(3, TransferDirection::Upload, TransferStatus::Failed);
        assert_eq!(
            transfer_summary(&[failed, done.clone()]).unwrap(),
            ("1 个失败".to_string(), true)
        );
        assert_eq!(
            transfer_summary(&[done]).unwrap(),
            ("1 个已完成".to_string(), false)
        );
        let conflict = task(
            4,
            TransferDirection::Upload,
            TransferStatus::ConflictPending,
        );
        assert_eq!(
            transfer_summary(&[conflict]).unwrap(),
            ("等待确认冲突".to_string(), false)
        );
    }

    #[test]
    fn status_summary_stats_merge_fields_in_one_pass() {
        let empty = summarize_transfer_status(&[]);
        assert!(!empty.has_active);
        assert_eq!(empty.unfinished, 0);
        assert_eq!(empty.speed_bps, 0.0);
        assert!(empty.summary.is_none());

        let mut preparing = task(1, TransferDirection::Upload, TransferStatus::Preparing);
        preparing.transferred_bytes = 50;
        preparing.speed_bps = 500.0;
        let mut running = task(2, TransferDirection::Download, TransferStatus::Running);
        running.transferred_bytes = 25;
        running.speed_bps = 1200.0;
        let mut waiting = task(
            3,
            TransferDirection::Upload,
            TransferStatus::WaitingReconnect,
        );
        waiting.transferred_bytes = 10;
        waiting.speed_bps = 700.0;
        let done = task(4, TransferDirection::Download, TransferStatus::Done);
        let stats = summarize_transfer_status(&[preparing, running, waiting, done]);
        assert!(stats.has_active);
        assert_eq!(stats.unfinished, 3);
        assert_eq!(stats.speed_bps, 1200.0);
        assert_eq!(stats.summary, Some(("↑2 ↓1 进行中 28%".to_string(), false)));
    }

    #[test]
    fn status_summary_stats_preserve_priority_and_boundaries() {
        // Conflict only outranks queued/failed/done, but an active task still
        // outranks conflict handling.
        let conflict = task(
            10,
            TransferDirection::Upload,
            TransferStatus::ConflictPending,
        );
        let mut queued = task(11, TransferDirection::Download, TransferStatus::Queued);
        queued.speed_bps = 800.0;
        let failed = task(12, TransferDirection::Upload, TransferStatus::Failed);
        let done = task(13, TransferDirection::Download, TransferStatus::Done);
        let stats = summarize_transfer_status(&[conflict, queued, failed, done]);
        assert!(stats.has_active);
        assert_eq!(stats.unfinished, 2);
        assert_eq!(stats.speed_bps, 0.0);
        assert_eq!(stats.summary, Some(("等待确认冲突".to_string(), false)));

        let conflict = task(
            14,
            TransferDirection::Upload,
            TransferStatus::ConflictPending,
        );
        let mut running = task(15, TransferDirection::Upload, TransferStatus::Running);
        running.transferred_bytes = 150;
        let stats = summarize_transfer_status(&[conflict, running]);
        assert!(stats.has_active);
        assert_eq!(stats.unfinished, 2);
        assert_eq!(
            stats.summary,
            Some(("↑1 ↓0 进行中 100%".to_string(), false))
        );

        let mut waiting = task(
            16,
            TransferDirection::Download,
            TransferStatus::WaitingReconnect,
        );
        waiting.transferred_bytes = 100;
        let stats = summarize_transfer_status(&[waiting]);
        assert!(stats.has_active);
        assert_eq!(stats.unfinished, 1);
        assert_eq!(
            stats.summary,
            Some(("↑0 ↓1 等待重连 100%".to_string(), false))
        );

        let mut preparing = task(17, TransferDirection::Upload, TransferStatus::Preparing);
        preparing.total_bytes = 0;
        let stats = summarize_transfer_status(&[preparing]);
        assert_eq!(stats.summary, Some(("↑1 ↓0 进行中 0%".to_string(), false)));

        // Failed/canceled are finished for the badge, while failure keeps
        // danger priority over queued/finished summaries.
        let failed = task(18, TransferDirection::Upload, TransferStatus::Failed);
        let canceled = task(19, TransferDirection::Download, TransferStatus::Canceled);
        let stats = summarize_transfer_status(&[failed, canceled]);
        assert!(!stats.has_active);
        assert_eq!(stats.unfinished, 0);
        assert_eq!(stats.speed_bps, 0.0);
        assert_eq!(stats.summary, Some(("1 个失败".to_string(), true)));

        let queued = task(20, TransferDirection::Upload, TransferStatus::Queued);
        let done = task(21, TransferDirection::Download, TransferStatus::Done);
        let stats = summarize_transfer_status(&[queued, done]);
        assert!(stats.has_active);
        assert_eq!(stats.unfinished, 1);
        assert_eq!(stats.summary, Some(("等待连接".to_string(), false)));

        let done = task(22, TransferDirection::Upload, TransferStatus::Done);
        let canceled = task(23, TransferDirection::Download, TransferStatus::Canceled);
        let stats = summarize_transfer_status(&[done, canceled]);
        assert!(!stats.has_active);
        assert_eq!(stats.unfinished, 0);
        assert_eq!(stats.summary, Some(("2 个已完成".to_string(), false)));
    }

    #[test]
    fn transfer_columns_fit_the_minimum_window_and_action_slots() {
        let row_padding = 32.0;
        let drawer_insets = 20.0;
        let gaps = TRANSFER_COLUMN_GAP * 6.0;
        let minimum_width = |status_width: f32| {
            TRANSFER_NAME_MIN_W
                + TRANSFER_TARGET_MIN_W
                + TRANSFER_PROGRESS_W
                + TRANSFER_SPEED_W
                + TRANSFER_ETA_W
                + status_width
                + TRANSFER_ACTIONS_W
                + gaps
                + row_padding
                + drawer_insets
        };
        assert_eq!(transfer_status_width(1.0), TRANSFER_STATUS_W);
        assert!(minimum_width(TRANSFER_STATUS_W) <= crate::ui::style::palette::MIN_WINDOW_WIDTH);

        let max_scale = 16.0 / 13.0;
        let max_status_width = transfer_status_width(max_scale);
        assert!(
            max_status_width >= 7.0 * 12.0 * max_scale,
            "failure label must fit the status column at font level 5"
        );
        assert!(minimum_width(max_status_width) <= crate::ui::style::palette::MIN_WINDOW_WIDTH);
        // The status column grows without touching the action column.
        const {
            assert!(44.0 * 2.0 + 2.0 <= TRANSFER_ACTIONS_W);
        }
    }

    #[test]
    fn flatten_rows_expands_only_expanded_folders() {
        let mut root = task(1, TransferDirection::Download, TransferStatus::Running);
        root.is_folder = true;
        root.items.push(TransferItem {
            id: 10,
            name: "a.txt".to_string(),
            size: 10,
            transferred: 0,
            status: TransferStatus::Queued,
            speed_bps: 0.0,
            error: None,
            note: None,
            target_label: String::new(),
        });
        let tasks = vec![root];
        assert_eq!(flatten_rows(&tasks, &HashSet::new()).len(), 1);
        let mut expanded = HashSet::new();
        expanded.insert(1);
        let rows = flatten_rows(&tasks, &expanded);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].item_index, Some(0));
        let _ = TRANSFER_ROOT_ROW_HEIGHT;
    }
}
