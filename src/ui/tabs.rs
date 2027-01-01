//! Multi-tab window support: per-tab state (`TabSlot`), tab order helpers and
//! the 40 px title/tab bar.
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
use gpui_kit::component::{Icon, IconName, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, CloseIntent, DeleteConfirm, OpenMenu};
use crate::assets::ExtraIcon;
use crate::config::{MAX_SAVED_TABS, ProfileId, SavedTab, SavedTabs, SettingsStore};
use crate::logging::AppLog;
use crate::sftp::FsService;
use crate::ssh::{ConnectionState, SshService, SshServiceConfig};
use crate::transfer::{TransferService, TransferSnapshot};
use crate::ui::connect_dialog::ConnectDialog;
use crate::ui::files::RemoteBrowser;
use crate::ui::font_scale::font_px;
use crate::ui::palette::*;
use crate::ui::remote::{RemoteDeleteConfirm, RemoteUi};
use crate::ui::search::SearchState;
use crate::ui::state::{ConnectionUi, Screen, ToastKind};
use crate::ui::transfer::TransferUi;
use crate::ui::widgets::{app_icon_logo, dot};

/// Height of the title/tab bar row (row 1 of the window).
pub(crate) const TAB_BAR_HEIGHT: f32 = 46.0;
/// Height of one tab inside the bar.
const TAB_HEIGHT: f32 = 34.0;
/// Hard minimum width a tab can shrink to. Tabs keep their preferred 200 px
/// width while space allows (≈112 px with eight tabs) and compress further
/// above eight so up to [`MAX_TABS`] tabs stay visible without horizontal
/// scrolling.
const TAB_COMPACT_MIN_WIDTH: f32 = 72.0;
/// Width taken by the 40 px bar's non-tab chrome: 12 px left padding,
/// 3 × 34 px native window controls, 24 px app mark and an 8 px gap.
const TAB_BAR_CHROME_WIDTH: f32 = 188.0;
/// Width taken inside the tab strip by the `+` button (28 px), its 6 px left
/// margin and the 2 px strip gap.
const TAB_PLUS_SLOT_WIDTH: f32 = 36.0;
/// Width of one tab at the current window width: 200 px when few tabs are
/// open, shrinking down to the compact minimum so 12 tabs fit without
/// horizontal scrolling.
pub(crate) fn tab_width(viewport_width: f32, tab_count: usize) -> f32 {
    if tab_count == 0 {
        return TAB_MAX_WIDTH;
    }
    let gaps = 2.0 * (tab_count.saturating_sub(1)) as f32;
    let available = viewport_width - TAB_BAR_CHROME_WIDTH - TAB_PLUS_SLOT_WIDTH - gaps;
    (available / tab_count as f32).clamp(TAB_COMPACT_MIN_WIDTH, TAB_MAX_WIDTH)
}
/// Preferred (maximum) width of one tab.
pub(crate) const TAB_MAX_WIDTH: f32 = 200.0;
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

/// Status shown by the tab's leading indicator.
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

