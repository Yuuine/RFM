//! Multi-tab window support: per-tab state (`TabSlot`), tab order helpers and
//! the 42 px title/tab bar.
//!
//! Every tab owns an independent SSH/SFTP session, connection UI state,
//! remote browser state and GPUI inputs. `AppShell` keeps the active tab's
//! slot inline (`AppShell::active`) so existing handlers continue to operate
//! on `self.active.*`; inactive tabs live in `AppShell::tabs` together with
//! their slot. Only one tab's slot is active at a time and its `TabEntry` has
//! `slot: None`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, CloseIntent, DeleteConfirm, OpenMenu};
use crate::config::{MAX_SAVED_TABS, ProfileId, SavedTab, SavedTabs, SettingsStore};
use crate::logging::AppLog;
use crate::sftp::FsService;
use crate::ssh::{ConnectionState, SshService, SshServiceConfig};
use crate::transfer::{TransferService, TransferSnapshot};
use crate::ui::connect_dialog::ConnectDialog;
use crate::ui::files::RemoteBrowser;
use crate::ui::font_scale::font_px;
use crate::ui::icons::{IconSlot, UiIcon, app_logo, icon as render_icon};
use crate::ui::palette::*;
use crate::ui::remote::{RemoteDeleteConfirm, RemoteUi};
use crate::ui::search::SearchState;
use crate::ui::state::{ConnectionUi, Screen, ToastKind};
use crate::ui::transfer::TransferUi;
use crate::ui::widgets::dot;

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
/// At most this many tabs can be open at once.
pub(crate) const MAX_TABS: usize = 12;

/// Stable identifier of a tab within the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TabId(u64);

impl TabId {
    pub(crate) fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Raw number used in element ids.
    pub(crate) fn raw(self) -> u64 {
        self.0
    }
}

/// Status shown by a tab's icon and connection dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabIndicator {
    /// Home tab with no connection attempt in flight (house icon).
    Home,
    /// Connected remote session (green dot).
    Connected,
    /// Restored remote tab waiting to connect (grey dot).
    Pending,
    /// Connecting / waiting for host key / authenticating / disconnecting
    /// (amber dot).
    Busy,
    /// Settings tab (gear icon).
    Settings,
    /// What's-new tab (info icon).
    WhatsNew,
}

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

/// Tab title: the profile display name while connecting / connected, or
/// 「首页」 for an idle home tab.
pub(crate) fn tab_title(ui: &ConnectionUi) -> String {
    match &ui.screen {
        Screen::Remote(session) => session.display_name.clone(),
        Screen::RemotePending(pending) => pending.display_name.clone(),
        Screen::Settings => "设置".to_string(),
        Screen::WhatsNew => "新功能".to_string(),
        Screen::Home => ui
            .pending
            .as_ref()
            .map(|pending| pending.display_name.clone())
            .unwrap_or_else(|| "首页".to_string()),
    }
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

/// Profile a new tab opened from the active tab should reconnect to: the
/// profile of the live remote session shown by `ui`, if any. A new tab opened
/// from a connected remote tab inherits that service and opens its home
/// directory; from a home / connecting tab it stays a plain Home tab.
pub(crate) fn followed_profile(ui: &ConnectionUi) -> Option<ProfileId> {
    match &ui.screen {
        Screen::Remote(session) => Some(session.profile_id.clone()),
        Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => None,
    }
}

/// Index (in the remaining tab list after removing `closing_index`) of the
/// tab that becomes active when the active tab at `closing_index` is closed:
/// the right neighbour, otherwise the left one; `None` when it was the only
/// tab.
pub(crate) fn neighbor_index_after_close(len: usize, closing_index: usize) -> Option<usize> {
    if len <= 1 || closing_index >= len {
        return None;
    }
    if closing_index + 1 < len {
        Some(closing_index)
    } else {
        Some(closing_index - 1)
    }
}

/// Cycles through `len` tabs from `current`; wraps around.
pub(crate) fn cycle_index(len: usize, current: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current % len;
    if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    }
}

/// Target index for `Ctrl+1`…`Ctrl+8` and `Ctrl+9` (last tab). Out-of-range
/// digits and `0` select nothing.
pub(crate) fn shortcut_index(len: usize, digit: u8) -> Option<usize> {
    match digit {
        1..=8 => {
            let index = digit as usize - 1;
            (index < len).then_some(index)
        }
        9 => (len > 0).then(|| len - 1),
        _ => None,
    }
}

/// Moves one item from `from` to `to`, keeping the relative order of all
/// other items. Out-of-range or same-index moves are no-ops.
pub(crate) fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from >= items.len() || to >= items.len() || from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

