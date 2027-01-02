//! Software-update notice and detail prompt: a non-focus-stealing bottom-right
//! card and a centred update dialog with release-note summary, progress,
//! retry, skip and install actions.

use std::sync::atomic::Ordering;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use self::actions::{
    PromptAction, PromptActionSpec, PromptTarget, activation_key_allowed, available_action,
    cycle_index, prompt_actions, prompt_targets, safe_target_index, target_is_available,
};
use crate::app::AppShell;
use crate::transfer::format_bytes;
use crate::ui::activity::drawer::{DRAWER_BOTTOM_GAP, DRAWER_HEADER_HEIGHT};
use crate::ui::components::{
    BtnKind, badge, btn, btn_disabled, icon_btn, modal_card, modal_layer, spinner,
};
use crate::ui::icons::{IconSlot, UiIcon, app_logo, icon as render_icon};
use crate::ui::settings::whats_new::{UpdateNotesSummary, render_markdown, summarize_update_notes};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;
use crate::update::{InstallMode, UpdateManifest, UpdateState};

mod actions;

/// Width of the bottom-right light update notice (design ~346 px).
const UPDATE_NOTICE_WIDTH: f32 = 346.0;
/// Width of the centred update detail dialog (design ~454 px).
const UPDATE_DIALOG_WIDTH: f32 = 454.0;
/// Maximum summary bullets shown per release-note category before expanding.
const SUMMARY_LIMIT: usize = 2;
/// Fixed right margin for the bottom-right notice.
const CORNER_MARGIN: f32 = 24.0;
/// Gap between the notice and the status bar/drawer.
const CORNER_GAP: f32 = 12.0;

/// Per-window update prompt UI state: the semantic keyboard cursor over the
/// shared action/notes-toggle model and the bounded release-note summary.
#[derive(Default)]
pub(crate) struct UpdatePromptUi {
    focused: Option<PromptTarget>,
    last_targets: Vec<PromptTarget>,
    notes_cache: Option<NotesSummaryCache>,
}

struct NotesSummaryCache {
    key: (usize, u64),
    summary: UpdateNotesSummary,
}

fn notes_fingerprint(notes: &str) -> (usize, u64) {
    let hash = notes.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    (notes.len(), hash)
}

impl UpdatePromptUi {
    fn sync_controls(
        &mut self,
        actions: &[PromptActionSpec],
        notes_toggle: bool,
        focus_pending: bool,
    ) {
        let targets = prompt_targets(actions, notes_toggle);
        let changed = self.last_targets != targets;
        if changed {
            self.last_targets = targets;
        }
        let still_valid = self
            .focused
            .is_some_and(|target| self.last_targets.contains(&target));
        if focus_pending || changed || !still_valid {
            let index = safe_target_index(actions, &self.last_targets);
            self.focused = self.last_targets.get(index).copied();
        }
    }

    fn focus_target(&mut self, target: PromptTarget) {
        if self.last_targets.contains(&target) {
            self.focused = Some(target);
        }
    }

    fn cycle_focus(&mut self, actions: &[PromptActionSpec], forward: bool) {
        let len = self.last_targets.len();
        if len == 0 {
            self.focused = None;
            return;
        }
        let Some(current) = self
            .focused
            .and_then(|target| self.last_targets.iter().position(|item| *item == target))
        else {
            let index = safe_target_index(actions, &self.last_targets);
            self.focused = self.last_targets.get(index).copied();
            return;
        };
        let next = cycle_index(current, len, forward);
        self.focused = self.last_targets.get(next).copied();
    }

    fn focused_target(&self) -> Option<PromptTarget> {
        self.focused
    }

    fn notes_summary(&mut self, notes: &str) -> &UpdateNotesSummary {
        let key = notes_fingerprint(notes);
        if self
            .notes_cache
            .as_ref()
            .is_none_or(|cache| cache.key != key)
        {
            self.notes_cache = Some(NotesSummaryCache {
                key,
                summary: summarize_update_notes(notes, SUMMARY_LIMIT),
            });
        }
        &self
            .notes_cache
            .as_ref()
            .expect("notes summary cache was just populated")
            .summary
    }
}