/// Tooltip lines for a tab: `host:port` plus the current path (or connection
/// progress / host-key wait state). Empty for an idle home tab.
pub(crate) fn tab_tooltip_lines(ui: &ConnectionUi, remote: &RemoteBrowser) -> Vec<String> {
    match &ui.screen {
        Screen::Remote(session) => {
            let mut lines = vec![format!("{}:{}", session.host, session.port)];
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
                pending.endpoint.clone(),
                if ui.host_key.is_some() {
                    "等待确认主机指纹…".to_string()
                } else {
                    pending.progress_label().to_string()
                },
            ],
            None => Vec::new(),
        },
        Screen::RemotePending(pending) => vec![pending.endpoint.clone(), "待连接".to_string()],
        Screen::Settings | Screen::WhatsNew => Vec::new(),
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
        // Escape the old tab's focused input so key events reach the root.
        window.focus(&self.root_focus, cx);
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
        self.active.menu.is_some()
            || self.active.dialog.is_some()
            || self.active.ui.host_key.is_some()
            || self.pending_close_confirm.is_some()
            || self.active.delete_confirm.is_some()
            || self.active.remote_delete.is_some()
            || self.active.remote.inline_edit.is_some()
            || self.active.remote_ui.path_editing
    }

    /// Top row of the window: app mark, the tab strip and the `+` button
    /// inside a 40 px `TitleBar` (which keeps the native window controls on
    /// the right and empty-space dragging / double-click maximize).
    pub(crate) fn render_tab_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let active_id = self.active_tab;
        let tab_width = tab_width(f32::from(window.viewport_size().width), self.tabs.len());
        let dragged_id = self.tab_drag.as_ref().map(|drag| drag.id);
        let tabs: Vec<AnyElement> = self
            .tabs
            .iter()
            .filter_map(|entry| {
                let slot = if entry.id == active_id {
                    &self.active
                } else {
                    entry.slot.as_ref()?
                };
                let compact = self.tabs.len() > 8;
                let lifted = dragged_id == Some(entry.id);
                let id = entry.id;
                Some(
                    div()
                        .id(format!("tab-slot-{}", id.raw()))
                        .relative()
                        .flex_shrink_0()
                        .w(px(tab_width))
                        .h(px(TAB_HEIGHT))
                        .on_drag_move(cx.listener(
                            move |this, event: &DragMoveEvent<TabDrag>, _window, cx| {
                                this.on_tab_drag_move(id, event, cx);
                            },
                        ))
                        .child(tab_element(id, slot, id == active_id, compact, lifted, cx))
                        .into_any_element(),
                )
            })
            .collect();

        let full = self.tabs_full();
        let mut plus = div()
            .id("tab-new")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .rounded(px(9.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        if full {
            plus = plus
                .text_color(rgb(TEXT_DISABLED))
                .tooltip(move |window, cx| {
                    Tooltip::new(format!("最多可打开 {MAX_TABS} 个标签页")).build(window, cx)
                })
                .child(
                    Icon::new(IconName::Plus)
                        .size(px(16.))
                        .text_color(rgb(TEXT_DISABLED)),
                );
        } else {
            let view_plus = view.clone();
            plus = plus
                .cursor_pointer()
                .text_color(rgb(TEXT_SECONDARY))
                .hover(|s| s.bg(rgb(0xE8F1FA)))
                .on_click(move |_, window, cx| {
                    view_plus.update(cx, |this, cx| {
                        this.new_tab_following_active(window, cx);
                    });
                })
                .tooltip(|window, cx| Tooltip::new("新建标签页 (Ctrl+T)").build(window, cx))
                .child(
                    Icon::new(IconName::Plus)
                        .size(px(16.))
                        .text_color(rgb(TEXT_SECONDARY)),
                );
        }

        let logo = app_icon_logo(24.);

        let settings_view = view.clone();
        let settings_active = matches!(self.active.ui.screen, Screen::Settings);
        let settings_button = h_flex()
            .id("settings-button")
            .size(px(32.))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(settings_active, |el| el.bg(rgb(0xDCE9F7)))
            .when(!settings_active, |el| {
                el.hover(|s| s.bg(rgb(0xE8F1FA)))
                    .active(|s| s.bg(rgb(0xDCE9F7)))
            })
            .on_click(move |_, window, cx| {
                settings_view.update(cx, |this, cx| this.open_settings_tab(window, cx));
            })
            .tooltip(|window, cx| Tooltip::new("设置").build(window, cx))
            .child(Icon::new(ExtraIcon::Settings).size(px(16.)).text_color(rgb(
                if settings_active {
                    PRIMARY
                } else {
                    TEXT_SECONDARY
                },
            )));

        TitleBar::new()
            .window_controls(false)
            .h(px(TAB_BAR_HEIGHT))
            .pl(px(12.))
            .pr(px(8.))
            .bg(rgb(BAR_BG))
            .border_color(rgb(BAR_BG))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(px(8.))
                    .child(logo)
                    .child(
                        // Flex-1 so the strip is bounded by the window width:
                        // tabs shrink down to their compact minimum when many
                        // are open, and the space after `+` stays a drag area.
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .items_center()
                            .gap(px(2.))
                            .children(tabs)
                            .child(plus.ml(px(6.))),
                    ),
            )
            .child(settings_button)
            .child(window_control_buttons(window))
    }
}

/// Custom square window-control buttons (32×32, rounded 8) replacing the
/// built-in portrait controls. On Windows the native caption hit-test areas
/// handle the actions; other platforms use direct click handlers.
fn window_control_button(
    id: &'static str,
    icon: IconName,
    area: WindowControlArea,
    close: bool,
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
        .rounded(px(8.))
        .occlude()
        .text_color(rgb(TEXT_SECONDARY));
    let base = if close {
        base.hover(|s| s.bg(rgb(0xB3261A)).text_color(rgb(WHITE)))
            .active(|s| s.bg(rgb(0x9F2117)).text_color(rgb(WHITE)))
    } else {
        base.hover(|s| s.bg(rgb(0xE8F1FA)))
            .active(|s| s.bg(rgb(0xDCE9F7)))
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
    base.child(Icon::new(icon).size(px(14.)))
}

fn window_control_buttons(window: &Window) -> impl IntoElement {
    let maximize_icon = if window.is_maximized() {
        IconName::WindowRestore
    } else {
        IconName::WindowMaximize
    };
    h_flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(2.))
        .ml(px(4.))
        .child(window_control_button(
            "window-minimize",
            IconName::WindowMinimize,
            WindowControlArea::Min,
            false,
            |window| window.minimize_window(),
        ))
        .child(window_control_button(
            "window-maximize",
            maximize_icon,
            WindowControlArea::Max,
            false,
            |window| window.zoom_window(),
        ))
        .child(window_control_button(
            "window-close",
            IconName::WindowClose,
            WindowControlArea::Close,
            true,
            |window| window.remove_window(),
        ))
}