/// Whether a drag from `from` over `over` should move it: the pointer has to
/// cross the midpoint of the `over` slot in the direction of travel, so a
/// pointer resting near a slot edge does not swap back and forth.
pub(crate) fn crosses_midline(from: usize, over: usize, pos: f32, start: f32, len: f32) -> bool {
    let mid = start + len / 2.0;
    (from < over && pos > mid) || (from > over && pos < mid)
}

/// Active tab-strip drag: the lifted tab, the order from before the drag (to
/// restore if the drag is cancelled) and the once-per-frame swap lock.
#[derive(Clone, Debug)]
pub(crate) struct TabDragState {
    pub(crate) id: TabId,
    pub(crate) origin: Vec<TabId>,
    /// A swap already happened on this mouse move; wait for the next frame
    /// before allowing another one.
    pub(crate) moved: bool,
    /// The order changed from the pre-drag order and should be persisted.
    pub(crate) changed: bool,
}

/// Restores the tab order recorded in `origin`, keeping any tabs opened since
/// the drag started at the end.
fn restore_tab_order(tabs: &mut Vec<TabEntry>, origin: &[TabId]) {
    let mut remaining = std::mem::take(tabs);
    let mut restored = Vec::with_capacity(remaining.len());
    for id in origin {
        if let Some(index) = remaining.iter().position(|entry| entry.id == *id) {
            restored.push(remaining.remove(index));
        }
    }
    restored.extend(remaining);
    *tabs = restored;
}

/// Drag payload for reordering a tab in the top tab strip.
#[derive(Clone)]
struct TabDrag {
    id: TabId,
    title: SharedString,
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

/// Saved remote directory state restored after a tab connects.
#[derive(Clone, Debug, Default)]
pub(crate) struct RestoredRemoteLocation {
    /// Last directory (`None` = open the profile home directory).
    pub path: Option<String>,
    /// Back navigation history (most recent last).
    pub back: Vec<String>,
    /// Forward navigation history (most recent last).
    pub forward: Vec<String>,
}

/// Per-tab state: connection services, models and transient UI.
pub(crate) struct TabSlot {
    pub(crate) id: TabId,
    pub(crate) ssh: SshService,
    pub(crate) fs: FsService,
    pub(crate) ui: ConnectionUi,
    pub(crate) remote: RemoteBrowser,
    pub(crate) remote_ui: RemoteUi,
    pub(crate) dialog: Option<ConnectDialog>,
    pub(crate) dialog_subscriptions: Vec<Subscription>,
    pub(crate) dialog_focus_pending: bool,
    pub(crate) menu: Option<OpenMenu>,
    pub(crate) delete_confirm: Option<DeleteConfirm>,
    pub(crate) remote_delete: Option<RemoteDeleteConfirm>,
    pub(crate) pending_connect_dialog: Option<(ProfileId, String)>,
    pub(crate) hostkey_focus: FocusHandle,
    pub(crate) hostkey_focus_pending: bool,
    pub(crate) delete_cancel_focus: FocusHandle,
    pub(crate) delete_focus_pending: bool,
    /// Pointer is over this tab in the title bar; inactive tabs reveal their
    /// close button (and reserve its width) only while hovered.
    pub(crate) tab_hovered: bool,
    /// A `+` / `Ctrl+T` tab created while the previous tab was connected is
    /// reconnecting to that profile. While set and an attempt is in flight the
    /// main area shows a connecting placeholder instead of the Home list, so
    /// the new tab does not flash the connection list before entering the
    /// remote home directory.
    pub(crate) follow_connecting: bool,
    /// Per-tab transfer queue/worker and latest snapshot for the drawer.
    pub(crate) transfer: TransferService,
    pub(crate) transfer_snapshot: TransferSnapshot,
    pub(crate) transfer_ui: TransferUi,
    /// Navigation target picked through the sidebar while automatic reconnect
    /// is in progress; applied once the connection is back.
    pub(crate) reconnect_target: Option<String>,
    /// Pending confirmation for uploading clipboard files/folders.
    pub(crate) paste_confirm: Option<crate::ui::clipboard::PasteConfirm>,
    pub(crate) paste_focus_pending: bool,
    /// Saved directory/history to apply when this restored tab connects.
    pub(crate) restored_remote: Option<RestoredRemoteLocation>,
    /// When a restored directory fails its first listing, fall back once to
    /// this profile home directory (and clear the restored history).
    pub(crate) restore_fallback_home: Option<String>,
    /// Search box state (scope toggle, recursive scan index/progress).
    pub(crate) search: SearchState,
    /// Debounce task that starts a recursive scan after typing pauses.
    pub(crate) search_debounce_task: Option<Task<()>>,
}

impl TabSlot {
    pub(crate) fn new(
        id: TabId,
        window: &mut Window,
        cx: &mut Context<AppShell>,
        settings: &SettingsStore,
        ssh: SshService,
        fs: FsService,
        transfer: TransferService,
    ) -> Self {
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索当前目录"));
        let path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入绝对路径或以 ~ 开头的路径"));
        let filter_subscription =
            cx.subscribe_in(&filter_input, window, move |this, _, event, window, cx| {
                if this.active.id == id {
                    this.on_filter_input_event(event, window, cx);
                }
            });
        let path_subscription =
            cx.subscribe_in(&path_input, window, move |this, _, event, window, cx| {
                if this.active.id == id {
                    this.on_path_input_event(event, window, cx);
                }
            });
        let remote_ui = RemoteUi::new(
            filter_input,
            path_input,
            vec![filter_subscription, path_subscription],
            settings,
        );
        let remote = RemoteBrowser::new(
            "/",
            settings.settings().sort,
            settings.settings().show_hidden,
            settings.settings().column_widths,
        );
        Self {
            id,
            ssh,
            fs,
            ui: ConnectionUi::new(),
            remote,
            remote_ui,
            dialog: None,
            dialog_subscriptions: Vec::new(),
            dialog_focus_pending: false,
            menu: None,
            delete_confirm: None,
            remote_delete: None,
            pending_connect_dialog: None,
            hostkey_focus: cx.focus_handle(),
            hostkey_focus_pending: false,
            delete_cancel_focus: cx.focus_handle(),
            delete_focus_pending: false,
            tab_hovered: false,
            follow_connecting: false,
            transfer,
            transfer_snapshot: TransferSnapshot::default(),
            transfer_ui: TransferUi::new(),
            reconnect_target: None,
            paste_confirm: None,
            paste_focus_pending: false,
            restored_remote: None,
            restore_fallback_home: None,
            search: SearchState::default(),
            search_debounce_task: None,
        }
    }