struct DialogCopy {
    title: String,
    subtitle: String,
    close_tooltip: &'static str,
}

fn state_manifest(state: &UpdateState) -> Option<&UpdateManifest> {
    match state {
        UpdateState::Available(manifest)
        | UpdateState::Downloading { manifest, .. }
        | UpdateState::Verifying(manifest)
        | UpdateState::Ready { manifest, .. } => Some(manifest),
        UpdateState::Error {
            manifest: Some(manifest),
            ..
        } => Some(manifest),
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Error { manifest: None, .. } => None,
    }
}

/// Trimmed release notes for states that render the notes section (including
/// an empty string, which keeps the "no notes" placeholder).
fn notes_text_for_state(state: &UpdateState) -> Option<&str> {
    let manifest = match state {
        UpdateState::Available(manifest)
        | UpdateState::Ready { manifest, .. }
        | UpdateState::Error {
            manifest: Some(manifest),
            ..
        } => manifest,
        _ => return None,
    };
    Some(manifest.notes.trim())
}

fn notes_available_for_state(state: &UpdateState) -> bool {
    notes_text_for_state(state).is_some_and(|notes| !notes.is_empty())
}

fn dialog_copy(state: &UpdateState, portable: bool) -> DialogCopy {
    let current = env!("CARGO_PKG_VERSION");
    let title = match state {
        UpdateState::Idle => "检查更新".to_string(),
        UpdateState::Checking => "正在检查更新".to_string(),
        UpdateState::UpToDate => "已是最新版本".to_string(),
        UpdateState::Available(manifest)
        | UpdateState::Downloading { manifest, .. }
        | UpdateState::Verifying(manifest)
        | UpdateState::Ready { manifest, .. } => format!("发现新版本 v{}", manifest.version),
        UpdateState::Error {
            manifest: Some(manifest),
            ..
        } => format!("发现新版本 v{}", manifest.version),
        UpdateState::Error { manifest: None, .. } => "更新失败".to_string(),
    };
    let subtitle = match state_manifest(state) {
        Some(manifest) => {
            let (label, size) = if portable {
                ("绿色版", manifest.assets.portable.size)
            } else {
                ("安装包", manifest.assets.installer.size)
            };
            format!("当前版本 v{current} · {label} {}", format_bytes(size))
        }
        None => format!("当前版本 v{current}"),
    };
    DialogCopy {
        title,
        subtitle,
        close_tooltip: if matches!(state, UpdateState::Available(_)) {
            "明天提醒"
        } else {
            "关闭"
        },
    }
}

fn prompt_helper(state: &UpdateState, portable: bool) -> Option<&'static str> {
    match state {
        UpdateState::Available(_) if portable => Some("将前往发布页下载，不影响当前工作。"),
        UpdateState::Available(_) => Some("下载在后台进行，不影响当前工作。"),
        UpdateState::Downloading { .. } => Some("下载在后台继续，关闭此窗口不会中断下载。"),
        UpdateState::Verifying(_) => Some("校验完成后即可安装，期间可继续工作。"),
        _ => None,
    }
}

/// Bottom offset for the notice above the status bar or open drawer. Toasts
/// are already excluded by `update_notice_allowed`, so no stacking is needed.
fn notice_bottom_offset(drawer_open: bool, drawer_height: f32) -> f32 {
    let base = if drawer_open {
        STATUS_BAR_HEIGHT + DRAWER_BOTTOM_GAP + DRAWER_HEADER_HEIGHT + drawer_height
    } else {
        STATUS_BAR_HEIGHT
    };
    base + CORNER_GAP
}

fn update_body_max_height(viewport_height: f32) -> f32 {
    (viewport_height - 260.0).clamp(140.0, 320.0)
}

fn status_line(icon: impl IntoElement, text: impl Into<SharedString>) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .gap(px(9.))
        .child(icon)
        .child(
            div()
                .text_size(font_px(13.))
                .line_height(font_px(20.))
                .text_color(rgb(TEXT))
                .child(text.into()),
        )
        .into_any_element()
}