/// Renders one tab: indicator, title and close button.
fn tab_element(
    id: TabId,
    slot: &TabSlot,
    active: bool,
    compact: bool,
    lifted: bool,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let view = cx.entity();
    let title = tab_title(&slot.ui);
    let indicator = tab_indicator(&slot.ui);
    let tooltip_lines = tab_tooltip_lines(&slot.ui, &slot.remote);
    let group: SharedString = format!("rfm-tab-{}", id.raw()).into();

    let indicator_el: AnyElement = match indicator {
        TabIndicator::Home => Icon::new(ExtraIcon::House)
            .size(px(14.))
            .text_color(rgb(TEXT_SECONDARY))
            .into_any_element(),
        TabIndicator::Connected => dot(7., SUCCESS).into_any_element(),
        TabIndicator::Pending => dot(7., TEXT_DISABLED).into_any_element(),
        TabIndicator::Busy => dot(7., WARNING).into_any_element(),
        TabIndicator::Settings => Icon::new(ExtraIcon::Settings)
            .size(px(14.))
            .text_color(rgb(TEXT_SECONDARY))
            .into_any_element(),
        TabIndicator::WhatsNew => Icon::new(ExtraIcon::Info)
            .size(px(14.))
            .text_color(rgb(TEXT_SECONDARY))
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
        .gap(px(if compact { 4. } else { 7. }))
        .pl(px(if compact { 6. } else { 10. }))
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
        .child(div().flex().items_center().mt(px(2.)).child(indicator_el))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(13.))
                .line_height(font_px(16.))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active { TEXT } else { TEXT_SECONDARY }))
                .whitespace_nowrap()
                .truncate()
                .child(title.clone()),
        );

    let view_close = view.clone();
    let view_close_middle = view.clone();
    let close = h_flex()
        .id(format!("tab-close-{}", id.raw()))
        .size(px(if compact { 16. } else { 20. }))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(4.))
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
        .hover(|s| s.bg(rgb(0xDCE9F7)))
        .on_click(move |_, window, cx| {
            view_close.update(cx, |this, cx| this.close_tab(id, window, cx));
        })
        .child(
            Icon::new(ExtraIcon::X)
                .size(px(12.))
                .text_color(rgb(TEXT_SECONDARY)),
        )
        .when(!active, |el| el.invisible())
        .group_hover(group.clone(), |style| style.visible());

    let view_middle = view.clone();
    let view_drag = view.clone();
    let drag = TabDrag {
        id,
        title: title.clone().into(),
    };
    let mut tab = h_flex()
        .id(format!("rfm-tab-{}", id.raw()))
        .group(group)
        .w_full()
        .h(px(TAB_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .rounded(px(10.))
        .border_1()
        .pr(px(if compact { 4. } else { 6. }))
        .occlude()
        .when(active, |el| {
            el.bg(rgb(WHITE)).border_color(rgb(BORDER)).shadow_sm()
        })
        .when(!active, |el| {
            el.bg(rgb(0xE8EFF7))
                .border_color(rgb(0xDDE7F2))
                .hover(|s| s.bg(rgb(0xDCE8F5)).border_color(rgb(0xCEDCEC)))
        })
        .when(lifted, |el| el.invisible())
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
    tab.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_TABS, TabId, TabIndicator, crosses_midline, cycle_index, followed_profile, move_item,
        neighbor_index_after_close, shortcut_index, tab_indicator, tab_title, tab_tooltip_lines,
        tab_width,
    };
    use crate::config::{AuthMethod, Profile, ProfileId, Settings};
    use crate::ssh::{ConnectedInfo, ConnectionState, HostKeyPrompt, HostKeyPromptKind};
    use crate::ui::files::RemoteBrowser;
    use crate::ui::state::{ConnectSource, ConnectionUi};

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
    fn tab_limit_is_twelve() {
        assert_eq!(MAX_TABS, 12);
    }

    #[test]
    fn tab_width_stays_200_when_roomy_and_fits_twelve_tabs() {
        assert_eq!(tab_width(1120.0, 3), 200.0);
        let eight = tab_width(1120.0, 8);
        assert!((110.0..200.0).contains(&eight), "eight={eight}");
        let compact = tab_width(1120.0, MAX_TABS);
        assert!((72.0..112.0).contains(&compact), "compact={compact}");
        let total = compact * MAX_TABS as f32 + 2.0 * (MAX_TABS as f32 - 1.0);
        assert!(total <= 1120.0 - 188.0 - 36.0 + 0.01);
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
        assert!(tab_tooltip_lines(&ui, &browser).is_empty());

        assert!(ui.start_attempt(&profile, profile.display_name(), ConnectSource::Home));
        assert_eq!(tab_title(&ui), "linux-lab");
        assert_eq!(tab_indicator(&ui), TabIndicator::Busy);
        assert_eq!(
            tab_tooltip_lines(&ui, &browser),
            vec!["192.0.2.10:22".to_string(), "正在连接…".to_string()]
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
            vec!["192.0.2.10:22".to_string(), "/home/user".to_string()]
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
            vec!["192.0.2.10:22".to_string(), "待连接".to_string()]
        );
        assert_eq!(followed_profile(&ui), None);
    }
}
