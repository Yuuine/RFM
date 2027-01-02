//! Main-window root view and controller (M1b connection loop).
//!
//! `AppShell` owns the window-wide state (profile/settings stores, logger,
//! log console, toasts, tab list and the active tab slot). Each tab has its
//! own SSH/SFTP services and UI state: home list, new/edit connection
//! dialog, host-key modals (06 / 06b), delete confirmation, context menus
//! and remote-view shell; see `ui/shell/tabs.rs`.
//!
//! Threading: engine events are drained from a GPUI foreground timer
//! (`POLL_INTERVAL_MS`, ~25 ms) with `SshService::try_recv_event()` and folded
//! into the pure [`ConnectionUi`] state machine; the UI thread never blocks on
//! the network or the credential store. The native private-key picker runs
//! on a background thread. The window is closed and the session is
//! disconnected on exit.
//!
//! Module layout:
//! * `app.rs` — state, actions, event wiring, root render;
//! * `ui/connection/home.rs` — 01-home list and top bar;
//! * `ui/connection/dialog.rs` — 05a/05b dialog;
//! * `ui/connection/hostkey.rs` — 06/06b host-key modals;
//! * `ui/remote/mod.rs` — 02 remote-view shell;
//! * `ui/overlays/mod.rs` — toasts (11), context menus (13), delete confirm.
//!
//! `--automation-scenario <NAME>` (automation only, see `crate::launch`) feeds
//! the same state/event handlers with demo data (`192.0.2.x`, `linux-lab`,
//! `user`) so screenshots can cover states that normally need an SSH server.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::component::{TitleBar, v_flex};
use gpui_kit::*;

use crate::config::{
    AuthMethod, AuthMethodKind, DrawerPage, ListDensity, MAX_SAVED_TABS, Profile, ProfileId,
    ProfileStore, SavedTab, SettingsStore, StoreNotice, WindowGeometry, format_endpoint,
    system_clock,
};
use crate::credentials::{CredentialStore, KeyringCredentialStore, MemoryCredentialStore};
use crate::launch::{AppPaths, AutomationScenario};
use crate::logging::{AppLog, LogLevel, install_raw_log_bridge, raw_event};
use crate::sftp::{EntryKind, FsEntry, SearchHit};
use crate::ssh::{
    ConnectCredential, ConnectError, ConnectRequest, ConnectedInfo, ConnectionState,
    DisconnectReason, Event, HostKeyDecision, HostKeyPrompt, HostKeyPromptKind, ReconnectPhase,
    ReconnectSnapshot, SshServiceConfig,
};
use crate::theme::APP_NAME;
use crate::transfer::TransferEvent;
use crate::ui::activity::LogConsoleState;
use crate::ui::connection::dialog::DialogMode;
use crate::ui::connection::state::{
    ConnectSource, HomeConnectAction, UiSignal, home_connect_action, should_reopen_connect_dialog,
};
use crate::ui::remote::files::Breadcrumb;
use crate::ui::remote::search::{SearchScope, visible_hits};
use crate::ui::remote::{PinDragState, RemoteDeleteConfirm, RemoteToolbarAction};
use crate::ui::shell::notifications::{ToastKind, ToastQueue};
use crate::ui::shell::state::{PendingRemote, Screen};
use crate::ui::shell::tabs::{
    RestoredRemoteLocation, TabDragState, TabEntry, TabId, TabSlot, tab_title,
};
use crate::ui::style::palette::{
    BAR_BG, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, TEXT, WINDOW_HEIGHT, WINDOW_WIDTH,
};
use crate::ui::system::crash::CrashView;

/// Engine event / toast expiry poll interval on the UI thread.
const POLL_INTERVAL_MS: u64 = 25;

/// Quiet period after the last window bounds change before saving geometry.
const WINDOW_GEOMETRY_DEBOUNCE: Duration = Duration::from_millis(400);

/// Window options for the single application window.
///
/// Uses GPUI Kit's `TitleBar` (client-side decorations): the title bar owns
/// dragging, double-click maximize and the minimize/maximize/close buttons.
/// The native window title is still set for Alt+Tab, the taskbar and smoke
/// checks (`MainWindowTitle`).
pub fn window_options(cx: &mut App) -> WindowOptions {
    window_options_with_geometry(cx, None)
}

/// Main-window options; restores the persisted geometry when it is valid and
/// overlaps a visible display, otherwise centers 1120×720.
pub fn window_options_with_geometry(
    cx: &mut App,
    geometry: Option<WindowGeometry>,
) -> WindowOptions {
    let mut options = TitleBar::window_options();
    options.window_bounds = Some(
        geometry
            .and_then(|geometry| restored_window_bounds(cx, geometry))
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
                    cx,
                ))
            }),
    );
    options.titlebar = Some(TitlebarOptions {
        title: Some(APP_NAME.into()),
        ..TitleBar::title_bar_options()
    });
    options.window_min_size = Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT)));
    options
}

/// Restores a persisted window geometry if it is valid and still visible on
/// at least one display's usable area (otherwise `None` → centered default).
fn restored_window_bounds(cx: &mut App, geometry: WindowGeometry) -> Option<WindowBounds> {
    let geometry = geometry.sanitized()?;
    let screens: Vec<(f32, f32, f32, f32)> = cx
        .displays()
        .iter()
        .map(|display| {
            let bounds = display.visible_bounds();
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
        .collect();
    if !geometry.visible_on(&screens) {
        return None;
    }
    let bounds = Bounds::new(
        point(px(geometry.x), px(geometry.y)),
        size(px(geometry.width), px(geometry.height)),
    );
    Some(if geometry.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

/// Services opened from the resolved data paths before the window exists.
pub struct AppServices {
    store: ProfileStore,
    settings: SettingsStore,
    ssh_config: SshServiceConfig,
    log: AppLog,
    store_notice: Option<StoreNotice>,
    settings_notice: Option<StoreNotice>,
}

impl AppServices {
    /// Opens the profile store and starts the SSH engine.
    ///
    /// Production uses `%APPDATA%\RemoteFileManager` and the Windows
    /// Credential Manager; automation launches can redirect both through
    /// `AppPaths` (`--data-dir` / `RFM_DATA_DIR`) and an in-memory credential
    /// store (`--memory-credentials`). The engine config has the same
    /// defaults as `SshServiceConfig::with_default_paths()` but with the
    /// resolved paths and the same credential store as the profile store.
    pub fn open(paths: &AppPaths, memory_credentials: bool) -> std::result::Result<Self, String> {
        let clock = system_clock();
        let credentials: Arc<dyn CredentialStore> = if memory_credentials {
            Arc::new(MemoryCredentialStore::new())
        } else {
            Arc::new(KeyringCredentialStore::new())
        };
        let (store, store_notice) = ProfileStore::open(
            paths.profiles_path.clone(),
            credentials.clone(),
            clock.clone(),
        );
        let log = AppLog::new(paths.log_path.clone(), clock.clone());
        crate::logging::clear_stale_crash_metadata(&paths.log_path, std::process::id());
        #[cfg(not(test))]
        crate::logging::install_panic_hook(log.clone());
        install_raw_log_bridge(log.clone());
        let ssh_config =
            SshServiceConfig::new(paths.known_hosts_path.clone(), Some(paths.log_path.clone()))
                .with_clock(clock.clone())
                .with_credentials(credentials)
                .with_log(log.clone());
        let (settings, settings_notice) = SettingsStore::open(paths.settings_path.clone(), clock);
        Ok(Self {
            store,
            settings,
            ssh_config,
            log,
            store_notice,
            settings_notice,
        })
    }

    /// Shared application logger (used by the crash guard report path).
    pub fn log(&self) -> &AppLog {
        &self.log
    }

    /// Persisted main-window geometry, if any (read before the window opens).
    /// `None` when the user turned off "remember window position and size".
    pub fn window_geometry(&self) -> Option<WindowGeometry> {
        let settings = self.settings.settings();
        settings
            .remember_window_geometry
            .then_some(settings.window)
            .flatten()
    }
}

/// What a context menu belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuKind {
    /// A connection card on the home list.
    Profile(ProfileId),
    /// The remote view connection pill.
    Pill,
    /// A file row in the remote list (`path` = the right-clicked entry).
    FileRow { path: String },
    /// Empty area of the remote list.
    Blank,
    /// Dropdown opened by the remote toolbar's `新建 ▾` button.
    ToolbarNew,
    /// Dropdown opened by the remote toolbar's `上传 ▾` button.
    ToolbarUpload,
    /// Dropdown opened by the remote toolbar's `视图 ▾` button.
    ToolbarView,
    /// Omitted leading breadcrumbs opened by the remote path bar's `…`.
    BreadcrumbOverflow { items: Vec<Breadcrumb> },
}

/// Open context menu (window-space anchor, clamped when rendered).
#[derive(Clone, Debug)]
pub(crate) struct OpenMenu {
    pub(crate) kind: MenuKind,
    pub(crate) x: Pixels,
    pub(crate) y: Pixels,
    /// Keyboard-highlighted row for toolbar dropdowns that support arrow
    /// navigation ([`MenuKind::ToolbarNew`], [`MenuKind::ToolbarUpload`],
    /// [`MenuKind::ToolbarView`]).
    pub(crate) highlight: usize,
}

/// Actions offered by the context menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuAction {
    /// Profile: connect.
    Connect,
    /// Profile: edit in the dialog.
    Edit,
    /// Profile: duplicate (no credentials copied).
    Duplicate,
    /// Profile: ask for confirmation, then delete (+ credentials).
    Delete,
    /// Pill: open the Home page connection list.
    NewConnection,
    /// Pill: disconnect the active session.
    Disconnect,
    /// Remote file row: open the native download-directory picker.
    DownloadTo,
    /// Remote folder row / blank area: pin or unpin the folder to the
    /// sidebar 快捷访问 section.
    TogglePinFolder,
    /// Remote file row: copy the selected remote path(s).
    CopyRemotePath,
    /// Remote file row: inline rename.
    RenameFile,
    /// Remote file row: delete with confirmation.
    DeleteFiles,
    /// Remote list blank area: upload files.
    UploadFile,
    /// Remote list blank area: upload a folder.
    UploadFolder,
    /// Remote list blank area: paste files/folders from the Windows clipboard.
    PasteFromClipboard,
    /// Remote folder row: paste clipboard files into the right-clicked folder.
    PasteToFolder,
    /// Remote list blank area / toolbar `新建 ▾`: create a new folder.
    NewFolder,
    /// Toolbar `新建 ▾` / blank area: create a new empty file.
    NewFile,
    /// Remote list blank area: refresh the directory.
    RefreshRemote,
    /// Toolbar `视图 ▾`: toggle the display of hidden files.
    ToggleShowHidden,
    /// Toolbar `视图 ▾`: toggle the 权限 column.
    TogglePermissionColumn,
    /// Toolbar `视图 ▾`: switch the remote list row density.
    SetListDensity(ListDensity),
    /// Breadcrumb overflow: navigate to the omitted crumb at `index`.
    NavigateBreadcrumb(usize),
}

/// What a pending close confirmation will do once accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseIntent {
    /// Close one tab (active or background).
    Tab(TabId),
    /// The tab selected at the time of the request.
    Disconnect(TabId),
    /// Close the application window (title-bar X / Alt+F4).
    Window,
    /// Installed build only: the installer will quit the whole application.
    InstallUpdate,
}

/// Pending confirmation before an action that ends running remote consoles
/// (and, for disconnects or updates, unfinished transfers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingCloseConfirm {
    pub(crate) intent: CloseIntent,
    /// Running remote consoles that will be ended.
    pub(crate) consoles: usize,
    /// Unfinished transfer tasks that will be stopped (disconnect or update).
    pub(crate) transfers: usize,
    /// Title of the tab being closed (`Tab` intent only).
    pub(crate) tab_title: Option<String>,
}