fn prompt_focus_frame(active: bool) -> Div {
    div()
        .p(px(2.))
        .rounded(px(10.))
        .border_1()
        .border_color(if active {
            rgb(PRIMARY)
        } else {
            rgba(0x00000000)
        })
}

fn prompt_action_button(
    view: &Entity<AppShell>,
    spec: PromptActionSpec,
    active: bool,
) -> AnyElement {
    let view_click = view.clone();
    let action = spec.action;
    let button = btn(spec.id, spec.label, spec.kind, 34., 14.)
        .min_w(px(84.))
        .on_click(move |_, _window, cx| {
            view_click.update(cx, |this, cx| {
                this.activate_update_prompt_target(PromptTarget::Action(action), cx);
            });
        });
    prompt_focus_frame(active).child(button).into_any_element()
}

fn update_status_block(state: &UpdateState, portable: bool) -> Option<AnyElement> {
    match state {
        UpdateState::Available(_) => None,
        UpdateState::Idle => Some(status_line(
            render_icon(UiIcon::Info, IconSlot::Navigation).text_color(rgb(PRIMARY)),
            "点击下方「检查更新」获取 GitHub Releases 上的最新版本。",
        )),
        UpdateState::Checking => Some(status_line(
            spinner("update-prompt-spinner-check", 16., rgb(PRIMARY)),
            "正在连接 GitHub Releases…",
        )),
        UpdateState::UpToDate => Some(status_line(
            render_icon(UiIcon::Success, IconSlot::Navigation).text_color(rgb(SUCCESS)),
            "当前已是最新版本。",
        )),
        UpdateState::Downloading {
            received, total, ..
        } => {
            let fraction = if *total == 0 {
                0.0
            } else {
                (*received).min(*total) as f32 / *total as f32
            };
            let percent = (fraction * 100.0).floor() as u8;
            Some(
                v_flex()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(spinner(
                                        "update-prompt-spinner-download",
                                        16.,
                                        rgb(PRIMARY),
                                    ))
                                    .child(
                                        div()
                                            .text_size(font_px(13.))
                                            .line_height(font_px(20.))
                                            .text_color(rgb(TEXT))
                                            .child("正在下载更新安装包…"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(font_px(12.5))
                                    .line_height(font_px(18.))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .whitespace_nowrap()
                                    .child(format!(
                                        "{} / {} · {percent}%",
                                        format_bytes(*received),
                                        format_bytes(*total)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(PRIMARY_SOFT))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(3.))
                                    .bg(rgb(PRIMARY))
                                    .w(relative(fraction)),
                            ),
                    )
                    .into_any_element(),
            )
        }
        UpdateState::Verifying(_) => Some(status_line(
            spinner("update-prompt-spinner-verify", 16., rgb(PRIMARY)),
            "正在校验安装包大小与 SHA-256…",
        )),
        UpdateState::Ready { .. } => Some(status_line(
            render_icon(UiIcon::Success, IconSlot::Navigation).text_color(rgb(SUCCESS)),
            if portable {
                "新版本已可下载，前往发布页获取 RFM.exe。"
            } else {
                "安装包已下载，大小与 SHA-256 校验通过，可稍后安装或立即重启安装。"
            },
        )),
        UpdateState::Error { message, .. } => Some(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(9.))
                .rounded(px(9.))
                .bg(rgb(DANGER_BG))
                .border_1()
                .border_color(rgb(DANGER_BORDER))
                .px(px(12.))
                .py(px(10.))
                .child(
                    render_icon(UiIcon::Error, IconSlot::Menu)
                        .flex_shrink_0()
                        .mt(px(1.))
                        .text_color(rgb(DANGER)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(font_px(13.))
                        .line_height(font_px(19.))
                        .text_color(rgb(TEXT))
                        .child(message.clone()),
                )
                .into_any_element(),
        ),
    }
}

