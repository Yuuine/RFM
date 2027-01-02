//! Multi-tab window support: per-tab state (`TabSlot`), tab lifecycle and
//! ordering helpers.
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
use gpui_kit::*;

use crate::app::{AppShell, CloseIntent, DeleteConfirm, OpenMenu};
use crate::config::{MAX_SAVED_TABS, ProfileId, SavedTab, SavedTabs, SettingsStore};
use crate::logging::AppLog;
use crate::sftp::FsService;
use crate::ssh::{SshService, SshServiceConfig};
use crate::transfer::{TransferService, TransferSnapshot};
use crate::ui::activity::transfer::TransferUi;
use crate::ui::connection::dialog::ConnectDialog;
use crate::ui::connection::state::ConnectionUi;
use crate::ui::remote::files::RemoteBrowser;
use crate::ui::remote::search::SearchState;
use crate::ui::remote::{RemoteDeleteConfirm, RemoteUi};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;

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

/// Drag payload for reordering a tab in the top tab strip.
#[derive(Clone)]
pub(super) struct TabDrag {
    pub(super) id: TabId,
    pub(super) title: SharedString,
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
    pub(crate) paste_confirm: Option<crate::ui::remote::clipboard::PasteConfirm>,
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
    pub(super) fn set_tab_hovered(&mut self, id: TabId, hovered: bool, cx: &mut Context<Self>) {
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
    pub(super) fn on_tab_drag_move(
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
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_TABS, TabId, crosses_midline, followed_profile, move_item, neighbor_index_after_close,
    };
    use crate::ssh::ConnectedInfo;
    use crate::ui::connection::state::{ConnectSource, ConnectionUi};
    use crate::ui::shell::test_support::demo_profile;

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
    fn tab_limit_is_twelve() {
        assert_eq!(MAX_TABS, 12);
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
}