    /// Allocates services and creates a tab slot (used by new tabs and by
    /// startup restoration).
    pub(crate) fn create(
        id: TabId,
        window: &mut Window,
        cx: &mut Context<AppShell>,
        settings: &SettingsStore,
        ssh_config: &SshServiceConfig,
        log: &AppLog,
    ) -> Result<Self, String> {
        let ssh = SshService::new(ssh_config.clone())
            .map_err(|error| format!("无法新建标签页：{}", error.user_message()))?;
        let fs = FsService::with_exec_opener(Some(log.clone()), Arc::new(ssh.exec_handle()))
            .map_err(|error| format!("无法新建标签页：{}", error.user_message()))?;
        let transfer = TransferService::new(Some(log.clone()))
            .map_err(|message| format!("无法新建标签页：{message}"))?;
        Ok(Self::new(id, window, cx, settings, ssh, fs, transfer))
    }
}

/// Layers that must keep Ctrl+T/W, Ctrl+Tab and Ctrl+1…9 for themselves:
/// popup menus, modal confirmations, the font picker, the close guard,
/// transfer conflicts, native file dialogs and inline edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TabShortcutGuards {
    menu_open: bool,
    modal_open: bool,
    font_picker_open: bool,
    close_guard_open: bool,
    transfer_conflict_open: bool,
    file_dialog_open: bool,
    inline_edit_active: bool,
}

impl TabShortcutGuards {
    fn any_open(self) -> bool {
        self.menu_open
            || self.modal_open
            || self.font_picker_open
            || self.close_guard_open
            || self.transfer_conflict_open
            || self.file_dialog_open
            || self.inline_edit_active
    }
}

/// A tab entry in the window's ordered tab list. The active tab's slot lives
/// in `AppShell::active`, so its entry holds `slot: None`.
pub(crate) struct TabEntry {
    pub(crate) id: TabId,
    pub(crate) slot: Option<TabSlot>,
}

impl AppShell {
    /// `true` when no more tabs can be opened.
    pub(crate) fn tabs_full(&self) -> bool {
        self.tabs.len() >= MAX_TABS
    }

    /// Incrementing id source for new tabs.
    fn next_tab_id(&mut self) -> TabId {
        let id = TabId::new(self.next_tab_id);
        self.next_tab_id += 1;
        id
    }