fn notes_toggle(view: &Entity<AppShell>, expanded: bool, active: bool) -> AnyElement {
    let view_toggle = view.clone();
    let control = div()
        .id("update-prompt-notes-toggle")
        .flex()
        .items_center()
        .occlude()
        .cursor_pointer()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(7.))
        .text_size(font_px(13.))
        .font_weight(FontWeight::MEDIUM)
        .line_height(font_px(20.))
        .text_color(rgb(PRIMARY))
        .hover(|s| s.text_color(rgb(PRIMARY_HOVER)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, _, cx| {
            view_toggle.update(cx, |this, cx| {
                this.activate_update_prompt_target(PromptTarget::NotesToggle, cx);
            });
        })
        .child(if expanded {
            "收起完整说明"
        } else {
            "展开完整说明"
        });
    prompt_focus_frame(active).child(control).into_any_element()
}

fn update_notes_block(
    view: &Entity<AppShell>,
    state: &UpdateState,
    expanded: bool,
    mono: &SharedString,
    ui: &mut UpdatePromptUi,
    toggle_active: bool,
) -> Option<AnyElement> {
    let notes = notes_text_for_state(state)?;
    let heading = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .text_size(font_px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(font_px(20.))
                .text_color(rgb(TEXT))
                .child("本次更新"),
        );
    if notes.is_empty() {
        return Some(
            v_flex()
                .w_full()
                .gap(px(8.))
                .child(heading)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(9.))
                        .bg(rgb(SECONDARY_BG))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .px(px(12.))
                        .py(px(10.))
                        .child(
                            render_icon(UiIcon::Info, IconSlot::Menu)
                                .flex_shrink_0()
                                .text_color(rgb(TEXT_DISABLED)),
                        )
                        .child(
                            div()
                                .text_size(font_px(13.))
                                .line_height(font_px(19.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child("此版本暂未附带更新说明。"),
                        ),
                )
                .into_any_element(),
        );
    }

    let heading = heading.child(notes_toggle(view, expanded, toggle_active));
    if expanded {
        return Some(
            v_flex()
                .w_full()
                .gap(px(8.))
                .child(heading)
                .child(render_markdown(notes, mono))
                .into_any_element(),
        );
    }

    let summary = ui.notes_summary(notes);
    let content: AnyElement = if summary.is_empty() {
        div()
            .text_size(font_px(13.))
            .line_height(font_px(20.))
            .text_color(rgb(TEXT_SECONDARY))
            .child("已附带更新说明，展开可查看完整内容。")
            .into_any_element()
    } else {
        let categories = [
            (
                "新增",
                PRIMARY,
                PRIMARY_SOFT,
                PRIMARY_BORDER,
                summary.added.as_slice(),
            ),
            (
                "优化",
                SUCCESS,
                0xEAF8EF,
                0xBFE6CC,
                summary.improved.as_slice(),
            ),
            (
                "修复",
                DANGER,
                DANGER_BG,
                DANGER_BORDER,
                summary.fixed.as_slice(),
            ),
            (
                "其他",
                TEXT_SECONDARY,
                SECONDARY_BG,
                BORDER,
                summary.other.as_slice(),
            ),
        ];
        let mut column = v_flex().w_full().gap(px(9.));
        for (label, fg, bg, border, items) in categories {
            if items.is_empty() {
                continue;
            }
            let mut list = v_flex().w_full().gap(px(4.)).ml(px(2.));
            for item in items {
                list = list.child(
                    h_flex()
                        .w_full()
                        .min_w(px(0.))
                        .items_center()
                        .gap(px(7.))
                        .child(
                            div()
                                .size(px(4.))
                                .rounded_full()
                                .bg(rgb(fg))
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(font_px(13.))
                                .line_height(font_px(19.))
                                .text_color(rgb(TEXT))
                                .whitespace_nowrap()
                                .truncate()
                                .child(item.clone()),
                        ),
                );
            }
            column = column.child(
                v_flex()
                    .w_full()
                    .gap(px(5.))
                    .child(badge(label, fg, bg, border))
                    .child(list),
            );
        }
        if summary.omitted > 0 {
            column = column.child(
                div()
                    .text_size(font_px(12.5))
                    .line_height(font_px(18.))
                    .text_color(rgb(TEXT_MUTED))
                    .child(format!("还有 {} 项，展开查看完整说明。", summary.omitted)),
            );
        }
        column.into_any_element()
    };

    Some(
        v_flex()
            .w_full()
            .gap(px(8.))
            .child(heading)
            .child(content)
            .into_any_element(),
    )
}