impl CloseIntent {
    /// One entry per tab, including the active tab exactly once.
    pub(crate) fn confirmation(
        self,
        activity: impl IntoIterator<Item = (TabId, usize, usize)>,
    ) -> Option<PendingCloseConfirm> {
        let mut consoles = 0;
        let mut transfers = 0;
        for (id, running, unfinished) in activity {
            if matches!(self, Self::Tab(target) | Self::Disconnect(target) if target != id) {
                continue;
            }
            consoles += running;
            if matches!(self, Self::Disconnect(_) | Self::InstallUpdate) {
                transfers += unfinished;
            }
        }
        (consoles != 0 || transfers != 0).then_some(PendingCloseConfirm {
            intent: self,
            consoles,
            transfers,
            tab_title: None,
        })
    }
}

/// Pending delete confirmation.
#[derive(Clone, Debug)]
pub(crate) struct DeleteConfirm {
    pub(crate) profile_id: ProfileId,
    pub(crate) display_name: String,
}

/// Layers that must keep Ctrl+J for themselves on Home / Settings: focused
/// text inputs, menus, modal dialogs, the font picker, close guard, transfer
/// conflict and inline edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NonRemoteShortcutGuards {
    input_focused: bool,
    menu_open: bool,
    modal_open: bool,
    font_picker_open: bool,
    close_guard_open: bool,
    transfer_conflict_open: bool,
    inline_edit_active: bool,
}

impl NonRemoteShortcutGuards {
    fn any_open(self) -> bool {
        self.input_focused
            || self.menu_open
            || self.modal_open
            || self.font_picker_open
            || self.close_guard_open
            || self.transfer_conflict_open
            || self.inline_edit_active
    }
}

/// Pure routing for the non-remote drawer shortcut: only exact Ctrl+J on
/// Home / Settings without an open layer resolves to the Transfer page, which
/// is then passed to `toggle_drawer_page` (closed opens, Log switches,
/// Transfer collapses).
fn non_remote_drawer_shortcut(
    screen: &Screen,
    key: &str,
    modifiers: &Modifiers,
    guards: NonRemoteShortcutGuards,
) -> Option<DrawerPage> {
    if !matches!(screen, Screen::Home | Screen::Settings) || guards.any_open() {
        return None;
    }
    let ctrl_only = modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function;
    (ctrl_only && key.eq_ignore_ascii_case("j")).then_some(DrawerPage::Transfer)
}

/// Tail-edge deadline for persisting pending window geometry, checked by the
/// existing foreground poll task.
#[derive(Debug, Default)]
struct WindowGeometryDebounce {
    due: Option<Instant>,
}

impl WindowGeometryDebounce {
    fn schedule(&mut self, now: Instant) {
        self.due = Some(now + WINDOW_GEOMETRY_DEBOUNCE);
    }

    fn is_scheduled(&self) -> bool {
        self.due.is_some()
    }

    fn take_if_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            true
        } else {
            false
        }
    }

    fn cancel(&mut self) {
        self.due = None;
    }
}

/// Root view of the single application window.
pub struct AppShell {
    pub(crate) store: ProfileStore,
    /// User preferences (`settings.json`), shared by all tabs.
    pub(crate) settings: SettingsStore,
    /// Shared application logger (file + in-memory console buffer).
    pub(crate) log: AppLog,
    /// Bottom status-bar log console drawer state (global).
    pub(crate) log_console: LogConsoleState,
    /// Toasts (bottom-right), drained by the poll timer.
    pub(crate) toasts: ToastQueue,
    /// All open tabs in display order. The active tab's slot lives in
    /// `active`, so its entry has `slot: None`.
    pub(crate) tabs: Vec<TabEntry>,
    /// Id of the tab whose slot is stored in `active`.
    pub(crate) active_tab: TabId,
    /// Active top-tab drag (lifted tab, pre-drag order, per-frame swap lock).
    pub(crate) tab_drag: Option<TabDragState>,
    /// Active 快捷访问 pin drag (lifted path, working order, swap lock).
    pub(crate) pin_drag: Option<PinDragState>,
    /// State and services of the active tab.
    pub(crate) active: TabSlot,
    /// Id source for newly created tabs.
    pub(crate) next_tab_id: u64,
    /// Template used to create each tab's independent SSH service.
    pub(crate) ssh_config: SshServiceConfig,
    /// `true` while background tabs' engine events are drained through the
    /// temporarily swapped-in `active` slot; suppresses focus changes.
    pub(crate) background_poll: bool,
    /// Last countdown second painted for the active reconnect banner, so the
    /// 25 ms poll loop only repaints when the visible countdown changes.
    pub(crate) last_reconnect_countdown: Option<u64>,
    /// Automation only: keep the injected demo transfer snapshot from being
    /// overwritten by the idle worker's initial `Snapshot` event.
    pub(crate) demo_transfer_locked: bool,
    /// Automation only (`crash-error`): the error page rendered in place of
    /// the main UI (same view the crash guard shows).
    pub(crate) crash_view: Option<Entity<CrashView>>,
    /// Selected category on the settings tab page.
    pub(crate) settings_section: crate::ui::settings::SettingsSection,
    /// Content displayed in the 新功能 tab.
    pub(crate) whats_new_content: crate::ui::settings::whats_new::WhatsNewContent,
    /// Effective UI/monospace font families and installed preset flags.
    pub(crate) fonts: crate::theme::FontState,
    /// Open font picker dialog, if any.
    pub(crate) font_picker: Option<crate::ui::settings::font_picker::FontPickerKind>,
    /// In-app update state (global across tabs; shown in Settings → 关于与更新).
    pub(crate) update_state: crate::update::UpdateState,
    /// Whether the current executable belongs to the Inno Setup installation.
    pub(crate) update_install_mode: crate::update::InstallMode,
    /// One confirmation for tab, disconnect, window and installation requests.
    pub(crate) close_cancel_focus: FocusHandle,
    pub(crate) pending_close_confirm: Option<PendingCloseConfirm>,
    /// Focus the confirmation's cancel button on the next frame.
    pub(crate) close_confirm_focus_pending: bool,
    /// Receiver for background update worker events.
    pub(crate) update_rx: Option<std::sync::mpsc::Receiver<crate::update::UpdateEvent>>,
    /// Cancellation flag for the current update download.
    pub(crate) update_cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Network transport used for update checks/downloads (fake in tests).
    pub(crate) update_fetcher: Arc<dyn crate::update::Fetcher>,
    /// Keyboard focus targets for the settings switches (Tab / Enter / Space).
    pub(crate) settings_show_hidden_focus: FocusHandle,
    pub(crate) settings_remember_focus: FocusHandle,
    pub(crate) settings_remember_tabs_focus: FocusHandle,
    pub(crate) settings_show_permission_focus: FocusHandle,
    pub(crate) settings_show_whats_new_focus: FocusHandle,
    /// Latest observed window geometry waiting for the debounce timer.
    pub(crate) window_geometry_pending: Option<WindowGeometry>,
    /// Tail-edge deadline for persisting the pending geometry.
    window_geometry_debounce: WindowGeometryDebounce,
    /// Debounce timer for persisting the open tabs / active tab.
    pub(crate) tabs_save_task: Option<Task<()>>,
    /// Set when closing the last tab already cleared the saved tab state, so
    /// `Drop` must not write the closing tab back.
    pub(crate) skip_tabs_flush_on_drop: bool,
    /// Keeps the window-bounds observer subscription alive.
    _window_bounds_subscription: Option<Subscription>,
    /// Root focus target: focused whenever no text input owns focus (e.g. a
    /// context menu is open) so the root Esc handler still receives keys.
    pub(crate) root_focus: FocusHandle,
    /// Engine event polling task.
    _poll_task: Option<Task<()>>,
    /// Keeps the `--exit-after-ms` smoke timer alive for the view's lifetime.
    _exit_task: Option<Task<()>>,
}