    /// Opens the home connection-list page in a tab: activates an existing
    /// idle Home tab when one is open, otherwise creates a new Home tab. The
    /// current remote session is never replaced.
    pub(crate) fn open_home_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.active.ui.screen, Screen::Home) && self.active.ui.pending.is_none() {
            return;
        }
        let existing = self.tabs.iter().find_map(|entry| {
            entry
                .slot
                .as_ref()
                .filter(|slot| matches!(slot.ui.screen, Screen::Home) && slot.ui.pending.is_none())
                .map(|_| entry.id)
        });
        if let Some(id) = existing {
            self.activate_tab(id, window, cx);
            return;
        }
        self.new_tab(window, cx);
    }

    /// Creates a new Home tab with its own SSH/SFTP services and activates it.
    /// Returns `None` when the tab limit is reached or a service fails.
    /// Opens the global settings page as a tab, or activates the existing
    /// settings tab when one is already open.
    pub(crate) fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.active.ui.screen, Screen::Settings) {
            return;
        }
        let existing = self.tabs.iter().find_map(|entry| {
            entry
                .slot
                .as_ref()
                .filter(|slot| matches!(slot.ui.screen, Screen::Settings))
                .map(|_| entry.id)
        });
        if let Some(id) = existing {
            self.activate_tab(id, window, cx);
            return;
        }
        if self.new_tab(window, cx).is_none() {
            return;
        }
        self.active.ui.screen = Screen::Settings;
        self.settings_section = crate::ui::settings::SettingsSection::General;
        window.focus(&self.root_focus, cx);
        self.schedule_tabs_save(cx);
        cx.notify();
    }

    pub(crate) fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<TabId> {
        if self.tabs_full() {
            self.toasts.push(
                ToastKind::Warning,
                format!("最多可打开 {MAX_TABS} 个标签页"),
                Instant::now(),
            );
            cx.notify();
            return None;
        }
        let id = self.next_tab_id();
        let slot =
            match TabSlot::create(id, window, cx, &self.settings, &self.ssh_config, &self.log) {
                Ok(slot) => slot,
                Err(message) => {
                    self.toasts.push(ToastKind::Error, message, Instant::now());
                    cx.notify();
                    return None;
                }
            };
        self.tabs.push(TabEntry {
            id,
            slot: Some(slot),
        });
        self.activate_tab(id, window, cx);
        Some(id)
    }

    /// Creates a new tab from the `+` button / `Ctrl+T` and activates it.
    /// When the previously active tab was a connected remote session, the new
    /// tab connects to the same profile and opens its home directory (using
    /// the regular home connect rule, so a missing saved password opens the
    /// prefilled dialog). Otherwise it is a plain Home tab.
    pub(crate) fn new_tab_following_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let profile_id = followed_profile(&self.active.ui);
        let id = self.new_tab(window, cx)?;
        if let Some(profile_id) = profile_id {
            self.connect_profile(profile_id, window, cx);
            self.active.follow_connecting = self.active.ui.pending.is_some();
        }
        Some(id)
    }

    /// Starts the connection for a restored remote placeholder tab.
    pub(crate) fn connect_pending_remote_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::RemotePending(pending) = &self.active.ui.screen else {
            return;
        };
        if self.active.ui.pending.is_some() {
            return;
        }
        let profile_id = pending.profile_id.clone();
        self.active.follow_connecting = true;
        self.connect_profile(profile_id, window, cx);
        if self.active.ui.pending.is_none() {
            self.active.follow_connecting = false;
        }
    }

    /// Captures the current tab list and active index for persistence.
    pub(crate) fn capture_saved_tabs(&self) -> SavedTabs {
        let mut items = Vec::new();
        let mut active = 0usize;
        for entry in &self.tabs {
            if entry.id == self.active_tab {
                active = items.len();
                items.push(self.capture_tab_slot(&self.active));
            } else if let Some(slot) = entry.slot.as_ref() {
                items.push(self.capture_tab_slot(slot));
            }
        }
        if items.is_empty() {
            items.push(SavedTab::Home);
        }
        if items.len() > MAX_SAVED_TABS {
            items.truncate(MAX_SAVED_TABS);
            active = active.min(items.len() - 1);
        }
        SavedTabs { active, items }
    }

    fn capture_tab_slot(&self, slot: &TabSlot) -> SavedTab {
        match &slot.ui.screen {
            Screen::Remote(session) => SavedTab::Remote {
                profile_id: session.profile_id.as_str().to_string(),
                path: slot.remote.path.clone(),
                back: slot.remote.back.clone(),
                forward: slot.remote.forward.clone(),
            },
            Screen::RemotePending(pending) => {
                let (path, back, forward) = slot
                    .restored_remote
                    .as_ref()
                    .map(|location| {
                        (
                            location.path.clone().unwrap_or_default(),
                            location.back.clone(),
                            location.forward.clone(),
                        )
                    })
                    .unwrap_or_default();
                SavedTab::Remote {
                    profile_id: pending.profile_id.as_str().to_string(),
                    path,
                    back,
                    forward,
                }
            }
            Screen::Home => match &slot.ui.pending {
                Some(pending) => SavedTab::Remote {
                    profile_id: pending.profile_id.as_str().to_string(),
                    path: String::new(),
                    back: Vec::new(),
                    forward: Vec::new(),
                },
                None => SavedTab::Home,
            },
            Screen::Settings => SavedTab::Settings {
                section: crate::ui::settings::settings_section_key(self.settings_section)
                    .to_string(),
            },
            Screen::WhatsNew => SavedTab::WhatsNew {
                version: self.whats_new_content.version.clone(),
                published_at: self.whats_new_content.published_at.clone(),
                notes: self.whats_new_content.notes.clone(),
            },
        }
    }

    /// Coalesces rapid tab/path changes into one settings write.
    pub(crate) fn schedule_tabs_save(&mut self, cx: &mut Context<Self>) {
        if !self.settings.settings().remember_tabs {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.flush_saved_tabs();
                cx.notify();
            });
        });
        self.tabs_save_task = Some(task);
    }

    /// Writes the current tab snapshot immediately when it changed.
    pub(crate) fn flush_saved_tabs(&mut self) {
        if !self.settings.settings().remember_tabs {
            return;
        }
        let snapshot = self.capture_saved_tabs();
        if self.settings.settings().tabs.as_ref() == Some(&snapshot) {
            return;
        }
        let _ = self
            .settings
            .update(|settings| settings.tabs = Some(snapshot));
    }

    /// Clears persisted tabs (closing the last tab exits with a fresh Home tab
    /// on the next launch).
    pub(crate) fn clear_saved_tabs(&mut self) {
        self.tabs_save_task = None;
        let _ = self.settings.update(|settings| settings.tabs = None);
    }

    /// Discards transient UI of the active tab before switching away: closes
    /// its context menu, delete confirmations, connection dialog and inline /
    /// path edits. An in-flight connection attempt and a host-key prompt are
    /// preserved (closing the dialog here does not cancel the attempt).
    fn dismiss_active_transients(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active.menu = None;
        self.log_console.filter_menu_open = false;
        self.active.delete_confirm = None;
        self.active.remote_delete = None;
        self.active.delete_focus_pending = false;
        self.active.paste_confirm = None;
        self.active.paste_focus_pending = false;
        if self.active.dialog.take().is_some() {
            self.active.dialog_subscriptions.clear();
            self.active.dialog_focus_pending = false;
        }
        if self.active.remote_ui.inline_input.take().is_some() {
            self.active.remote_ui.inline_subscription = None;
        }
        self.active.remote_ui.inline_focus_pending = false;
        self.active.remote.inline_edit = None;
        if self.active.remote_ui.path_editing || self.active.remote_ui.path_error.is_some() {
            self.active.remote_ui.path_editing = false;
            self.active.remote_ui.path_error = None;
        }
        self.active.remote_ui.focus_root_pending = false;
        self.active.remote_ui.cancel_details_resize();
        // Escape the old tab's focused input so key events reach the root.
        window.focus(&self.root_focus, cx);
    }

    /// Updates whether the pointer is over tab `id`. Inactive tabs collapse
    /// their close button while unhovered so the title gets the space, and
    /// expand it again on hover.
    fn set_tab_hovered(&mut self, id: TabId, hovered: bool, cx: &mut Context<Self>) {
        let slot = if self.active.id == id {
            Some(&mut self.active)
        } else {
            self.tabs
                .iter_mut()
                .filter_map(|entry| entry.slot.as_mut())
                .find(|slot| slot.id == id)
        };
        if let Some(slot) = slot
            && slot.tab_hovered != hovered
        {
            slot.tab_hovered = hovered;
            cx.notify();
        }
    }

    /// Switches to the tab with `id`, swapping its slot with the active one.
    /// A tab drag started (`on_drag`): remember the pre-drag order and hide
    /// the original tab in its slot while its copy follows the pointer.
    pub(crate) fn begin_tab_drag(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.tabs.iter().any(|entry| entry.id == id)
            || self.tab_drag.as_ref().is_some_and(|drag| drag.id == id)
        {
            return;
        }
        self.tab_drag = Some(TabDragState {
            id,
            origin: self.tabs.iter().map(|entry| entry.id).collect(),
            moved: false,
            changed: false,
        });
        cx.notify();
    }

    /// `on_drag_move` for one tab slot. GPUI delivers this to every listener
    /// on every mouse move, so only the slot under the pointer reacts, and the
    /// dragged tab moves only once the pointer crosses that slot's midline.
    fn on_tab_drag_move(
        &mut self,
        over_id: TabId,
        event: &DragMoveEvent<TabDrag>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.tab_drag.as_ref() else {
            return;
        };
        if drag.moved || drag.id != event.drag(cx).id {
            return;
        }
        let position = event.event.position;
        if !event.bounds.contains(&position) {
            return;
        }
        let dragged_id = drag.id;
        let Some(from) = self.tabs.iter().position(|entry| entry.id == dragged_id) else {
            return;
        };
        let Some(over) = self.tabs.iter().position(|entry| entry.id == over_id) else {
            return;
        };
        if from == over {
            return;
        }
        let pos = f32::from(position.x);
        let start = f32::from(event.bounds.origin.x);
        let len = f32::from(event.bounds.size.width);
        if !crosses_midline(from, over, pos, start, len) {
            return;
        }
        move_item(&mut self.tabs, from, over);
        if let Some(drag) = self.tab_drag.as_mut() {
            drag.moved = true;
            drag.changed = true;
        }
        cx.notify();
    }

    /// Drops finished: keep the order reached during the drag and persist it
    /// once, instead of writing settings on every swap.
    pub(crate) fn finish_tab_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.tab_drag.take()
            && drag.changed
        {
            self.schedule_tabs_save(cx);
        }
    }

    /// Cancels a drag that ended without a drop and restores the tab order.
    pub(crate) fn cancel_tab_drag(&mut self) {
        if let Some(drag) = self.tab_drag.take() {
            restore_tab_order(&mut self.tabs, &drag.origin);
        }
    }

    pub(crate) fn activate_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.active_tab {
            return;
        }
        let Some(target_index) = self.tabs.iter().position(|entry| entry.id == id) else {
            return;
        };
        let Some(mut target) = self.tabs[target_index].slot.take() else {
            return;
        };
        let Some(active_index) = self
            .tabs
            .iter()
            .position(|entry| entry.id == self.active_tab)
        else {
            self.tabs[target_index].slot = Some(target);
            return;
        };
        self.dismiss_active_transients(window, cx);
        std::mem::swap(&mut self.active, &mut target);
        self.tabs[active_index].slot = Some(target);
        self.active_tab = id;
        self.active.remote_ui.cancel_details_resize();
        window.focus(&self.root_focus, cx);
        if matches!(self.active.ui.screen, Screen::RemotePending(_)) {
            self.connect_pending_remote_tab(window, cx);
        }
        self.schedule_tabs_save(cx);
        cx.notify();
    }

    /// Closes the active tab (Ctrl+W / tab close button); the last tab closes
    /// the window after disconnecting.
    pub(crate) fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_tab;
        self.close_tab(id, window, cx);
    }

    /// Requests closing `id`: when the tab still has running remote consoles
    /// the unified close relay shows a confirmation first; the confirmed
    /// action runs through [`Self::close_tab_now`].
    pub(crate) fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.iter().any(|entry| entry.id == id) {
            return;
        }
        if !self.guard_close(CloseIntent::Tab(id), cx) {
            return;
        }
        self.close_tab_now(id, window, cx);
    }

    /// Closes `id` immediately (no confirmation): disconnects its session and
    /// drops its services and state. Closing the active tab activates its
    /// right neighbour, else the left; closing the last tab closes the window.
    pub(crate) fn close_tab_now(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|entry| entry.id == id) else {
            return;
        };
        if self.tabs.len() == 1 {
            self.remember_window_geometry_now(window);
            self.skip_tabs_flush_on_drop = true;
            self.clear_saved_tabs();
            self.disconnect_all();
            window.remove_window();
            return;
        }
        if id == self.active_tab {
            let Some(remaining_index) = neighbor_index_after_close(self.tabs.len(), index) else {
                return;
            };
            let remaining: Vec<TabId> = self
                .tabs
                .iter()
                .filter(|entry| entry.id != id)
                .map(|entry| entry.id)
                .collect();
            let Some(new_active_id) = remaining.get(remaining_index).copied() else {
                return;
            };
            let Some(target_index) = self.tabs.iter().position(|entry| entry.id == new_active_id)
            else {
                return;
            };
            let Some(target_slot) = self.tabs[target_index].slot.take() else {
                return;
            };
            let closing_slot = std::mem::replace(&mut self.active, target_slot);
            closing_slot.ssh.disconnect();
            self.tabs[index].slot = Some(closing_slot);
            self.tabs.remove(index);
            self.active_tab = new_active_id;
            self.active.remote_ui.cancel_details_resize();
            window.focus(&self.root_focus, cx);
            if matches!(self.active.ui.screen, Screen::RemotePending(_)) {
                self.connect_pending_remote_tab(window, cx);
            }
            self.schedule_tabs_save(cx);
            cx.notify();
        } else {
            if let Some(slot) = self.tabs[index].slot.take() {
                slot.ssh.disconnect();
                drop(slot);
            }
            self.tabs.remove(index);
            self.schedule_tabs_save(cx);
            cx.notify();
        }
    }

    fn cycle_active_tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.tabs.len();
        if len <= 1 {
            return;
        }
        let current = self
            .tabs
            .iter()
            .position(|entry| entry.id == self.active_tab)
            .unwrap_or(0);
        let target = cycle_index(len, current, !backward);
        let id = self.tabs[target].id;
        self.activate_tab(id, window, cx);
    }

    fn shortcut_activate_tab(&mut self, digit: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = shortcut_index(self.tabs.len(), digit)
            && let Some(entry) = self.tabs.get(index)
        {
            let id = entry.id;
            self.activate_tab(id, window, cx);
        }
    }

    /// Global tab shortcuts (Ctrl+T, Ctrl+W, Ctrl+Tab / Ctrl+Shift+Tab,
    /// Ctrl+1…8, Ctrl+9). Returns `true` when handled. Modal layers and
    /// inline edits take precedence and suppress them.
    pub(crate) fn on_tab_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = event.keystroke.modifiers;
        if !m.control || m.alt || m.platform {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let is_tab_key = matches!(
            key,
            "t" | "w" | "tab" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
        );
        if !is_tab_key {
            return false;
        }
        if m.shift && key != "tab" {
            return false;
        }
        if self.tab_shortcuts_blocked() {
            return false;
        }
        match key {
            "t" => {
                self.new_tab_following_active(window, cx);
                true
            }
            "w" => {
                self.close_active_tab(window, cx);
                true
            }
            "tab" => {
                self.cycle_active_tab(m.shift, window, cx);
                true
            }
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                let digit = key.as_bytes()[0] - b'0';
                self.shortcut_activate_tab(digit, window, cx);
                true
            }
            _ => false,
        }
    }

    fn tab_shortcuts_blocked(&self) -> bool {
        TabShortcutGuards {
            menu_open: self.active.menu.is_some() || self.log_console.filter_menu_open,
            modal_open: self.active.dialog.is_some()
                || self.active.ui.host_key.is_some()
                || self.active.delete_confirm.is_some()
                || self.active.remote_delete.is_some()
                || self.active.paste_confirm.is_some(),
            font_picker_open: self.font_picker.is_some(),
            close_guard_open: self.pending_close_confirm.is_some(),
            transfer_conflict_open: self.active.transfer_snapshot.pending_conflict.is_some(),
            file_dialog_open: self.active.remote_ui.file_dialog_pending,
            inline_edit_active: self.active.remote.inline_edit.is_some()
                || self.active.remote_ui.inline_input.is_some()
                || self.active.remote.pending_new_folder.is_some()
                || self.active.remote.pending_new_file.is_some()
                || self.active.remote_ui.path_editing,
        }
        .any_open()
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
        let settings_button = h_flex()
            .id("settings-button")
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
                settings_view.update(cx, |this, cx| this.open_settings_tab(window, cx));
            })
            .tooltip(|window, cx| Tooltip::new("设置").build(window, cx))
            .child(
                render_icon(UiIcon::Settings, IconSlot::Custom(19.))
                    .text_color(rgb(if settings_active { PRIMARY } else { TAB_TEXT })),
            );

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
        MAX_TABS, TAB_ARC, TAB_ARC_BLOCK_SIZE, TAB_BAR_CONTROLS_WIDTH, TAB_BAR_HEIGHT,
        TAB_CLOSE_GAP, TAB_COMPACT_MIN_WIDTH, TAB_DOT_SIZE, TAB_HEIGHT, TAB_MAX_WIDTH,
        TAB_NARROW_CLOSE, TAB_NARROW_GAP, TAB_NARROW_PAD_LEFT, TAB_NARROW_PAD_RIGHT,
        TAB_NARROW_WIDTH, TAB_NEW_SIZE, TAB_NORMAL_CLOSE, TAB_NORMAL_GAP, TAB_NORMAL_PAD_LEFT,
        TAB_PLUS_SLOT_WIDTH, TAB_STRIP_LEFT_PADDING, TAB_TITLE_LINE_HEIGHT, TAB_TITLE_OFFSET,
        TAB_TOP_GAP, TabId, TabIndicator, TabShortcutGuards, crosses_midline, cycle_index,
        followed_profile, move_item, neighbor_index_after_close, plus_left, shortcut_index,
        tab_icon, tab_indicator, tab_left, tab_shows_close, tab_status_color, tab_title,
        tab_tooltip_lines, tab_width,
    };
    use crate::config::{AuthMethod, Profile, ProfileId, Settings};
    use crate::ssh::{ConnectedInfo, ConnectionState, HostKeyPrompt, HostKeyPromptKind};
    use crate::ui::files::RemoteBrowser;
    use crate::ui::icons::{IconSlot, UiIcon};
    use crate::ui::palette::{TAB_DOT_CONNECTED, TEXT_DISABLED, WARNING, nav_width};
    use crate::ui::state::{ConnectSource, ConnectionUi};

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

    fn demo_profile() -> Profile {
        Profile {
            id: ProfileId::from("tab-demo"),
            name: Some("linux-lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        }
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
    fn moving_a_tab_keeps_other_tabs_in_order() {
        let mut order = vec![TabId::new(1), TabId::new(2), TabId::new(3), TabId::new(4)];
        move_item(&mut order, 0, 2);
        assert_eq!(
            order,
            vec![TabId::new(2), TabId::new(3), TabId::new(1), TabId::new(4)]
        );
        move_item(&mut order, 3, 0);
        assert_eq!(
            order,
            vec![TabId::new(4), TabId::new(2), TabId::new(3), TabId::new(1)]
        );
        let before = order.clone();
        move_item(&mut order, 1, 1);
        move_item(&mut order, 9, 0);
        move_item(&mut order, 0, 9);
        assert_eq!(order, before);
    }

    #[test]
    fn reorder_crosses_the_midline_in_the_direction_of_travel() {
        // Forward: past the midpoint of the slot on the right (32..62 -> mid 47).
        assert!(!crosses_midline(0, 1, 40.0, 32.0, 30.0));
        assert!(crosses_midline(0, 1, 48.0, 32.0, 30.0));
        // Backward: left of the midpoint of the slot on the left.
        assert!(!crosses_midline(2, 1, 50.0, 32.0, 30.0));
        assert!(crosses_midline(2, 1, 46.0, 32.0, 30.0));
    }

    #[test]
    fn closing_active_prefers_right_neighbour_then_left() {
        assert_eq!(neighbor_index_after_close(3, 0), Some(0));
        assert_eq!(neighbor_index_after_close(3, 1), Some(1));
        assert_eq!(neighbor_index_after_close(3, 2), Some(1));
        assert_eq!(neighbor_index_after_close(1, 0), None);
        assert_eq!(neighbor_index_after_close(0, 0), None);
    }

    #[test]
    fn cycling_wraps_in_both_directions() {
        assert_eq!(cycle_index(3, 0, true), 1);
        assert_eq!(cycle_index(3, 2, true), 0);
        assert_eq!(cycle_index(3, 0, false), 2);
        assert_eq!(cycle_index(1, 0, true), 0);
    }

    #[test]
    fn digit_shortcuts_select_nth_and_last_tab() {
        assert_eq!(shortcut_index(5, 1), Some(0));
        assert_eq!(shortcut_index(5, 5), Some(4));
        assert_eq!(shortcut_index(5, 6), None);
        assert_eq!(shortcut_index(5, 9), Some(4));
        assert_eq!(shortcut_index(0, 9), None);
        assert_eq!(shortcut_index(5, 0), None);
    }

    #[test]
    fn tab_shortcuts_yield_to_overlays_conflicts_and_editing() {
        let blocked = [
            (
                "popup menu or log filter menu",
                TabShortcutGuards {
                    menu_open: true,
                    ..Default::default()
                },
            ),
            (
                "connection dialog, host key, delete or paste confirmation",
                TabShortcutGuards {
                    modal_open: true,
                    ..Default::default()
                },
            ),
            (
                "font picker",
                TabShortcutGuards {
                    font_picker_open: true,
                    ..Default::default()
                },
            ),
            (
                "close confirmation",
                TabShortcutGuards {
                    close_guard_open: true,
                    ..Default::default()
                },
            ),
            (
                "transfer conflict",
                TabShortcutGuards {
                    transfer_conflict_open: true,
                    ..Default::default()
                },
            ),
            (
                "native file dialog",
                TabShortcutGuards {
                    file_dialog_open: true,
                    ..Default::default()
                },
            ),
            (
                "inline edit or pending creation",
                TabShortcutGuards {
                    inline_edit_active: true,
                    ..Default::default()
                },
            ),
        ];
        for (name, guards) in blocked {
            assert!(guards.any_open(), "{name} must block tab shortcuts");
        }
        assert!(
            !TabShortcutGuards::default().any_open(),
            "ordinary tabs keep Ctrl+T/W, Ctrl+Tab and Ctrl+1..9"
        );
    }

    #[test]
    fn tab_limit_is_twelve() {
        assert_eq!(MAX_TABS, 12);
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
    fn new_tab_follows_only_a_connected_active_tab() {
        let profile = demo_profile();
        let mut ui = ConnectionUi::new();
        assert_eq!(followed_profile(&ui), None);

        assert!(ui.start_attempt(&profile, profile.display_name(), ConnectSource::Home));
        assert_eq!(followed_profile(&ui), None);

        ui.on_event(&crate::ssh::Event::Connected(ConnectedInfo {
            profile_id: profile.id.clone(),
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            home_dir: "/home/user".to_string(),
        }));
        assert_eq!(followed_profile(&ui), Some(profile.id.clone()));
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
        use crate::ui::state::{PendingRemote, Screen};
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