impl AppShell {
    fn dismiss_update_prompt_from_click(&mut self, cx: &mut Context<Self>) {
        if !self.update_prompt_blocked() && self.update_dialog_visible() {
            self.dismiss_update_dialog(cx);
        }
    }

    fn dismiss_update_notice_from_click(&mut self, cx: &mut Context<Self>) {
        if !self.update_prompt_blocked() && self.update_notice_visible() {
            self.dismiss_update_dialog(cx);
        }
    }

    fn open_update_prompt_from_notice(&mut self, cx: &mut Context<Self>) {
        if !self.update_prompt_blocked() && self.update_notice_visible() {
            self.open_update_dialog(cx);
        }
    }

    fn dispatch_update_prompt_action(&mut self, action: PromptAction, cx: &mut Context<Self>) {
        match action {
            PromptAction::SkipVersion => self.skip_update_version(cx),
            PromptAction::RemindTomorrow
            | PromptAction::Background
            | PromptAction::Later
            | PromptAction::Close => self.dismiss_update_dialog(cx),
            PromptAction::Download | PromptAction::RetryDownload => self.start_update_download(cx),
            PromptAction::OpenReleases => self.open_release_page(cx),
            PromptAction::CancelDownload => self.cancel_update_download(cx),
            PromptAction::Install => {
                self.dismiss_update_dialog(cx);
                self.request_install_update(cx);
            }
            PromptAction::RetryCheck | PromptAction::Check => self.start_update_check(cx),
        }
    }

    /// Activates a semantic target captured at render/key-resolution time.
    /// Stale targets are ignored after re-checking that the dialog is visible,
    /// unblocked and still offers the exact target; positions are never reused.
    fn activate_update_prompt_target(&mut self, target: PromptTarget, cx: &mut Context<Self>) {
        if self.update_prompt_blocked() || !self.update_dialog_visible() {
            return;
        }
        let portable = self.update_install_mode == InstallMode::Portable;
        let canceling = self.update_cancel.load(Ordering::Relaxed);
        let actions = prompt_actions(&self.update_state, portable, canceling);
        let notes_toggle = notes_available_for_state(&self.update_state);
        if !target_is_available(&actions, notes_toggle, target) {
            self.update_prompt_ui
                .sync_controls(&actions, notes_toggle, false);
            cx.notify();
            return;
        }
        self.update_prompt_ui.focus_target(target);
        match target {
            PromptTarget::Action(action) => {
                if let Some(spec) = available_action(&actions, action) {
                    self.dispatch_update_prompt_action(spec.action, cx);
                }
            }
            PromptTarget::NotesToggle => {
                self.update_runtime.expanded = !self.update_runtime.expanded;
                cx.notify();
            }
        }
        let portable = self.update_install_mode == InstallMode::Portable;
        let canceling = self.update_cancel.load(Ordering::Relaxed);
        let actions = prompt_actions(&self.update_state, portable, canceling);
        let notes_toggle = notes_available_for_state(&self.update_state);
        self.update_prompt_ui
            .sync_controls(&actions, notes_toggle, false);
    }