impl AppShell {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        services: AppServices,
        exit_after_ms: Option<u64>,
        scenario: Option<AutomationScenario>,
        recovery_confirmed: bool,
    ) -> Self {
        let AppServices {
            store,
            settings,
            ssh_config,
            log,
            store_notice,
            settings_notice,
        } = services;
        crate::ui::style::font_scale::set_level(settings.settings().font_level);
        crate::theme::apply_font_scale(cx);
        let fonts = crate::theme::resolve_fonts(
            cx,
            settings.settings().ui_font_family.as_deref(),
            settings.settings().mono_font_family.as_deref(),
        );
        crate::theme::apply_font_families(cx, &fonts.ui_family, &fonts.mono_family);
        let root_focus = cx.focus_handle();

        // Engine and file-operation events (and toast expiry) are polled on a
        // foreground timer; the UI thread never blocks on the network. The same
        // tick checks the window-geometry debounce deadline.
        let poll_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(POLL_INTERVAL_MS))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.poll_window_geometry();
                        this.poll_engine(window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        // Smoke-test / screenshot hook only; no UI is shown for it.
        let exit_task = exit_after_ms.map(|ms| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.disconnect_for_exit();
                    cx.quit();
                });
            })
        });

        // Restore the saved tab list (unless an automation scenario drives a
        // fixed demo state). Invalid/deleted-profile tabs are dropped.
        let saved_tabs = if scenario.is_some() || !settings.settings().remember_tabs {
            None
        } else {
            settings.settings().tabs.clone()
        };
        let mut initial_slots: Vec<TabSlot> = Vec::new();
        let mut restored_active = 0usize;
        let mut restored_section = crate::ui::settings::SettingsSection::General;
        let mut restored_whats_new = crate::ui::settings::whats_new::WhatsNewContent::default();
        let mut next_id: u64 = 1;
        let mut seen_settings = false;
        let mut seen_whats_new = false;
        if let Some(saved) = saved_tabs {
            let desired_active = saved.active;
            for (source_index, tab) in saved.items.into_iter().enumerate() {
                if initial_slots.len() >= MAX_SAVED_TABS {
                    break;
                }
                let mut slot = match tab {
                    SavedTab::Home => {
                        let id = TabId::new(next_id);
                        match TabSlot::create(id, window, cx, &settings, &ssh_config, &log) {
                            Ok(mut slot) => {
                                next_id += 1;
                                slot.id = id;
                                slot
                            }
                            Err(_) => continue,
                        }
                    }
                    SavedTab::Remote {
                        profile_id,
                        path,
                        back,
                        forward,
                    } => {
                        let profile_id = ProfileId::from_string(profile_id);
                        let Some(profile) = store.get(&profile_id) else {
                            continue;
                        };
                        let id = TabId::new(next_id);
                        let mut slot =
                            match TabSlot::create(id, window, cx, &settings, &ssh_config, &log) {
                                Ok(slot) => {
                                    next_id += 1;
                                    slot
                                }
                                Err(_) => continue,
                            };
                        slot.ui.screen = Screen::RemotePending(PendingRemote {
                            profile_id: profile_id.clone(),
                            display_name: profile.display_name(),
                            endpoint: format_endpoint(&profile.host, profile.port),
                        });
                        let path = if path.is_empty() {
                            None
                        } else {
                            Some(crate::sftp::normalize_remote(&path))
                        };
                        let back = back
                            .into_iter()
                            .map(|entry| crate::sftp::normalize_remote(&entry))
                            .collect();
                        let forward = forward
                            .into_iter()
                            .map(|entry| crate::sftp::normalize_remote(&entry))
                            .collect();
                        slot.restored_remote = Some(RestoredRemoteLocation {
                            path,
                            back,
                            forward,
                        });
                        slot
                    }
                    SavedTab::Settings { section } => {
                        if seen_settings {
                            continue;
                        }
                        seen_settings = true;
                        restored_section = crate::ui::settings::settings_section_from_key(&section);
                        let id = TabId::new(next_id);
                        let mut slot =
                            match TabSlot::create(id, window, cx, &settings, &ssh_config, &log) {
                                Ok(slot) => {
                                    next_id += 1;
                                    slot
                                }
                                Err(_) => continue,
                            };
                        slot.ui.screen = Screen::Settings;
                        slot
                    }
                    SavedTab::WhatsNew {
                        version,
                        published_at,
                        notes,
                    } => {
                        if seen_whats_new {
                            continue;
                        }
                        seen_whats_new = true;
                        restored_whats_new = crate::ui::settings::whats_new::WhatsNewContent {
                            version: if version.is_empty() {
                                env!("CARGO_PKG_VERSION").to_string()
                            } else {
                                version
                            },
                            published_at,
                            notes,
                        };
                        let id = TabId::new(next_id);
                        let mut slot =
                            match TabSlot::create(id, window, cx, &settings, &ssh_config, &log) {
                                Ok(slot) => {
                                    next_id += 1;
                                    slot
                                }
                                Err(_) => continue,
                            };
                        slot.ui.screen = Screen::WhatsNew;
                        slot
                    }
                };
                // keep borrow checker happy: slot is moved below
                let _ = &mut slot;
                initial_slots.push(slot);
                if source_index <= desired_active {
                    restored_active = initial_slots.len() - 1;
                }
            }
        }
        if initial_slots.is_empty() {
            let id = TabId::new(next_id);
            let mut slot = TabSlot::create(id, window, cx, &settings, &ssh_config, &log)
                .unwrap_or_else(|message| panic!("{message}"));
            slot.id = id;
            next_id += 1;
            initial_slots.push(slot);
            restored_active = 0;
            restored_section = crate::ui::settings::SettingsSection::General;
            restored_whats_new = crate::ui::settings::whats_new::WhatsNewContent::default();
        }
        let restored_active = restored_active.min(initial_slots.len() - 1);
        let mut active_slot = None;
        let mut tabs: Vec<TabEntry> = Vec::with_capacity(initial_slots.len());
        for (index, slot) in initial_slots.into_iter().enumerate() {
            let id = slot.id;
            if index == restored_active {
                active_slot = Some(slot);
                tabs.push(TabEntry { id, slot: None });
            } else {
                tabs.push(TabEntry {
                    id,
                    slot: Some(slot),
                });
            }
        }
        let active = active_slot.expect("restored active tab slot");
        let active_tab = active.id;
        let log_console = LogConsoleState::new(&settings);
        let mut this = Self {
            store,
            settings,
            log,
            log_console,
            toasts: ToastQueue::new(),
            tabs,
            active_tab,
            tab_drag: None,
            pin_drag: None,
            active,
            next_tab_id: next_id,
            ssh_config,
            background_poll: false,
            last_reconnect_countdown: None,
            demo_transfer_locked: false,
            crash_view: None,
            settings_section: restored_section,
            whats_new_content: restored_whats_new,
            fonts,
            font_picker: None,
            update_state: crate::update::UpdateState::Idle,
            update_install_mode: crate::update::install::detect_install_mode(),
            close_cancel_focus: cx.focus_handle(),
            pending_close_confirm: None,
            close_confirm_focus_pending: false,
            update_rx: None,
            update_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_fetcher: Arc::new(crate::update::WinHttpFetcher),
            settings_show_hidden_focus: cx.focus_handle().tab_stop(true),
            settings_remember_focus: cx.focus_handle().tab_stop(true),
            settings_remember_tabs_focus: cx.focus_handle().tab_stop(true),
            settings_show_permission_focus: cx.focus_handle().tab_stop(true),
            settings_show_whats_new_focus: cx.focus_handle().tab_stop(true),
            window_geometry_pending: None,
            window_geometry_debounce: WindowGeometryDebounce::default(),
            tabs_save_task: None,
            skip_tabs_flush_on_drop: false,
            _window_bounds_subscription: None,
            root_focus,
            _poll_task: Some(poll_task),
            _exit_task: exit_task,
        };

        // A corrupt profiles.json was backed up and replaced: tell the user
        // once (US-106 AC3).
        if let Some(notice) = store_notice {
            let backup = notice
                .backup_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            this.log_event(
                LogLevel::Warn,
                "config",
                raw_event(
                    "config_recovered",
                    &[("file", "profiles.json"), ("backup", &backup)],
                ),
            );
            if !recovery_confirmed {
                this.toasts
                    .push(ToastKind::Warning, notice.message, Instant::now());
            }
        }
        if let Some(notice) = settings_notice {
            let backup = notice
                .backup_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            this.log_event(
                LogLevel::Warn,
                "config",
                raw_event(
                    "config_recovered",
                    &[("file", "settings.json"), ("backup", &backup)],
                ),
            );
            if !recovery_confirmed {
                this.toasts
                    .push(ToastKind::Warning, notice.message, Instant::now());
            }
        }
        // Persist window position/size/maximized state with a ~400 ms debounce.
        this._window_bounds_subscription =
            Some(cx.observe_window_bounds(window, |this, window, cx| {
                this.on_window_bounds_changed(window, cx)
            }));
        this.log_event(
            LogLevel::Info,
            "app",
            raw_event("app_started", &[("version", env!("CARGO_PKG_VERSION"))]),
        );
        // Window close (title-bar X / Alt+F4) goes through the unified close
        // relay so running remote consoles are confirmed first.
        let close_view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            close_view
                .update(cx, |this, cx| this.guard_close(CloseIntent::Window, cx))
                .unwrap_or(true)
        });
        this.handle_startup_whats_new(window, cx);
        if matches!(this.active.ui.screen, Screen::RemotePending(_)) {
            this.connect_pending_remote_tab(window, cx);
        }

        if let Some(scenario) = scenario {
            this.apply_scenario(scenario, window, cx);
        }
        this
    }

    // -- window geometry ---------------------------------------------------

    fn capture_window_geometry(window: &Window) -> Option<WindowGeometry> {
        let bounds = window.window_bounds().get_bounds();
        WindowGeometry {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized: window.is_maximized(),
        }
        .sanitized()
    }

    /// Window bounds changed (move/resize/maximize): remember the latest
    /// exact value and persist it after a short trailing debounce (checked by
    /// the foreground poll task) so dragging does not write on every frame.
    pub(crate) fn on_window_bounds_changed(
        &mut self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if !self.settings.settings().remember_window_geometry {
            return;
        }
        let Some(geometry) = Self::capture_window_geometry(window) else {
            return;
        };
        self.window_geometry_pending = Some(geometry);
        self.window_geometry_debounce.schedule(Instant::now());
    }

    /// Saves pending geometry once the 400 ms tail deadline has elapsed.
    /// Driven by the existing 25 ms foreground poll task; no-op when idle.
    fn poll_window_geometry(&mut self) {
        if !self.window_geometry_debounce.is_scheduled() {
            return;
        }
        if self.window_geometry_debounce.take_if_due(Instant::now()) {
            self.flush_window_geometry();
        }
    }

    /// Writes the pending geometry to `settings.json` if it changed.
    pub(crate) fn flush_window_geometry(&mut self) {
        if !self.settings.settings().remember_window_geometry {
            self.window_geometry_pending = None;
            return;
        }
        let Some(geometry) = self.window_geometry_pending.take() else {
            return;
        };
        if self.settings.settings().window == Some(geometry) {
            return;
        }
        let _ = self.settings.update(|settings| {
            settings.window = Some(geometry);
        });
    }

    /// Captures the current bounds and writes them immediately (last tab /
    /// window close) so a change made just before closing is not lost.
    pub(crate) fn remember_window_geometry_now(&mut self, window: &Window) {
        if !self.settings.settings().remember_window_geometry {
            return;
        }
        if let Some(geometry) = Self::capture_window_geometry(window) {
            self.window_geometry_pending = Some(geometry);
        }
        self.window_geometry_debounce.cancel();
        self.flush_window_geometry();
    }

    /// Turns "remember window position and size" on or off from the settings
    /// modal. Turning it on stores the current bounds right away; turning it
    /// off drops any pending write and clears the stored `window` so the next
    /// launch opens centered at the default 1120×720.
    pub(crate) fn toggle_remember_window_geometry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remember = !self.settings.settings().remember_window_geometry;
        if !remember {
            self.window_geometry_pending = None;
        }
        self.window_geometry_debounce.cancel();
        let geometry = if remember {
            Self::capture_window_geometry(window)
        } else {
            None
        };
        if let Err(error) = self.settings.update(|settings| {
            settings.remember_window_geometry = remember;
            settings.window = geometry;
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Turns "记住打开的标签页" on or off. Turning it on captures the current
    /// tab list immediately; turning it off clears the persisted `tabs`.
    pub(crate) fn toggle_remember_tabs(&mut self, cx: &mut Context<Self>) {
        let remember = !self.settings.settings().remember_tabs;
        if !remember {
            self.tabs_save_task = None;
        }
        let snapshot = remember.then(|| self.capture_saved_tabs());
        if let Err(error) = self.settings.update(|settings| {
            settings.remember_tabs = remember;
            settings.tabs = snapshot;
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Whether `path` is pinned for the active remote session's profile.
    pub(crate) fn is_pinned_remote_path(&self, path: &str) -> bool {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return false;
        };
        self.settings
            .settings()
            .pinned_paths
            .iter()
            .any(|entry| entry.profile_id == session.profile_id.as_str() && entry.path == path)
    }

    /// Pins or unpins a remote folder in the sidebar 快捷访问 section.
    pub(crate) fn toggle_pinned_remote_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        let mut path = path.trim().to_string();
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_string();
        }
        if !path.starts_with('/') {
            return;
        }
        let pinned = self
            .settings
            .settings()
            .pinned_paths
            .iter()
            .any(|entry| entry.profile_id == profile_id && entry.path == path);
        let result = self.settings.update(|settings| {
            if pinned {
                settings
                    .pinned_paths
                    .retain(|entry| !(entry.profile_id == profile_id && entry.path == path));
            } else {
                settings.pinned_paths.push(crate::config::PinnedRemotePath {
                    profile_id: profile_id.clone(),
                    path: path.clone(),
                });
            }
        });
        match result {
            Ok(()) => {
                let message = if pinned {
                    "已取消固定到快捷访问"
                } else {
                    "已固定到快捷访问"
                };
                self.toasts.push(
                    if pinned {
                        ToastKind::Info
                    } else {
                        ToastKind::Success
                    },
                    message,
                    Instant::now(),
                );
            }
            Err(error) => {
                self.toasts.push(
                    ToastKind::Warning,
                    format!("无法保存设置：{}", error.user_message()),
                    Instant::now(),
                );
            }
        }
        cx.notify();
    }

    /// Per-frame drag bookkeeping, called at the start of every render:
    /// resets the once-per-frame swap lock while a drag runs, and cancels a
    /// drag whose release never reached our mouse-up watcher (for example a
    /// release lost outside the window) by restoring the pre-drag order.
    fn frame_drags(&mut self, dragging: bool) {
        if !dragging {
            self.cancel_tab_drag();
            self.pin_drag = None;
            return;
        }
        if let Some(drag) = self.tab_drag.as_mut() {
            drag.moved = false;
        }
        if let Some(drag) = self.pin_drag.as_mut() {
            drag.moved = false;
        }
    }

    /// Left mouse-up while a tab or pin drag is active: keep the order
    /// reached during the drag and persist it once. Pinning/pin reorder state
    /// stays in memory until here, so dragging never writes `settings.json` on
    /// every swap.
    pub(crate) fn finish_drag_drop(&mut self, cx: &mut Context<Self>) {
        if self.tab_drag.is_some() {
            self.finish_tab_drag(cx);
        }
        if let Some(drag) = self.pin_drag.take()
            && drag.changed
            && let Err(error) = self.settings.update(|settings| {
                crate::config::apply_pinned_order(
                    &mut settings.pinned_paths,
                    &drag.profile_id,
                    &drag.order,
                );
            })
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
    }

    /// Global mouse-up watcher for drag reorder: commits the drag exactly
    /// once, wherever the pointer is released (no per-row drop hitboxes).
    fn render_drag_end_watch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tab_drag.is_none() && self.pin_drag.is_none() {
            return None;
        }
        let view = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, _cx| {
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        let _ = view.update(cx, |this, cx| {
                            this.finish_drag_drop(cx);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_0()
            .into_any_element(),
        )
    }

    /// Removes a pinned folder from the active profile's 快捷访问 list.
    pub(crate) fn remove_pinned_remote_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        let mut path = path.trim().to_string();
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_string();
        }
        if let Err(error) = self.settings.update(|settings| {
            settings
                .pinned_paths
                .retain(|entry| !(entry.profile_id == profile_id && entry.path == path));
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        } else {
            self.toasts.push(
                ToastKind::Info,
                "已取消固定到快捷访问".to_string(),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Changes the persisted UI font level (1..=5) and applies it live.
    pub(crate) fn set_font_level(&mut self, level: u8, cx: &mut Context<Self>) {
        let level = crate::config::clamp_font_level(level);
        if self.settings.settings().font_level == level {
            return;
        }
        if let Err(error) = self.settings.update(|settings| settings.font_level = level) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
            return;
        }
        crate::ui::style::font_scale::set_level(level);
        crate::theme::apply_font_scale(cx);
        cx.notify();
    }

    /// Shows or hides the 权限 column in the remote file list.
    pub(crate) fn toggle_show_permission_column(&mut self, cx: &mut Context<Self>) {
        let show = !self.settings.settings().show_permission_column;
        if let Err(error) = self
            .settings
            .update(|settings| settings.show_permission_column = show)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Switches the 权限 column between symbolic rwx and numeric octal.
    pub(crate) fn set_permission_format(
        &mut self,
        format: crate::config::PermissionFormat,
        cx: &mut Context<Self>,
    ) {
        if self.settings.settings().permission_format == format {
            return;
        }
        if let Err(error) = self
            .settings
            .update(|settings| settings.permission_format = format)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Changes the remote list row density, persists it immediately and
    /// repaints so the visible list refreshes at once.
    pub(crate) fn set_list_density(&mut self, density: ListDensity, cx: &mut Context<Self>) {
        let previous = self.settings.settings().list_density;
        if previous != density
            && let Err(error) = self
                .settings
                .update(|settings| settings.list_density = density)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        // `SettingsStore::update` only installs the new value after a
        // successful write, so anchor scrolling against the actual value.
        let applied = self.settings.settings().list_density;
        if applied != previous {
            self.remap_remote_scrolls_for_density(previous.row_height(), applied.row_height());
        }
        cx.notify();
    }

    /// Toggles the persisted "show what's new after update" preference.
    pub(crate) fn toggle_show_whats_new(&mut self, cx: &mut Context<Self>) {
        let show = !self.settings.settings().show_whats_new;
        if let Err(error) = self
            .settings
            .update(|settings| settings.show_whats_new = show)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    // -- engine events -----------------------------------------------------

    /// Drains queued engine / file-operation events for every tab, expires
    /// toasts and updates the delayed loading indicator (poll timer).
    fn poll_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        let active_id = self.active_tab;
        let ids: Vec<TabId> = self.tabs.iter().map(|entry| entry.id).collect();
        for id in ids {
            if id == active_id {
                changed |= self.drain_active_engine(window, cx);
                continue;
            }
            let Some(index) = self.tabs.iter().position(|entry| entry.id == id) else {
                continue;
            };
            let Some(mut slot) = self.tabs[index].slot.take() else {
                continue;
            };
            std::mem::swap(&mut self.active, &mut slot);
            self.background_poll = true;
            let tab_changed = self.drain_active_engine(window, cx);
            self.background_poll = false;
            std::mem::swap(&mut self.active, &mut slot);
            self.tabs[index].slot = Some(slot);
            changed |= tab_changed;
        }
        if self.toasts.expire(Instant::now()) {
            changed = true;
        }
        if self
            .active
            .remote_ui
            .tick_loading_indicator(&self.active.remote)
        {
            changed = true;
        }
        if self.poll_logs(cx) && self.log_console.open {
            changed = true;
        }
        if self.poll_update(cx) {
            changed = true;
        }
        let countdown =
            self.active
                .ui
                .reconnect
                .as_ref()
                .and_then(|snapshot| match snapshot.phase {
                    crate::ssh::ReconnectPhase::Waiting { next_retry_at } => {
                        Some(crate::ui::connection::state::reconnect_remaining_secs(
                            next_retry_at,
                            Instant::now(),
                        ))
                    }
                    crate::ssh::ReconnectPhase::Attempting => None,
                });
        if self.last_reconnect_countdown != countdown {
            if countdown.is_some() || self.last_reconnect_countdown.is_some() {
                changed = true;
            }
            self.last_reconnect_countdown = countdown;
        }
        if changed {
            cx.notify();
        }
    }

    /// Drains the SSH/SFTP events of the slot currently in `self.active`.
    fn drain_active_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        while let Some(event) = self.active.ssh.try_recv_event() {
            changed = true;
            self.handle_ssh_event(event, window, cx);
        }
        while let Some(event) = self.active.fs.try_recv_event() {
            changed = true;
            self.handle_fs_event(event, window, cx);
        }
        while let Some(event) = self.active.transfer.try_recv_event() {
            changed = true;
            match event {
                TransferEvent::Snapshot(snapshot) => {
                    if !self.demo_transfer_locked {
                        self.active.transfer_snapshot = snapshot;
                    }
                }
                TransferEvent::UploadCompleted { remote_dir } => {
                    if matches!(self.active.ui.screen, Screen::Remote(_))
                        && self.active.remote.path == remote_dir
                    {
                        self.request_refresh(cx);
                    }
                }
            }
        }
        if self
            .active
            .remote_ui
            .tick_loading_indicator(&self.active.remote)
        {
            changed = true;
        }
        changed
    }

    /// Folds one engine event into the UI state and applies the side effects
    /// (dialogs, toasts, `last_used_at`, screen switches).
    pub(crate) fn handle_ssh_event(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_prompt = matches!(event, Event::HostKeyPrompt(_));
        let was_reconnecting = self.active.ui.state == ConnectionState::Reconnecting;
        match &event {
            Event::Reconnect(_) => {
                if !was_reconnecting {
                    self.active.transfer.session_lost();
                }
            }
            Event::Disconnected(info) => {
                if was_reconnecting || !info.reason.is_unexpected() {
                    self.active.transfer.session_closed();
                } else {
                    self.active.transfer.session_lost();
                }
            }
            _ => {}
        }
        let signals = self.active.ui.on_event(&event);
        if let Event::ConsoleFailed(failure) = &event {
            self.toasts.push(
                ToastKind::Error,
                format!(
                    "无法打开远程终端「{}」：{}",
                    failure.title,
                    failure.error.user_message()
                ),
                Instant::now(),
            );
        }
        if is_prompt && self.active.ui.host_key.is_some() {
            self.active.hostkey_focus_pending = true;
        }
        for signal in signals {
            match signal {
                UiSignal::Connected(session) => {
                    self.active.follow_connecting = false;
                    if let Some(receiver) =
                        self.active.ssh.open_transfer_sftp(Duration::from_secs(10))
                    {
                        self.active
                            .transfer
                            .open_channel(session.profile_id.clone(), receiver);
                    }
                    // Remember the most recently connected profile for the
                    // home-list highlight (never auto-connected at startup).
                    let profile_id = session.profile_id.as_str().to_string();
                    let _ = self.settings.update(|settings| {
                        settings.last_profile_id = Some(profile_id);
                    });
                    // US-101: remember when the profile was last connected.
                    if self.store.get(&session.profile_id).is_some()
                        && let Err(error) = self.store.record_last_used(&session.profile_id)
                    {
                        self.toasts.push(
                            ToastKind::Error,
                            format!("无法更新上次连接时间：{}", error.user_message()),
                            Instant::now(),
                        );
                    }
                    self.active.dialog = None;
                    self.active.dialog_subscriptions.clear();
                    self.active.dialog_focus_pending = false;
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.begin_remote_session(&session, window, cx);
                }
                UiSignal::ConnectFailed { failure, source } => {
                    self.active.follow_connecting = false;
                    if should_reopen_connect_dialog(source, &failure.error) {
                        // A home attempt failed because a secret is missing or
                        // unusable (encrypted key without passphrase, stale
                        // passphrase, vanished saved credential): open the
                        // prefilled dialog with the reason in its banner. The
                        // open happens on the next render, which has a Window.
                        self.active.pending_connect_dialog =
                            Some((failure.profile_id.clone(), failure.user_message()));
                    } else {
                        match source {
                            ConnectSource::Dialog => {
                                // Stay in the dialog with every input preserved.
                                if let Some(dialog) = self.active.dialog.as_mut() {
                                    dialog.connecting = false;
                                    dialog.form_error = Some(failure.user_message());
                                } else {
                                    // The dialog was closed by switching tabs;
                                    // report the failure globally.
                                    self.toasts.push(
                                        ToastKind::Error,
                                        failure.user_message(),
                                        Instant::now(),
                                    );
                                }
                            }
                            ConnectSource::Home => {
                                self.toasts.push(
                                    ToastKind::Error,
                                    failure.user_message(),
                                    Instant::now(),
                                );
                            }
                        }
                    }
                }
                UiSignal::Disconnected { info } => {
                    self.active.follow_connecting = false;
                    // Passive end of a live session: back to home + reason.
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.end_remote_session(window, cx);
                    let kind = match &info.reason {
                        DisconnectReason::UserRequested
                        | DisconnectReason::ReplacedByNewConnection => ToastKind::Info,
                        DisconnectReason::Transport(_) => ToastKind::Error,
                        DisconnectReason::KeepaliveTimeout | DisconnectReason::Remote { .. } => {
                            ToastKind::Warning
                        }
                    };
                    self.toasts
                        .push(kind, info.reason.user_message(), Instant::now());
                }
                UiSignal::ReconnectStarted(_snapshot) => {
                    self.active.follow_connecting = false;
                    self.suspend_remote_session_for_reconnect(cx);
                }
                UiSignal::Reconnected(session) => {
                    self.active.follow_connecting = false;
                    if let Some(receiver) =
                        self.active.ssh.open_transfer_sftp(Duration::from_secs(10))
                    {
                        self.active
                            .transfer
                            .open_channel(session.profile_id.clone(), receiver);
                    }
                    self.active.dialog = None;
                    self.active.dialog_subscriptions.clear();
                    self.active.dialog_focus_pending = false;
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.restore_remote_session_after_reconnect(&session, window, cx);
                }
                UiSignal::ReconnectFailed { failure } => {
                    self.active.follow_connecting = false;
                    self.active.transfer.session_closed();
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.end_remote_session(window, cx);
                    let message = failure.user_message();
                    if should_reopen_connect_dialog(ConnectSource::Home, &failure.error) {
                        self.active.pending_connect_dialog =
                            Some((failure.profile_id.clone(), message));
                    } else {
                        self.toasts.push(ToastKind::Error, message, Instant::now());
                    }
                }
            }
        }
        self.schedule_tabs_save(cx);
        cx.notify();
    }

    // -- connection actions -------------------------------------------------

    /// Home "连接" / double-click / menu: connect directly when the matching
    /// secret is saved (`Saved`), try private keys without a saved passphrase
    /// directly (`PrivateKey { passphrase: None }`), and only open the
    /// prefilled dialog when a password is missing.
    pub(crate) fn connect_profile(
        &mut self,
        id: ProfileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.pending.is_some() {
            return;
        }
        let Some(profile) = self.store.get(&id).cloned() else {
            return;
        };
        self.active.menu = None;
        let action = home_connect_action(
            &profile,
            self.store.has_saved_password(&id),
            self.store.has_saved_passphrase(&id),
        );
        match action.direct_credential() {
            Some(credential) => {
                self.begin_connect(&profile, credential, ConnectSource::Home, cx);
            }
            None => {
                debug_assert_eq!(action, HomeConnectAction::OpenDialog);
                self.open_connect_dialog(DialogMode::Connect, Some(id), window, cx);
            }
        }
        cx.notify();
    }

    /// Marks the attempt in the UI state and hands it to the engine.
    pub(crate) fn begin_connect(
        &mut self,
        profile: &Profile,
        credential: ConnectCredential,
        source: ConnectSource,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .active
            .ui
            .start_attempt(profile, profile.display_name(), source)
        {
            return false;
        }
        let request = ConnectRequest::from_profile(profile, credential);
        if !self.active.ssh.connect(request) {
            self.active.ui.cancel_pending();
            let message = "无法启动连接：连接引擎不可用".to_string();
            self.log_event(
                LogLevel::Error,
                "ssh",
                raw_event(
                    "failed",
                    &[
                        ("host", &format_endpoint(&profile.host, profile.port)),
                        ("stage", "preparing"),
                        ("kind", "engine_unavailable"),
                    ],
                ),
            );
            match source {
                ConnectSource::Home => {
                    self.toasts.push(ToastKind::Error, message, Instant::now());
                }
                ConnectSource::Dialog => {
                    if let Some(dialog) = self.active.dialog.as_mut() {
                        dialog.connecting = false;
                        dialog.form_error = Some(message);
                    }
                }
            }
            cx.notify();
            return false;
        }
        cx.notify();
        true
    }

    /// Alias used by the dialog (same behaviour as [`Self::begin_connect`]).
    pub(crate) fn start_connect(
        &mut self,
        profile: &Profile,
        credential: ConnectCredential,
        source: ConnectSource,
        cx: &mut Context<Self>,
    ) -> bool {
        self.begin_connect(profile, credential, source, cx)
    }

    /// Answers the open host-key prompt and forwards the decision to the
    /// engine.
    pub(crate) fn answer_host_key(&mut self, decision: HostKeyDecision, cx: &mut Context<Self>) {
        if self.active.ui.answer_host_key(decision) {
            self.active.ssh.respond_host_key(decision);
            self.active.hostkey_focus_pending = false;
            cx.notify();
        }
    }

    // -- unified close relay -------------------------------------------------

    /// A second request must never overwrite the action being confirmed.
    pub(crate) fn guard_close(&mut self, intent: CloseIntent, cx: &mut Context<Self>) -> bool {
        if self.pending_close_confirm.is_some() {
            return false;
        }
        let slots = std::iter::once(&self.active)
            .chain(self.tabs.iter().filter_map(|entry| entry.slot.as_ref()));
        let mut title = None;
        let activity = slots.map(|slot| {
            if intent == CloseIntent::Tab(slot.id) {
                title = Some(tab_title(&slot.ui));
            }
            let unfinished = if intent == CloseIntent::InstallUpdate
                || intent == CloseIntent::Disconnect(slot.id)
            {
                slot.transfer_snapshot
                    .tasks
                    .iter()
                    .filter(|task| !task.status.is_finished())
                    .count()
            } else {
                0
            };
            (slot.id, slot.ssh.active_console_count(), unfinished)
        });
        let Some(mut confirm) = intent.confirmation(activity) else {
            return true;
        };
        confirm.tab_title = title;
        self.pending_close_confirm = Some(confirm);
        self.close_confirm_focus_pending = true;
        cx.notify();
        false
    }

    /// Confirms the unified close confirmation: dispatches to the pending
    /// action (close tab / disconnect / close window / install update).
    pub(crate) fn confirm_close_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.pending_close_confirm.take() else {
            return;
        };
        self.close_confirm_focus_pending = false;
        match confirm.intent {
            CloseIntent::Tab(id) => self.close_tab_now(id, window, cx),
            CloseIntent::Disconnect(id) => {
                if self.active_tab == id {
                    self.disconnect_now(cx);
                }
            }
            CloseIntent::InstallUpdate => self.begin_update_install(cx),
            CloseIntent::Window => {
                self.disconnect_all();
                window.remove_window();
                return;
            }
        }
        cx.notify();
    }

    /// Dismisses the unified close confirmation without doing anything.
    pub(crate) fn cancel_close_confirm(&mut self, cx: &mut Context<Self>) {
        self.pending_close_confirm = None;
        self.close_confirm_focus_pending = false;
        self.active.remote_ui.focus_root_pending = true;
        cx.notify();
    }

    /// User disconnect (pill menu 断开连接 / reconnect banner 断开): asks for
    /// confirmation when the tab has unfinished transfer tasks or running
    /// remote consoles, then closes the session (stopping those tasks, keeping
    /// `.rfmpart` files and ending the tab's console windows).
    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.active.menu = None;
        let connected = matches!(self.active.ui.screen, Screen::Remote(_))
            || self.active.ui.pending.is_some()
            || self.active.ui.reconnect.is_some();
        if !connected {
            cx.notify();
            return;
        }
        if !self.guard_close(CloseIntent::Disconnect(self.active_tab), cx) {
            return;
        }
        self.disconnect_now(cx);
    }

    /// Actually sends the disconnect command (no confirmation).
    fn disconnect_now(&mut self, cx: &mut Context<Self>) {
        if matches!(self.active.ui.screen, Screen::Remote(_))
            || self.active.ui.pending.is_some()
            || self.active.ui.reconnect.is_some()
        {
            self.active.ssh.disconnect();
        }
        cx.notify();
    }

    /// Best-effort disconnect of every tab on exit (window close /
    /// `--exit-after-ms` / closing the last tab).
    pub(crate) fn disconnect_all(&mut self) {
        if matches!(self.active.ui.screen, Screen::Remote(_)) || self.active.ui.pending.is_some() {
            self.active.ssh.disconnect();
        }
        for entry in &self.tabs {
            if let Some(slot) = &entry.slot
                && (matches!(slot.ui.screen, Screen::Remote(_)) || slot.ui.pending.is_some())
            {
                slot.ssh.disconnect();
            }
        }
    }

    /// Best-effort disconnect on exit (window close / `--exit-after-ms`).
    fn disconnect_for_exit(&mut self) {
        self.disconnect_all();
    }

    // -- profile actions ----------------------------------------------------

    pub(crate) fn open_profile_menu(
        &mut self,
        profile_id: ProfileId,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.store.get(&profile_id).is_none() {
            return;
        }
        // A context menu has no text input; give Esc a focus owner so the
        // root key handler receives the keystroke.
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Profile(profile_id),
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn open_pill_menu(
        &mut self,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Pill,
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.active.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Runs the chosen context-menu action (the menu is closed first).
    pub(crate) fn on_menu_action(
        &mut self,
        action: MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.active.menu.take() else {
            return;
        };
        match (action, menu.kind) {
            (MenuAction::Connect, MenuKind::Profile(id)) => {
                self.connect_profile(id, window, cx);
            }
            (MenuAction::Edit, MenuKind::Profile(id)) => {
                self.open_connect_dialog(DialogMode::Edit, Some(id), window, cx);
            }
            (MenuAction::Duplicate, MenuKind::Profile(id)) => {
                self.duplicate_profile(&id, cx);
            }
            (MenuAction::Delete, MenuKind::Profile(id)) => {
                self.request_delete(&id, cx);
            }
            (MenuAction::NewConnection, MenuKind::Pill) => {
                // Open the home connection list in its own tab so the current
                // session is never replaced; the dialog opens from there.
                self.open_home_tab(window, cx);
            }
            (MenuAction::Disconnect, MenuKind::Pill) => {
                self.disconnect(cx);
            }
            (MenuAction::DownloadTo, MenuKind::FileRow { .. }) => {
                self.pick_download_dir(window, cx);
            }
            (MenuAction::TogglePinFolder, MenuKind::FileRow { path }) => {
                self.toggle_pinned_remote_path(&path, cx);
            }
            (MenuAction::TogglePinFolder, MenuKind::Blank) => {
                let path = self.active.remote.path.clone();
                self.toggle_pinned_remote_path(&path, cx);
            }
            (MenuAction::CopyRemotePath, MenuKind::FileRow { path }) => {
                self.copy_remote_path(Some(&path), cx);
            }
            (MenuAction::RenameFile, MenuKind::FileRow { .. }) => {
                self.begin_rename_selected(window, cx);
            }
            (MenuAction::DeleteFiles, MenuKind::FileRow { .. }) => {
                self.request_delete_selected(window, cx);
            }
            (MenuAction::UploadFile, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx);
            }
            (MenuAction::UploadFolder, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFolder, window, cx);
            }
            (MenuAction::PasteFromClipboard, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.paste_from_clipboard(None, window, cx);
            }
            (MenuAction::PasteToFolder, MenuKind::FileRow { path }) => {
                self.paste_from_clipboard(Some(path), window, cx);
            }
            (MenuAction::NewFolder, MenuKind::Blank | MenuKind::ToolbarNew) => {
                self.start_new_folder(window, cx);
            }
            (MenuAction::NewFile, MenuKind::Blank | MenuKind::ToolbarNew) => {
                self.start_new_file(window, cx);
            }
            (MenuAction::RefreshRemote, MenuKind::Blank) => {
                self.remote_refresh(window, cx);
            }
            (MenuAction::ToggleShowHidden, MenuKind::ToolbarView) => {
                self.toggle_show_hidden(window, cx);
            }
            (MenuAction::TogglePermissionColumn, MenuKind::ToolbarView) => {
                self.toggle_show_permission_column(cx);
            }
            (MenuAction::SetListDensity(density), MenuKind::ToolbarView) => {
                self.set_list_density(density, cx);
            }
            (MenuAction::NavigateBreadcrumb(index), MenuKind::BreadcrumbOverflow { items }) => {
                if let Some(target) = items.get(index).map(|crumb| crumb.path.clone()) {
                    self.remote_navigate_to(&target, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// 复制配置: duplicates the saved profile; saved secrets are NOT copied
    /// (the copy has the same remember flags but starts without credentials).
    pub(crate) fn duplicate_profile(&mut self, id: &ProfileId, cx: &mut Context<Self>) {
        match self.store.duplicate(id) {
            Ok(copy) => {
                self.toasts.push(
                    ToastKind::Success,
                    format!("已复制配置：{}", copy.display_name()),
                    Instant::now(),
                );
            }
            Err(error) => {
                self.toasts
                    .push(ToastKind::Error, error.user_message(), Instant::now());
            }
        }
        cx.notify();
    }

    /// 删除连接: asks for confirmation first (US-106 AC2).
    pub(crate) fn request_delete(&mut self, id: &ProfileId, cx: &mut Context<Self>) {
        let Some(profile) = self.store.get(id) else {
            return;
        };
        let display_name = profile.display_name();
        self.active.menu = None;
        self.active.delete_confirm = Some(DeleteConfirm {
            profile_id: id.clone(),
            display_name,
        });
        self.active.delete_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.active.delete_confirm = None;
        self.active.delete_focus_pending = false;
        cx.notify();
    }

    /// Confirms the deletion: removes the profile and its saved secrets.
    pub(crate) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.active.delete_confirm.take() else {
            return;
        };
        self.active.delete_focus_pending = false;
        match self.store.delete(&confirm.profile_id) {
            Ok(outcome) => {
                if outcome.credential_warnings.is_empty() {
                    self.toasts.push(
                        ToastKind::Success,
                        format!("已删除连接：{}", confirm.display_name),
                        Instant::now(),
                    );
                } else {
                    self.toasts.push(
                        ToastKind::Warning,
                        format!(
                            "已删除连接，但清理已保存的凭据失败：{}",
                            outcome.credential_warnings.join("；")
                        ),
                        Instant::now(),
                    );
                }
            }
            Err(error) => {
                self.toasts
                    .push(ToastKind::Error, error.user_message(), Instant::now());
            }
        }
        cx.notify();
    }

    /// Closes one toast (error close button).
    pub(crate) fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.toasts.dismiss(id) {
            cx.notify();
        }
    }

    // -- keyboard -----------------------------------------------------------

    /// Root key handler: Esc closes the top-most layer (menu → host-key →
    /// delete confirm → connection dialog), Enter is handled by inputs and
    /// the focused default buttons.
    pub(crate) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending_close_confirm.is_some() {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                self.cancel_close_confirm(cx);
            }
            cx.stop_propagation();
            return;
        }
        // On the settings tab, Tab / Shift+Tab move keyboard focus between the
        // focusable setting rows (GPUI tab stops).
        if matches!(self.active.ui.screen, Screen::Settings) && event.keystroke.key == "tab" {
            let modifiers = event.keystroke.modifiers;
            if !modifiers.control && !modifiers.alt && !modifiers.platform {
                if modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        if self.handle_new_menu_key(event, window, cx)
            || self.handle_toolbar_menu_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.on_tab_shortcut(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            self.handle_escape(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.on_remote_shortcut(event, window, cx)
            || self.on_non_remote_shortcut(event, window, cx)
        {
            cx.stop_propagation();
        }
    }

    /// Non-remote pages (Home / Settings) share the Ctrl+J drawer toggle from
    /// the Web shortcuts. Remote tabs and reconnect banners are handled by
    /// `ui/remote/mod.rs`; this returns `false` there so a key is never processed
    /// twice.
    fn on_non_remote_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.active.ui.screen, Screen::Home | Screen::Settings) {
            return false;
        }
        let focused_input = window
            .focused(cx)
            .is_some_and(|focused| !self.non_remote_shortcut_focus_allowed(&focused));
        let guards = NonRemoteShortcutGuards {
            input_focused: focused_input,
            menu_open: self.active.menu.is_some() || self.log_console.filter_menu_open,
            modal_open: self.active.dialog.is_some()
                || self.active.ui.host_key.is_some()
                || self.active.delete_confirm.is_some()
                || self.active.remote_delete.is_some()
                || self.active.paste_confirm.is_some(),
            font_picker_open: self.font_picker.is_some(),
            close_guard_open: self.pending_close_confirm.is_some(),
            transfer_conflict_open: self.active.transfer_snapshot.pending_conflict.is_some(),
            inline_edit_active: self.active.remote.inline_edit.is_some()
                || self.active.remote.pending_new_folder.is_some()
                || self.active.remote.pending_new_file.is_some()
                || self.active.remote_ui.inline_input.is_some()
                || self.active.remote_ui.path_editing,
        };
        let Some(page) = non_remote_drawer_shortcut(
            &self.active.ui.screen,
            &event.keystroke.key,
            &event.keystroke.modifiers,
            guards,
        ) else {
            return false;
        };
        self.toggle_drawer_page(page, window, cx);
        true
    }

    /// Only the root view and the settings switch rows are non-text focus
    /// targets on Home / Settings; any other focused handle is treated as an
    /// input so Ctrl+J never steals typing.
    fn non_remote_shortcut_focus_allowed(&self, focused: &FocusHandle) -> bool {
        focused == &self.root_focus
            || focused == &self.settings_show_hidden_focus
            || focused == &self.settings_remember_focus
            || focused == &self.settings_remember_tabs_focus
            || focused == &self.settings_show_permission_focus
            || focused == &self.settings_show_whats_new_focus
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel_active_conflict(cx) {
            return;
        }
        if self.font_picker.take().is_some() {
            cx.notify();
            return;
        }
        if self.log_console.filter_menu_open {
            self.log_console.filter_menu_open = false;
            cx.notify();
            return;
        }
        if self.active.menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.active.ui.host_key.is_some() {
            self.cancel_host_key(cx);
            return;
        }
        if self.active.delete_confirm.is_some() {
            self.cancel_delete(cx);
            return;
        }
        if self.active.remote_delete.is_some() {
            self.cancel_remote_delete(window, cx);
            return;
        }
        if self.active.paste_confirm.is_some() {
            self.cancel_paste(window, cx);
            return;
        }
        if self.active.dialog.is_some() {
            self.close_connect_dialog(cx);
            return;
        }
        if self.close_log_console(cx) {
            return;
        }
        self.remote_escape(window, cx);
    }

    // -- automation scenarios (screenshots / visual checks only) -------------

    /// Applies `--automation-scenario` through the same handlers the real
    /// flows use, with RFC 5737 demo data only (`192.0.2.x`, `linux-lab`,
    /// `user`).
    fn apply_scenario(
        &mut self,
        scenario: AutomationScenario,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match scenario {
            AutomationScenario::DialogPassword => {
                self.open_connect_dialog(DialogMode::New, None, window, cx);
                self.active.dialog_focus_pending = false;
                if let Some(dialog) = self.active.dialog.as_ref() {
                    set_input(&dialog.name, "linux-lab", window, cx);
                    set_input(&dialog.host, "192.0.2.10", window, cx);
                    set_input(&dialog.port, "22", window, cx);
                    set_input(&dialog.username, "user", window, cx);
                    set_input(&dialog.password, "demo-password", window, cx);
                }
            }
            AutomationScenario::DialogPrivateKey => {
                self.open_connect_dialog(DialogMode::New, None, window, cx);
                self.active.dialog_focus_pending = false;
                if let Some(dialog) = self.active.dialog.as_mut() {
                    dialog.auth_method = AuthMethodKind::PrivateKey;
                    dialog.remember_password = false;
                    dialog.remember_passphrase = false;
                }
                if let Some(dialog) = self.active.dialog.as_ref() {
                    set_input(&dialog.name, "linux-lab", window, cx);
                    set_input(&dialog.host, "192.0.2.10", window, cx);
                    set_input(&dialog.port, "22", window, cx);
                    set_input(&dialog.username, "user", window, cx);
                    set_input(
                        &dialog.key_path,
                        r"C:\Users\user\.ssh\id_ed25519",
                        window,
                        cx,
                    );
                    set_input(&dialog.passphrase, "demo-pass", window, cx);
                }
            }
            AutomationScenario::DialogErrors => {
                self.open_connect_dialog(DialogMode::New, None, window, cx);
                self.active.dialog_focus_pending = false;
                if let Some(dialog) = self.active.dialog.as_ref() {
                    set_input(&dialog.name, "linux-lab", window, cx);
                    set_input(&dialog.host, "192.0.2.10 lab", window, cx);
                    set_input(&dialog.port, "0", window, cx);
                }
                self.apply_dialog_validation(cx);
            }
            AutomationScenario::HostKeyUnknown => {
                self.handle_ssh_event(
                    Event::HostKeyPrompt(HostKeyPrompt {
                        profile_id: ProfileId::from("automation"),
                        host: "192.0.2.10".to_string(),
                        port: 22,
                        algorithm: "ssh-ed25519".to_string(),
                        fingerprint: "SHA256:hK3x9Qp2vR7mLwT4yNc8Zs1fJb6Dg0EaUoXiPqWnYtM"
                            .to_string(),
                        kind: HostKeyPromptKind::Unknown,
                    }),
                    window,
                    cx,
                );
            }
            AutomationScenario::HostKeyChanged => {
                self.handle_ssh_event(
                    Event::HostKeyPrompt(HostKeyPrompt {
                        profile_id: ProfileId::from("automation"),
                        host: "192.0.2.10".to_string(),
                        port: 22,
                        algorithm: "ssh-ed25519".to_string(),
                        fingerprint: "SHA256:9b1e0d77c2a5f4e3d2c1b0a9f8e7d6c5b4a3e8a2f0"
                            .to_string(),
                        kind: HostKeyPromptKind::Changed {
                            saved_fingerprint:
                                "SHA256:7f3c9a2e41b8f6a2e5b9c3d7f1a0e6b2c4d5e8f9a0b1c2d0c41d"
                                    .to_string(),
                            saved_algorithm: "ssh-ed25519".to_string(),
                            current_fingerprint:
                                "SHA256:9b1e0d77c2a5f4e3d2c1b0a9f8e7d6c5b4a3e8a2f0".to_string(),
                            current_algorithm: "ssh-ed25519".to_string(),
                        },
                    }),
                    window,
                    cx,
                );
            }
            AutomationScenario::Connected => {
                self.apply_connected_scenario(window, cx);
            }
            AutomationScenario::Toasts => {
                // Base time far enough ahead that all four toasts stay on
                // screen while the screenshot is taken.
                let base = Instant::now() + Duration::from_secs(60);
                self.toasts
                    .push(ToastKind::Success, "已复制配置：linux-lab 副本", base);
                self.toasts.push(ToastKind::Info, "已断开连接", base);
                self.toasts
                    .push(ToastKind::Warning, "连接已断开：服务器长时间无响应", base);
                self.toasts
                    .push(ToastKind::Error, "连接被拒绝，请检查主机地址和端口", base);
                cx.notify();
            }
            AutomationScenario::RemoteEmpty => {
                self.apply_connected_scenario(window, cx);
                self.active.remote.path = "/home/user/empty".to_string();
                self.active.remote.clear_entries();
                self.active.remote.selection.clear();
                self.active.remote.anchor = None;
                self.active.remote.load_error = None;
                self.active.remote.loaded_once = true;
                self.active.remote.loading = false;
            }
            AutomationScenario::RemoteError => {
                self.apply_connected_scenario(window, cx);
                self.active.remote.path = "/root/private".to_string();
                self.active.remote.clear_entries();
                self.active.remote.selection.clear();
                self.active.remote.anchor = None;
                self.active.remote.load_error = Some(crate::sftp::FsError::new(
                    crate::sftp::FsErrorKind::PermissionDenied,
                ));
                self.active.remote.loaded_once = true;
                self.active.remote.loading = false;
            }
            AutomationScenario::RemoteFilter => {
                self.apply_connected_scenario(window, cx);
                self.active.remote.set_filter("co");
                set_input(&self.active.remote_ui.filter_input, "co", window, cx);
            }
            AutomationScenario::RemoteFilterEmpty => {
                self.apply_connected_scenario(window, cx);
                self.active.remote.set_filter("pdf");
                set_input(&self.active.remote_ui.filter_input, "pdf", window, cx);
            }
            AutomationScenario::RemoteSearch => {
                self.apply_connected_scenario(window, cx);
                self.active.search.scope = SearchScope::Recursive;
                set_input(&self.active.remote_ui.filter_input, "read", window, cx);
                // Drop the debounce task scheduled by the input change so the
                // seeded demo index is not replaced by a real (offline) scan.
                self.active.search_debounce_task = None;
                self.active.remote.set_filter_text("read");
                let root = self.active.remote.path.clone();
                let request_id = self.active.search.begin_scan(&root, "read");
                let hit = |name: &str,
                           relative_dir: &str,
                           kind: EntryKind,
                           size: Option<u64>,
                           mode: u32,
                           modified: u64| {
                    let path = if relative_dir.is_empty() {
                        format!("/home/user/project/{name}")
                    } else {
                        format!("/home/user/project/{relative_dir}/{name}")
                    };
                    SearchHit {
                        entry: FsEntry {
                            name: name.to_string(),
                            path,
                            kind,
                            size,
                            modified: Some(modified),
                            mode: Some(mode),
                            symlink_target: None,
                            symlink_resolved: None,
                            symlink_is_dir: false,
                        },
                        relative_dir: relative_dir.to_string(),
                    }
                };
                let hits = vec![
                    hit(
                        "README.md",
                        "",
                        EntryKind::File,
                        Some(3_890),
                        0o100_644,
                        1_766_345_100,
                    ),
                    hit(
                        "src",
                        "src",
                        EntryKind::Directory,
                        None,
                        0o040_755,
                        1_766_229_000,
                    ),
                    hit(
                        "Readme_Template.md",
                        "src",
                        EntryKind::File,
                        Some(2_304),
                        0o100_644,
                        1_766_250_300,
                    ),
                    hit(
                        "reading-list.md",
                        "docs",
                        EntryKind::File,
                        Some(12_800),
                        0o100_644,
                        1_766_318_900,
                    ),
                    hit(
                        "ThreadState.md",
                        "src/ui",
                        EntryKind::File,
                        Some(6_400),
                        0o100_644,
                        1_766_401_200,
                    ),
                    hit(
                        "read-bench.md",
                        "docs/api",
                        EntryKind::File,
                        Some(9_100),
                        0o100_644,
                        1_766_412_000,
                    ),
                    // Non-matching entries keep the scanned progress realistic.
                    hit(
                        "Cargo.toml",
                        "",
                        EntryKind::File,
                        Some(1_230),
                        0o100_644,
                        1_766_229_000,
                    ),
                    hit(
                        "lib.rs",
                        "src",
                        EntryKind::File,
                        Some(4_096),
                        0o100_644,
                        1_766_229_000,
                    ),
                    hit(
                        "api.md",
                        "docs/api",
                        EntryKind::File,
                        Some(3_000),
                        0o100_644,
                        1_766_401_200,
                    ),
                ];
                let scanned = hits.len();
                let hits: Arc<[SearchHit]> = Arc::from(visible_hits(&hits, "read", true));
                let matched = hits.len();
                let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                let _ = search.accept_snapshot(
                    request_id,
                    hits,
                    matched,
                    scanned,
                    false,
                    &mut remote.selection,
                    &mut remote.anchor,
                );
                let _ = search.accept_finished(request_id, matched, scanned, false);
                cx.notify();
            }
            AutomationScenario::RemoteDeleteConfirm => {
                self.apply_connected_scenario(window, cx);
                let wanted = [
                    "/home/user/project/old_config",
                    "/home/user/project/train.log",
                    "/home/user/project/notes.md",
                ];
                self.active.remote.selection = wanted.iter().map(|path| path.to_string()).collect();
                self.active.remote.anchor = Some(wanted[0].to_string());
                let entries = self.active.remote.selected_entries();
                self.active.remote_delete = Some(RemoteDeleteConfirm { entries });
                self.active.delete_focus_pending = false;
            }
            AutomationScenario::RemoteFileMenu => {
                self.apply_connected_scenario(window, cx);
                if let Some(index) = self
                    .active
                    .remote
                    .visible_index_of("/home/user/project/notes.md")
                {
                    self.active.remote.select_only_index(index);
                    self.open_file_menu(index, px(600.), px(400.), window, cx);
                }
            }
            AutomationScenario::RemoteBlankMenu => {
                self.apply_connected_scenario(window, cx);
                self.active.remote.clear_selection();
                self.open_blank_menu(px(420.), px(400.), window, cx);
            }
            AutomationScenario::PasteConfirm => {
                self.apply_connected_scenario(window, cx);
                self.active.paste_confirm = Some(crate::ui::remote::clipboard::PasteConfirm {
                    items: vec![
                        crate::ui::remote::clipboard::PasteItem {
                            path: std::path::PathBuf::from(r"C:\Users\user\Documents\report.pdf"),
                            is_dir: false,
                        },
                        crate::ui::remote::clipboard::PasteItem {
                            path: std::path::PathBuf::from(r"C:\Users\user\Pictures\photos"),
                            is_dir: true,
                        },
                        crate::ui::remote::clipboard::PasteItem {
                            path: std::path::PathBuf::from(r"C:\Users\user\Desktop"),
                            is_dir: true,
                        },
                    ],
                    remote_dir: self.active.remote.path.clone(),
                });
                self.active.paste_focus_pending = true;
            }
            AutomationScenario::NewMenu => {
                self.apply_connected_scenario(window, cx);
                // Select two rows like design 02 so download/delete are enabled.
                for path in [
                    "/home/user/project/notes.md",
                    "/home/user/project/train.log",
                ] {
                    if self
                        .active
                        .remote
                        .entries()
                        .iter()
                        .any(|entry| entry.path == path)
                    {
                        self.active.remote.selection.insert(path.to_string());
                    }
                }
                self.toggle_new_menu(window, cx);
            }
            AutomationScenario::Settings => {
                self.apply_connected_scenario(window, cx);
                self.open_settings_tab(window, cx);
            }
            AutomationScenario::FontPicker => {
                self.apply_connected_scenario(window, cx);
                self.open_settings_tab(window, cx);
                self.settings_section = crate::ui::settings::SettingsSection::Appearance;
                self.font_picker = Some(crate::ui::settings::font_picker::FontPickerKind::Mono);
            }
            AutomationScenario::UpdateAvailable => {
                self.apply_connected_scenario(window, cx);
                self.open_settings_tab(window, cx);
                self.settings_section = crate::ui::settings::SettingsSection::About;
                self.update_install_mode = crate::update::install::InstallMode::Installed;
                self.update_state =
                    crate::update::UpdateState::Available(crate::update::manifest::demo_manifest());
            }
            AutomationScenario::WhatsNew => {
                self.whats_new_content = crate::ui::settings::whats_new::WhatsNewContent {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    published_at: "2026-12-28T10:00:00Z".to_string(),
                    notes: crate::ui::settings::whats_new::DEMO_NOTES.to_string(),
                };
                self.open_whats_new_tab(window, cx);
            }
            AutomationScenario::WhatsNewEmpty => {
                self.whats_new_content = crate::ui::settings::whats_new::WhatsNewContent {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    published_at: "2026-12-28T10:00:00Z".to_string(),
                    notes: String::new(),
                };
                self.open_whats_new_tab(window, cx);
            }
            AutomationScenario::Tabs => {
                // Tab order: 首页 (initial tab), linux-lab (connected), prod-web
                // (connecting); the connected tab ends up active.
                let linux_id = self.new_tab(window, cx);
                if linux_id.is_some() {
                    self.apply_connected_scenario(window, cx);
                }
                let _prod_id = self.new_tab(window, cx);
                let profile = Profile {
                    id: ProfileId::from("automation-prod-web"),
                    name: Some("prod-web".to_string()),
                    host: "192.0.2.20".to_string(),
                    port: 22,
                    username: "user".to_string(),
                    auth: AuthMethod::Password,
                    remember_password: false,
                    remember_passphrase: false,
                    last_used_at: None,
                };
                self.active
                    .ui
                    .start_attempt(&profile, profile.display_name(), ConnectSource::Home);
                if let Some(id) = linux_id {
                    self.activate_tab(id, window, cx);
                }
            }
            AutomationScenario::ConsoleCloseConfirm => {
                self.apply_connected_scenario(window, cx);
                self.pending_close_confirm = Some(PendingCloseConfirm {
                    intent: CloseIntent::Tab(self.active_tab),
                    consoles: 2,
                    transfers: 0,
                    tab_title: Some(tab_title(&self.active.ui)),
                });
                self.close_confirm_focus_pending = true;
            }
            AutomationScenario::ConsoleSuggest => {
                self.apply_connected_scenario(window, cx);
                self.begin_path_edit(window, cx);
                self.active.remote_ui.path_input.update(cx, |state, cx| {
                    state.set_value("cm", window, cx);
                });
                self.active.remote_ui.path_suggestions_dismissed = false;
                cx.notify();
            }
            AutomationScenario::LogConsole => {
                self.log_event(
                    LogLevel::Info,
                    "connect",
                    raw_event("connecting", &[("host", "192.0.2.10:22")]),
                );
                self.apply_connected_scenario(window, cx);
                self.log_event(
                    LogLevel::Info,
                    "connect",
                    raw_event("connected", &[("host", "192.0.2.10:22")]),
                );
                self.log_event(
                    LogLevel::Warn,
                    "connect",
                    raw_event(
                        "disconnected",
                        &[("host", "192.0.2.10:22"), ("reason", "keepalive_timeout")],
                    ),
                );
                self.log_event(
                    LogLevel::Error,
                    "connect",
                    raw_event(
                        "failed",
                        &[
                            ("host", "192.0.2.10:22"),
                            ("stage", "connecting"),
                            ("kind", "connection_refused"),
                        ],
                    ),
                );
                self.poll_logs(cx);
                self.toggle_drawer_page(crate::config::DrawerPage::Log, window, cx);
            }
            AutomationScenario::TransferPanel => {
                self.apply_connected_scenario(window, cx);
                self.demo_transfer_locked = true;
                self.active.transfer_snapshot =
                    crate::ui::activity::transfer::demo_transfer_snapshot();
                self.active.transfer_ui.expanded.insert(1);
                self.log_console.open = true;
                self.log_console.page = crate::config::DrawerPage::Transfer;
            }
            AutomationScenario::RemoteFixtures => {
                self.apply_connected_scenario(window, cx);
                const BASE: &str = "/home/user/projects/remote-file-manager/design-system/components/navigation/overflow/fixtures/release-candidate-2026-12-31";
                let file = |name: &str, size: u64, mode: u32, mtime: u64| FsEntry {
                    name: name.to_string(),
                    path: format!("{BASE}/{name}"),
                    kind: EntryKind::File,
                    size: Some(size),
                    modified: Some(mtime),
                    mode: Some(mode),
                    symlink_target: None,
                    symlink_resolved: None,
                    symlink_is_dir: false,
                };
                let dir = |name: &str, mtime: u64| FsEntry {
                    name: name.to_string(),
                    path: format!("{BASE}/{name}"),
                    kind: EntryKind::Directory,
                    size: None,
                    modified: Some(mtime),
                    mode: Some(0o040_755),
                    symlink_target: None,
                    symlink_resolved: None,
                    symlink_is_dir: false,
                };
                let link =
                    |name: &str, target: &str, resolved: &str, is_dir: bool, mtime: u64| FsEntry {
                        name: name.to_string(),
                        path: format!("{BASE}/{name}"),
                        kind: EntryKind::Symlink,
                        size: None,
                        modified: Some(mtime),
                        mode: Some(0o120_777),
                        symlink_target: Some(target.to_string()),
                        symlink_resolved: Some(format!("{BASE}/{resolved}")),
                        symlink_is_dir: is_dir,
                    };
                let selected_path = format!("{BASE}/latest-release");
                self.active.remote.home_dir = "/home/user".to_string();
                self.active.remote.path = BASE.to_string();
                self.active.remote.set_entries(vec![
                    file("README.md", 3_890, 0o100_644, 1_766_345_100),
                    file(
                        "archive-2026-12-31.tar.gz",
                        1_932_735_283,
                        0o100_644,
                        1_766_250_300,
                    ),
                    file("verification-notes.md", 12_800, 0o100_644, 1_766_401_200),
                    dir("reports", 1_766_386_500),
                    dir("src", 1_766_229_000),
                    link(
                        "current-readme.md",
                        "README.md",
                        "README.md",
                        false,
                        1_766_345_100,
                    ),
                    link(
                        "latest-release",
                        "releases/2026-12-31",
                        "releases/2026-12-31",
                        true,
                        1_766_390_320,
                    ),
                ]);
                self.active.remote.filter.clear();
                self.active.remote.selection.clear();
                self.active.remote.selection.insert(selected_path.clone());
                self.active.remote.anchor = Some(selected_path);
                self.active.remote.loading = false;
                self.active.remote.load_error = None;
                self.active.remote.loaded_once = true;
                self.active.remote.rebuild_visible();
                self.active.remote_ui.scroll = UniformListScrollHandle::new();
                self.active.remote_ui.details_open = true;
                self.demo_transfer_locked = true;
                self.active.transfer_snapshot =
                    crate::ui::activity::transfer::demo_transfer_snapshot();
            }
            AutomationScenario::TransferConflict => {
                self.apply_connected_scenario(window, cx);
                self.demo_transfer_locked = true;
                self.active.transfer_snapshot =
                    crate::ui::activity::transfer::demo_conflict_snapshot();
                self.log_console.open = true;
                self.log_console.page = crate::config::DrawerPage::Transfer;
            }
            AutomationScenario::Reconnecting => {
                self.apply_connected_scenario(window, cx);
                let snapshot = ReconnectSnapshot {
                    profile_id: ProfileId::from("automation-connected"),
                    host: "192.0.2.10".to_string(),
                    port: 22,
                    attempt: 1,
                    failures: 0,
                    phase: ReconnectPhase::Attempting,
                    last_error: None,
                    last_disconnect: Some(DisconnectReason::KeepaliveTimeout),
                };
                self.handle_ssh_event(Event::Reconnect(snapshot), window, cx);
            }
            AutomationScenario::ReconnectFailed => {
                self.apply_connected_scenario(window, cx);
                let snapshot = ReconnectSnapshot {
                    profile_id: ProfileId::from("automation-connected"),
                    host: "192.0.2.10".to_string(),
                    port: 22,
                    attempt: 3,
                    failures: 2,
                    phase: ReconnectPhase::Waiting {
                        next_retry_at: Instant::now() + Duration::from_secs(10),
                    },
                    last_error: Some(ConnectError::ConnectionTimedOut),
                    last_disconnect: Some(DisconnectReason::KeepaliveTimeout),
                };
                self.handle_ssh_event(Event::Reconnect(snapshot), window, cx);
            }
            AutomationScenario::StartupRecovery => {
                // Handled by the standalone recovery window in `main`.
            }
            AutomationScenario::CrashError => {
                let report = crate::crash_guard::demo_crash_report(self.log.path());
                let view = cx.new(|cx| CrashView::new(window, cx, report));
                self.crash_view = Some(view);
            }
            AutomationScenario::RemoteRename => {
                self.apply_connected_scenario(window, cx);
                if let Some(entry) = self
                    .active
                    .remote
                    .entries()
                    .iter()
                    .find(|entry| entry.path == "/home/user/project/notes.md")
                    .cloned()
                {
                    self.active.remote.selection.clear();
                    self.active.remote.selection.insert(entry.path.clone());
                    self.active.remote.anchor = Some(entry.path.clone());
                    self.start_inline_edit(
                        crate::ui::remote::files::InlineEditKind::Rename,
                        "/home/user/project",
                        &entry.path,
                        &entry.name,
                        window,
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    /// Shared setup for the remote-view automation scenarios: replay the
    /// connected events and seed the deterministic demo directory.
    fn apply_connected_scenario(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = Profile {
            id: ProfileId::from("automation-connected"),
            name: Some("linux-lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        };
        self.active
            .ui
            .start_attempt(&profile, profile.display_name(), ConnectSource::Home);
        self.handle_ssh_event(
            Event::Connected(ConnectedInfo {
                profile_id: profile.id.clone(),
                host: profile.host.clone(),
                port: profile.port,
                username: profile.username.clone(),
                home_dir: "/home/user".to_string(),
            }),
            window,
            cx,
        );
        self.handle_ssh_event(Event::StateChanged(ConnectionState::Connected), window, cx);
        self.seed_demo_remote(cx);
    }
}

/// Sets an input's text (automation scenarios only).
fn set_input(
    entity: &Entity<InputState>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) {
    entity.update(cx, |state, cx| state.set_value(value, window, cx));
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(crash) = &self.crash_view {
            return v_flex().size_full().child(crash.clone()).into_any_element();
        }
        self.frame_drags(cx.has_active_drag());
        // A home attempt failed for a missing/unusable secret: open the
        // prefilled connection dialog (while still on the home view) with the
        // failure message in its banner and focus on the secret field.
        if let Some((profile_id, message)) = self.active.pending_connect_dialog.take() {
            if self.store.get(&profile_id).is_some() {
                self.open_connect_dialog(DialogMode::Connect, Some(profile_id), window, cx);
                if let Some(dialog) = self.active.dialog.as_mut() {
                    dialog.connecting = false;
                    dialog.form_error = Some(message);
                }
            } else {
                // The profile disappeared before the dialog could open.
                self.toasts.push(ToastKind::Error, message, Instant::now());
            }
        }

        let home = matches!(self.active.ui.screen, Screen::Home);
        let pending_remote = matches!(self.active.ui.screen, Screen::RemotePending(_));
        let settings_screen = matches!(self.active.ui.screen, Screen::Settings);
        let whats_new_screen = matches!(self.active.ui.screen, Screen::WhatsNew);
        let follow_connecting = self.active.follow_connecting && self.active.ui.pending.is_some();

        // Row 1: title/tab bar. Remote tabs add the 48 px view top bar as
        // row 2; home tabs go straight to the connection list.
        let mut content: Vec<AnyElement> = Vec::new();
        content.push(self.render_tab_bar(window, cx).into_any_element());
        if follow_connecting {
            content.push(self.render_follow_connecting().into_any_element());
        } else if settings_screen {
            content.push(self.render_settings_page(window, cx).into_any_element());
        } else if whats_new_screen {
            content.push(self.render_whats_new_page(cx).into_any_element());
        } else if home {
            content.push(self.render_home(window, cx).into_any_element());
        } else if pending_remote {
            content.push(self.render_pending_remote_page(cx).into_any_element());
        } else {
            content.push(self.render_remote_body(window, cx).into_any_element());
        }

        // Persistent bottom status bar (all screens) and the upward log
        // console drawer anchored above it.
        let viewport_height = f32::from(window.viewport_size().height);
        let drawer_layer = self.render_bottom_drawer(viewport_height, cx);
        content.push(self.render_global_status_bar(window, cx).into_any_element());

        // Overlays, bottom to top: floating bottom drawer, file-drop highlight,
        // toasts, context menu, connection dialog, host-key modal, delete
        // confirmation, conflict.
        let mut overlays: Vec<AnyElement> = Vec::new();
        if let Some(layer) = self.render_drag_end_watch(cx) {
            overlays.push(layer);
        }
        if let Some(layer) = drawer_layer {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_drop_overlay(cx) {
            overlays.push(layer);
        }
        overlays.push(self.render_toast_layer(viewport_height, cx));
        if let Some(layer) = self.render_menu_layer(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_log_filter_layer(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_path_suggestion_layer(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_connect_dialog(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_hostkey_dialog(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_delete_confirm(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_remote_delete_confirm(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_paste_confirm(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_conflict_dialog(window, cx) {
            overlays.push(layer);
        }
        if let Some(layer) = self.render_font_picker(cx) {
            overlays.push(layer);
        }

        if let Some(layer) = self.render_close_confirm(window, cx) {
            overlays.push(layer);
        }

        let drop_view = cx.entity();
        let corner_radii = gpui_kit::component::window_corner_radii(window, cx);
        v_flex()
            .id("rfm-root")
            .relative()
            .track_focus(&self.root_focus)
            .size_full()
            .bg(rgb(BAR_BG))
            .rounded_tl(corner_radii.top_left)
            .rounded_tr(corner_radii.top_right)
            .rounded_bl(corner_radii.bottom_left)
            .rounded_br(corner_radii.bottom_right)
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_root_key_down(event, window, cx);
            }))
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                let paths = paths.paths().to_vec();
                drop_view.update(cx, |this, cx| this.handle_external_drop(&paths, window, cx));
            })
            .on_drag_move::<ExternalPaths>(cx.listener(
                |this, event: &DragMoveEvent<ExternalPaths>, _window, cx| {
                    let can_drop = matches!(this.active.ui.screen, Screen::Remote(_))
                        && this.active.ui.reconnect.is_none();
                    if can_drop
                        && !event.drag(cx).paths().is_empty()
                        && !this.active.transfer_ui.drop_hover
                    {
                        this.active.transfer_ui.drop_hover = true;
                        cx.notify();
                    }
                },
            ))
            .on_file_drop_exit(cx.listener(|this, _event, _window, cx| {
                if this.active.transfer_ui.drop_hover {
                    this.active.transfer_ui.drop_hover = false;
                    cx.notify();
                }
            }))
            .children(content)
            .children(overlays)
            .into_any_element()
    }
}

impl Drop for AppShell {
    fn drop(&mut self) {
        // Persist a pending geometry change before the view goes away.
        self.flush_window_geometry();
        if !self.skip_tabs_flush_on_drop {
            self.flush_saved_tabs();
        }
        // Dropping the services closes their workers; send a clean disconnect
        // first so every tab's session is torn down (window close, quit).
        self.active.ssh.disconnect();
        for entry in &self.tabs {
            if let Some(slot) = &entry.slot {
                slot.ssh.disconnect();
            }
        }
    }
}

#[cfg(test)]
mod ui {
    use super::{
        NonRemoteShortcutGuards, WINDOW_GEOMETRY_DEBOUNCE, WindowGeometryDebounce,
        non_remote_drawer_shortcut,
    };
    use crate::config::{DrawerPage, ProfileId};
    use crate::ui::shell::state::{PendingRemote, RemoteSession, Screen};
    use gpui_kit::Modifiers;
    use std::time::{Duration, Instant};

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }

    fn guards() -> NonRemoteShortcutGuards {
        NonRemoteShortcutGuards::default()
    }

    fn remote_screen() -> Screen {
        Screen::Remote(RemoteSession {
            profile_id: ProfileId::from("automation-connected"),
            display_name: "linux-lab".to_string(),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            home_dir: "/home/user".to_string(),
        })
    }

    fn pending_remote_screen() -> Screen {
        Screen::RemotePending(PendingRemote {
            profile_id: ProfileId::from("automation-connected"),
            display_name: "linux-lab".to_string(),
            endpoint: "192.0.2.10:22".to_string(),
        })
    }

    #[test]
    fn non_remote_ctrl_j_targets_transfer_drawer_on_home_and_settings() {
        for screen in [Screen::Home, Screen::Settings] {
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "j", &ctrl(), guards()),
                Some(DrawerPage::Transfer)
            );
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "J", &ctrl(), guards()),
                Some(DrawerPage::Transfer)
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_requires_exact_control_modifier() {
        let screens = [Screen::Home, Screen::Settings];
        let blocked_modifiers = [
            Modifiers::default(),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
            Modifiers {
                function: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                ..ctrl()
            },
            Modifiers {
                shift: true,
                ..ctrl()
            },
            Modifiers {
                platform: true,
                ..ctrl()
            },
            Modifiers {
                function: true,
                ..ctrl()
            },
            Modifiers::command(),
        ];
        for screen in &screens {
            for modifiers in &blocked_modifiers {
                assert_eq!(
                    non_remote_drawer_shortcut(screen, "j", modifiers, guards()),
                    None,
                    "{screen:?} {modifiers:?}"
                );
            }
            for key in ["k", "f", "enter", "escape"] {
                assert_eq!(
                    non_remote_drawer_shortcut(screen, key, &ctrl(), guards()),
                    None,
                    "Ctrl+{key} must not toggle the transfer drawer"
                );
            }
            assert_eq!(
                non_remote_drawer_shortcut(screen, "escape", &Modifiers::default(), guards()),
                None,
                "Esc stays available to the root escape handler"
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_is_ignored_on_remote_and_other_pages() {
        for screen in [remote_screen(), pending_remote_screen(), Screen::WhatsNew] {
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "j", &ctrl(), guards()),
                None,
                "{screen:?}"
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_yields_to_inputs_menus_modals_and_protection() {
        let flags = [
            (
                "input",
                NonRemoteShortcutGuards {
                    input_focused: true,
                    ..guards()
                },
            ),
            (
                "menu",
                NonRemoteShortcutGuards {
                    menu_open: true,
                    ..guards()
                },
            ),
            (
                "modal",
                NonRemoteShortcutGuards {
                    modal_open: true,
                    ..guards()
                },
            ),
            (
                "font picker",
                NonRemoteShortcutGuards {
                    font_picker_open: true,
                    ..guards()
                },
            ),
            (
                "close guard",
                NonRemoteShortcutGuards {
                    close_guard_open: true,
                    ..guards()
                },
            ),
            (
                "transfer conflict",
                NonRemoteShortcutGuards {
                    transfer_conflict_open: true,
                    ..guards()
                },
            ),
            (
                "inline edit",
                NonRemoteShortcutGuards {
                    inline_edit_active: true,
                    ..guards()
                },
            ),
        ];
        for screen in [Screen::Home, Screen::Settings] {
            for (name, blocked) in flags {
                assert_eq!(
                    non_remote_drawer_shortcut(&screen, "j", &ctrl(), blocked),
                    None,
                    "{name} must keep Ctrl+J"
                );
            }
        }
    }

    #[test]
    fn window_geometry_debounce_uses_latest_event_for_tail_and_reports_once() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();
        assert!(!debounce.is_scheduled());

        for step in 0..=100 {
            debounce.schedule(start + ms(step * 16));
            assert!(debounce.is_scheduled());
        }
        let last_event = start + ms(100 * 16);
        assert!(!debounce.take_if_due(start + WINDOW_GEOMETRY_DEBOUNCE));
        assert!(!debounce.take_if_due(last_event + ms(399)));
        assert!(debounce.take_if_due(last_event + WINDOW_GEOMETRY_DEBOUNCE));
        assert!(!debounce.is_scheduled());
        assert!(!debounce.take_if_due(last_event + ms(401)));
    }

    #[test]
    fn window_geometry_debounce_resets_deadline_for_a_later_event() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();

        debounce.schedule(start);
        debounce.schedule(start + ms(300));
        assert!(!debounce.take_if_due(start + ms(699)));
        assert!(debounce.take_if_due(start + ms(700)));
        assert!(!debounce.take_if_due(start + ms(701)));

        debounce.schedule(start + ms(1_000));
        debounce.schedule(start + ms(1_400));
        assert!(!debounce.take_if_due(start + ms(1_400)));
        assert!(debounce.take_if_due(start + ms(1_800)));
    }

    #[test]
    fn window_geometry_debounce_cancel_discards_deadline_and_allows_reschedule() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();

        debounce.schedule(start);
        debounce.cancel();
        assert!(!debounce.is_scheduled());
        assert!(!debounce.take_if_due(start + ms(10_000)));

        debounce.schedule(start + ms(20_000));
        assert!(debounce.is_scheduled());
        assert!(debounce.take_if_due(start + ms(20_400)));
    }
}