    /// Renders the update light notice and detail dialog above the root view.
    /// The prompt yields to higher-priority modals; the non-modal notice never
    /// takes focus.
    pub(crate) fn render_update_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.update_prompt_blocked() {
            return None;
        }
        if self.update_dialog_visible() {
            return Some(self.render_update_dialog(window, cx));
        }
        if self.update_notice_visible() && self.update_notice_allowed(window, cx) {
            return self.render_update_notice(window, cx);
        }
        None
    }

    /// Root key routing for the update dialog. Tab/Shift+Tab cycle every real
    /// action plus the notes toggle; Enter/Space activate the highlighted
    /// control (never auto-repeated key-down events); Esc uses the controller's
    /// close semantics. Every key is consumed while the dialog is open so
    /// lower-layer shortcuts cannot run.
    pub(crate) fn on_update_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.update_prompt_blocked() || !self.update_dialog_visible() {
            return false;
        }
        let portable = self.update_install_mode == InstallMode::Portable;
        let canceling = self.update_cancel.load(Ordering::Relaxed);
        let actions = prompt_actions(&self.update_state, portable, canceling);
        let notes_toggle = notes_available_for_state(&self.update_state);
        let focus_pending = self.update_runtime.focus_pending;
        self.update_prompt_ui
            .sync_controls(&actions, notes_toggle, focus_pending);

        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" && !modifiers.modified() {
            self.dismiss_update_dialog(cx);
            return true;
        }
        if key == "tab" && !modifiers.control && !modifiers.alt && !modifiers.platform {
            self.update_runtime.focus_pending = false;
            self.update_prompt_ui
                .cycle_focus(&actions, !modifiers.shift);
            window.focus(&self.update_prompt_focus, cx);
            cx.notify();
            return true;
        }
        if !modifiers.modified() && activation_key_allowed(key, event.is_held) {
            if let Some(target) = self.update_prompt_ui.focused_target() {
                self.activate_update_prompt_target(target, cx);
            }
            return true;
        }
        true
    }

    fn render_update_notice(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let manifest = state_manifest(&self.update_state)?;
        let view = cx.entity();
        let version = manifest.version.clone();
        let view_tomorrow = view.clone();
        let view_close = view.clone();
        let view_open = view.clone();
        let viewport_height = f32::from(window.viewport_size().height);
        let bottom = notice_bottom_offset(
            self.log_console.open,
            self.effective_drawer_height(viewport_height),
        );

        let header = h_flex()
            .items_center()
            .gap(px(10.))
            .child(app_logo(30.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(font_px(20.))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .truncate()
                    .child(format!("RFM v{version} 可用")),
            )
            .child(
                icon_btn(
                    "update-notice-close",
                    UiIcon::Close,
                    26.,
                    IconSlot::Custom(13.),
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .tooltip(move |window, cx| Tooltip::new("明天提醒").build(window, cx))
                .on_click(move |_, _window, cx| {
                    view_close.update(cx, |this, cx| this.dismiss_update_notice_from_click(cx));
                }),
            );

        let actions = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(
                btn(
                    "update-notice-tomorrow",
                    "明天提醒",
                    BtnKind::Secondary,
                    30.,
                    12.,
                )
                .on_click(move |_, _window, cx| {
                    view_tomorrow.update(cx, |this, cx| this.dismiss_update_notice_from_click(cx));
                }),
            )
            .child(
                btn("update-notice-view", "查看更新", BtnKind::Primary, 30., 14.).on_click(
                    move |_, _window, cx| {
                        view_open.update(cx, |this, cx| this.open_update_prompt_from_notice(cx));
                    },
                ),
            );

        let card = v_flex()
            .id("update-notice-card")
            .w(px(UPDATE_NOTICE_WIDTH))
            .max_w(px(UPDATE_NOTICE_WIDTH))
            .p(px(14.))
            .gap(px(10.))
            .rounded(px(14.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .occlude()
            .child(header)
            .child(actions);

        Some(
            div()
                .id("update-notice-layer")
                .absolute()
                .right(px(CORNER_MARGIN))
                .bottom(px(bottom))
                .child(card)
                .into_any_element(),
        )
    }

    fn render_update_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let portable = self.update_install_mode == InstallMode::Portable;
        let canceling = self.update_cancel.load(Ordering::Relaxed);
        let actions = prompt_actions(&self.update_state, portable, canceling);
        let notes_toggle = notes_available_for_state(&self.update_state);
        let view = cx.entity();
        let focus_pending = self.update_runtime.focus_pending;
        self.update_prompt_ui
            .sync_controls(&actions, notes_toggle, focus_pending);
        if focus_pending {
            self.update_runtime.focus_pending = false;
            let focus_view = view.clone();
            window.on_next_frame(move |window, cx| {
                focus_view.update(cx, |this, cx| {
                    if !this.update_dialog_visible() {
                        return;
                    }
                    if this.update_prompt_blocked() {
                        this.update_runtime.focus_pending = true;
                        return;
                    }
                    window.focus(&this.update_prompt_focus, cx);
                });
            });
        }

        let focused = self.update_prompt_ui.focused_target();
        let mono = cx.theme().mono_font_family.clone();
        let viewport_height = f32::from(window.viewport_size().height);
        let state = &self.update_state;
        let expanded = self.update_runtime.expanded;
        let copy = dialog_copy(state, portable);
        let helper = prompt_helper(state, portable);
        let status = update_status_block(state, portable);
        let notes = update_notes_block(
            &view,
            state,
            expanded,
            &mono,
            &mut self.update_prompt_ui,
            focused == Some(PromptTarget::NotesToggle),
        );
        let downloading = matches!(state, UpdateState::Downloading { .. });

        let view_close = view.clone();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap(px(12.))
            .px(px(24.))
            .pt(px(20.))
            .pb(px(14.))
            .child(app_logo(40.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(font_px(18.))
                            .font_weight(FontWeight::BOLD)
                            .line_height(font_px(25.))
                            .text_color(rgb(TEXT))
                            .child(copy.title),
                    )
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(font_px(12.5))
                            .line_height(font_px(18.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(copy.subtitle),
                    ),
            )
            .child(
                icon_btn(
                    "update-prompt-close",
                    UiIcon::Close,
                    28.,
                    IconSlot::Menu,
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .tooltip(move |window, cx| Tooltip::new(copy.close_tooltip).build(window, cx))
                .on_click(move |_, _window, cx| {
                    view_close.update(cx, |this, cx| this.dismiss_update_prompt_from_click(cx));
                }),
            );

        let body = div()
            .id("update-prompt-body-scroll")
            .w_full()
            .min_h(px(0.))
            .max_h(px(update_body_max_height(viewport_height)))
            .overflow_y_scroll()
            .occlude()
            .child(
                v_flex()
                    .w_full()
                    .px(px(24.))
                    .py(px(16.))
                    .gap(px(12.))
                    .when_some(status, |el, status| el.child(status))
                    .when_some(notes, |el, notes| el.child(notes)),
            );

        let mut footer_actions = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.));
        if downloading && canceling {
            footer_actions = footer_actions.child(
                btn_disabled("update-prompt-canceling", "正在取消…", 34., 14.).min_w(px(84.)),
            );
        }
        for spec in &actions {
            footer_actions = footer_actions.child(prompt_action_button(
                &view,
                *spec,
                focused == Some(PromptTarget::Action(spec.action)),
            ));
        }
        let footer = v_flex()
            .w_full()
            .px(px(24.))
            .py(px(14.))
            .gap(px(8.))
            .child(footer_actions)
            .when_some(helper, |el, helper| {
                el.child(
                    div()
                        .w_full()
                        .text_size(font_px(12.5))
                        .line_height(font_px(18.))
                        .text_color(rgb(TEXT_MUTED))
                        .child(helper),
                )
            });

        let card = modal_card(UPDATE_DIALOG_WIDTH)
            .id("update-prompt-card")
            .track_focus(&self.update_prompt_focus)
            .overflow_hidden()
            .occlude()
            .child(header)
            .child(div().w_full().h(px(1.)).bg(rgb(DIVIDER)))
            .child(body)
            .child(div().w_full().h(px(1.)).bg(rgb(DIVIDER)))
            .child(footer);

        modal_layer("update-prompt-modal", true)
            .on_drag_move::<ExternalPaths>(|_, _, cx| cx.stop_propagation())
            .on_drop::<ExternalPaths>(|_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        UPDATE_DIALOG_WIDTH, UPDATE_NOTICE_WIDTH, UpdateNotesSummary, UpdatePromptUi, dialog_copy,
        notes_available_for_state, notes_text_for_state, notice_bottom_offset, prompt_helper,
        update_body_max_height,
    };
    use crate::update::UpdateState;
    use crate::update::manifest::demo_manifest;

    #[test]
    fn notes_toggle_is_available_only_where_notes_are_rendered_and_non_empty() {
        let mut manifest = demo_manifest();
        manifest.notes = "- 新增功能".into();
        assert_eq!(
            notes_text_for_state(&UpdateState::Available(manifest.clone())),
            Some("- 新增功能")
        );
        assert!(notes_available_for_state(&UpdateState::Available(
            manifest.clone()
        )));
        assert!(notes_available_for_state(&UpdateState::Ready {
            manifest: manifest.clone(),
            installer_path: "RFM-Setup.exe".into(),
        }));
        assert!(notes_available_for_state(&UpdateState::Error {
            message: "x".into(),
            manifest: Some(manifest.clone()),
        }));
        assert!(!notes_available_for_state(&UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 1,
            total: 2,
        }));
        assert!(!notes_available_for_state(&UpdateState::Verifying(
            manifest.clone()
        )));
        assert!(!notes_available_for_state(&UpdateState::Error {
            message: "x".into(),
            manifest: None,
        }));
        manifest.notes = "   ".into();
        assert_eq!(
            notes_text_for_state(&UpdateState::Available(manifest.clone())),
            Some("")
        );
        assert!(!notes_available_for_state(&UpdateState::Available(
            manifest
        )));
    }

    #[test]
    fn prompt_ui_caches_bounded_notes_summary_and_refreshes_when_notes_change() {
        let mut ui = UpdatePromptUi::default();
        let notes = "- 新增 A\n- 新增 B\n- 新增 C";
        let cached = ui.notes_summary(notes) as *const UpdateNotesSummary as usize;
        assert_eq!(
            ui.notes_summary(notes) as *const UpdateNotesSummary as usize,
            cached
        );
        let summary = ui.notes_summary(notes);
        assert_eq!(summary.added, vec!["新增 A", "新增 B"]);
        assert_eq!(summary.omitted, 1);

        let changed = ui.notes_summary("- 修复崩溃");
        assert_eq!(changed.fixed, vec!["修复崩溃"]);
        assert!(changed.added.is_empty());
    }

    #[test]
    fn dialog_copy_uses_real_manifest_numbers_and_close_semantics() {
        let manifest = demo_manifest();
        let available = UpdateState::Available(manifest.clone());
        let copy = dialog_copy(&available, false);
        assert_eq!(copy.title, format!("发现新版本 v{}", manifest.version));
        assert_eq!(copy.close_tooltip, "明天提醒");
        assert!(copy.subtitle.contains("安装包"));
        assert!(copy.subtitle.contains("8.5 MB"));
        let portable = dialog_copy(&available, true);
        assert!(portable.subtitle.contains("绿色版"));
        assert!(portable.subtitle.contains("27.9 MB"));
        assert_eq!(
            prompt_helper(&available, false),
            Some("下载在后台进行，不影响当前工作。")
        );
        assert_eq!(
            prompt_helper(&available, true),
            Some("将前往发布页下载，不影响当前工作。")
        );

        let downloading = UpdateState::Downloading {
            manifest,
            received: 1,
            total: 2,
        };
        assert_eq!(dialog_copy(&downloading, false).close_tooltip, "关闭");
        assert_eq!(
            prompt_helper(&downloading, false),
            Some("下载在后台继续，关闭此窗口不会中断下载。")
        );
        let verifying = UpdateState::Verifying(demo_manifest());
        assert!(
            dialog_copy(&verifying, false)
                .title
                .starts_with("发现新版本 v")
        );
        assert!(prompt_helper(&verifying, false).is_some());
        assert_eq!(
            dialog_copy(
                &UpdateState::Error {
                    message: "x".into(),
                    manifest: None
                },
                false
            )
            .title,
            "更新失败"
        );
        assert_eq!(
            prompt_helper(
                &UpdateState::Ready {
                    manifest: demo_manifest(),
                    installer_path: "RFM-Setup.exe".into()
                },
                false
            ),
            None
        );
    }

    #[test]
    fn prompt_geometry_fits_drawer_scroll_and_max_font() {
        assert_eq!(UPDATE_NOTICE_WIDTH, 346.0);
        assert_eq!(UPDATE_DIALOG_WIDTH, 454.0);
        assert_eq!(notice_bottom_offset(false, 0.0), 44.0);
        assert_eq!(notice_bottom_offset(true, 200.0), 288.0);
        assert_eq!(update_body_max_height(720.0), 320.0);
        assert_eq!(update_body_max_height(640.0), 320.0);
        assert_eq!(update_body_max_height(300.0), 140.0);
    }
}
