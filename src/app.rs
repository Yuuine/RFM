//! Main-window root view and controller (M1b connection loop).
//!
//! `AppShell` owns the profile store, the SSH engine handle and every piece
//! of connection-loop UI state: the home list, the new/edit connection
//! dialog, the host-key modals (06 / 06b), the delete confirmation, context
//! menus, toasts and the remote-view shell.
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
//! * `ui/home.rs` — 01-home list and top bar;
//! * `ui/connect_dialog.rs` — 05a/05b dialog;
//! * `ui/hostkey.rs` — 06/06b host-key modals;
//! * `ui/remote.rs` — 02 remote-view shell;
//! * `ui/overlays.rs` — toasts (11), context menus (13), delete confirm.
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
    AuthMethod, AuthMethodKind, Profile, ProfileId, ProfileStore, SettingsStore, StoreNotice,
    format_endpoint, system_clock,
};
use crate::credentials::{CredentialStore, KeyringCredentialStore, MemoryCredentialStore};
use crate::launch::{AppPaths, AutomationScenario};
use crate::logging::{AppLog, LogLevel, install_raw_log_bridge, raw_event};
use crate::sftp::FsService;
use crate::ssh::{
    ConnectCredential, ConnectRequest, ConnectedInfo, ConnectionState, DisconnectReason, Event,
    HostKeyDecision, HostKeyPrompt, HostKeyPromptKind, SshService, SshServiceConfig,
};
use crate::theme::APP_NAME;
use crate::ui::connect_dialog::{ConnectDialog, DialogMode};
use crate::ui::files::RemoteBrowser;
use crate::ui::log_console::LogConsoleState;
use crate::ui::palette::{TEXT, WHITE, WINDOW_HEIGHT, WINDOW_WIDTH};
use crate::ui::remote::{RemoteDeleteConfirm, RemoteToolbarAction, RemoteUi};
use crate::ui::state::{
    ConnectSource, ConnectionUi, HomeConnectAction, Screen, ToastKind, ToastQueue, UiSignal,
    home_connect_action, should_reopen_connect_dialog,
};

/// Engine event / toast expiry poll interval on the UI thread.
const POLL_INTERVAL_MS: u64 = 25;

/// Window options for the single application window.
///
/// Uses GPUI Kit's `TitleBar` (client-side decorations): the title bar owns
/// dragging, double-click maximize and the minimize/maximize/close buttons.
/// The native window title is still set for Alt+Tab, the taskbar and smoke
/// checks (`MainWindowTitle`).
pub fn window_options(cx: &mut App) -> WindowOptions {
    let mut options = TitleBar::window_options();
    options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(
        None,
        size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
        cx,
    )));
    options.titlebar = Some(TitlebarOptions {
        title: Some(APP_NAME.into()),
        ..TitleBar::title_bar_options()
    });
    options
}

/// Services opened from the resolved data paths before the window exists.
pub struct AppServices {
    store: ProfileStore,
    settings: SettingsStore,
    ssh: SshService,
    fs: FsService,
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
        install_raw_log_bridge(log.clone());
        let config =
            SshServiceConfig::new(paths.known_hosts_path.clone(), Some(paths.log_path.clone()))
                .with_clock(clock.clone())
                .with_credentials(credentials)
                .with_log(log.clone());
        let ssh = SshService::new(config).map_err(|error| error.user_message())?;
        let fs = FsService::new(Some(log.clone())).map_err(|error| error.user_message())?;
        let (settings, settings_notice) = SettingsStore::open(paths.settings_path.clone(), clock);
        Ok(Self {
            store,
            settings,
            ssh,
            fs,
            log,
            store_notice,
            settings_notice,
        })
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
}

/// Open context menu (window-space anchor, clamped when rendered).
#[derive(Clone, Debug)]
pub(crate) struct OpenMenu {
    pub(crate) kind: MenuKind,
    pub(crate) x: Pixels,
    pub(crate) y: Pixels,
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
    /// Pill: open the new-connection dialog.
    NewConnection,
    /// Pill: disconnect the active session.
    Disconnect,
    /// Remote file row: open the native download-directory picker.
    DownloadTo,
    /// Remote file row: download into the user's Downloads folder.
    DownloadToDownloads,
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
    /// Remote list blank area: create a new folder.
    NewFolder,
    /// Remote list blank area: refresh the directory.
    RefreshRemote,
}

/// Pending delete confirmation.
#[derive(Clone, Debug)]
pub(crate) struct DeleteConfirm {
    pub(crate) profile_id: ProfileId,
    pub(crate) display_name: String,
}

/// Root view of the single application window.
pub struct AppShell {
    pub(crate) store: ProfileStore,
    pub(crate) ssh: SshService,
    /// Pure connection-loop state (screen, pending attempt, host-key modal).
    pub(crate) ui: ConnectionUi,
    /// Open connection dialog, if any.
    pub(crate) dialog: Option<ConnectDialog>,
    /// Input subscriptions of the open dialog (dropped when it closes).
    pub(crate) dialog_subscriptions: Vec<Subscription>,
    /// Focus the dialog's first field / password on the next frame.
    pub(crate) dialog_focus_pending: bool,
    /// Open context menu, if any.
    pub(crate) menu: Option<OpenMenu>,
    /// Delete confirmation modal, if any.
    pub(crate) delete_confirm: Option<DeleteConfirm>,
    /// Pending remote delete confirmation, if any.
    pub(crate) remote_delete: Option<RemoteDeleteConfirm>,
    /// User preferences (`settings.json`).
    pub(crate) settings: SettingsStore,
    /// Background SFTP operations service.
    pub(crate) fs: FsService,
    /// Shared application logger (file + in-memory console buffer).
    pub(crate) log: AppLog,
    /// Bottom status-bar log console drawer state.
    pub(crate) log_console: LogConsoleState,
    /// Remote directory browser state (pure).
    pub(crate) remote: RemoteBrowser,
    /// Remote-view GPUI inputs, scroll state and editor handles.
    pub(crate) remote_ui: RemoteUi,
    /// A home-originated failure that should open the prefilled connection
    /// dialog (profile + message to show in the form error area). Filled by
    /// the engine-event handler (which has no `Window`) and consumed on the
    /// next render.
    pending_connect_dialog: Option<(ProfileId, String)>,
    /// Toasts (bottom-right), drained by the poll timer.
    pub(crate) toasts: ToastQueue,
    /// Root focus target: focused whenever no text input owns focus (e.g. a
    /// context menu is open) so the root Esc handler still receives keys.
    pub(crate) root_focus: FocusHandle,
    /// Default (safe) button focus of the host-key modal.
    pub(crate) hostkey_focus: FocusHandle,
    pub(crate) hostkey_focus_pending: bool,
    /// Default (取消) button focus of the delete confirmation.
    pub(crate) delete_cancel_focus: FocusHandle,
    pub(crate) delete_focus_pending: bool,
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
    ) -> Self {
        let AppServices {
            store,
            settings,
            ssh,
            fs,
            log,
            store_notice,
            settings_notice,
        } = services;
        let root_focus = cx.focus_handle();
        let hostkey_focus = cx.focus_handle();
        let delete_cancel_focus = cx.focus_handle();

        // Remote-view inputs exist for the lifetime of the window; they are
        // only rendered and focused while a session is connected.
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("过滤当前目录"));
        let path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入绝对路径或以 ~ 开头的路径"));
        let input_subscriptions = vec![
            cx.subscribe_in(&filter_input, window, |this, _, event, window, cx| {
                this.on_filter_input_event(event, window, cx)
            }),
            cx.subscribe_in(&path_input, window, |this, _, event, window, cx| {
                this.on_path_input_event(event, window, cx)
            }),
        ];
        let remote_ui = RemoteUi::new(filter_input, path_input, input_subscriptions, &settings);

        // Engine and file-operation events (and toast expiry) are polled on a
        // foreground timer; the UI thread never blocks on the network.
        let poll_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(POLL_INTERVAL_MS))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.poll_engine(window, cx))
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

        let remote = RemoteBrowser::new(
            "/",
            settings.settings().sort,
            settings.settings().show_hidden,
            settings.settings().column_widths,
        );
        let mut this = Self {
            store,
            settings,
            ssh,
            fs,
            log,
            log_console: LogConsoleState::new(),
            remote,
            remote_ui,
            ui: ConnectionUi::new(),
            dialog: None,
            dialog_subscriptions: Vec::new(),
            dialog_focus_pending: false,
            menu: None,
            delete_confirm: None,
            remote_delete: None,
            toasts: ToastQueue::new(),
            root_focus,
            hostkey_focus,
            hostkey_focus_pending: false,
            delete_cancel_focus,
            delete_focus_pending: false,
            pending_connect_dialog: None,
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
            this.toasts
                .push(ToastKind::Warning, notice.message, Instant::now());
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
            this.toasts
                .push(ToastKind::Warning, notice.message, Instant::now());
        }
        this.log_event(
            LogLevel::Info,
            "app",
            raw_event("app_started", &[("version", env!("CARGO_PKG_VERSION"))]),
        );

        if let Some(scenario) = scenario {
            this.apply_scenario(scenario, window, cx);
        }
        this
    }

    // -- engine events -----------------------------------------------------

    /// Drains queued engine / file-operation events and expires toasts (poll
    /// timer).
    fn poll_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Some(event) = self.ssh.try_recv_event() {
            changed = true;
            self.handle_ssh_event(event, window, cx);
        }
        while let Some(event) = self.fs.try_recv_event() {
            changed = true;
            self.handle_fs_event(event, window, cx);
        }
        if self.toasts.expire(Instant::now()) {
            changed = true;
        }
        if self.remote_ui.tick_loading_indicator(&self.remote) {
            changed = true;
        }
        if self.poll_logs(cx) && self.log_console.open {
            changed = true;
        }
        if changed {
            cx.notify();
        }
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
        let signals = self.ui.on_event(&event);
        if is_prompt && self.ui.host_key.is_some() {
            self.hostkey_focus_pending = true;
        }
        for signal in signals {
            match signal {
                UiSignal::Connected(session) => {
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
                    self.dialog = None;
                    self.dialog_subscriptions.clear();
                    self.dialog_focus_pending = false;
                    self.menu = None;
                    self.delete_confirm = None;
                    self.delete_focus_pending = false;
                    self.begin_remote_session(&session, window, cx);
                }
                UiSignal::ConnectFailed { failure, source } => {
                    if should_reopen_connect_dialog(source, &failure.error) {
                        // A home attempt failed because a secret is missing or
                        // unusable (encrypted key without passphrase, stale
                        // passphrase, vanished saved credential): open the
                        // prefilled dialog with the reason in its banner. The
                        // open happens on the next render, which has a Window.
                        self.pending_connect_dialog =
                            Some((failure.profile_id.clone(), failure.user_message()));
                    } else {
                        match source {
                            ConnectSource::Dialog => {
                                // Stay in the dialog with every input preserved.
                                if let Some(dialog) = self.dialog.as_mut() {
                                    dialog.connecting = false;
                                    dialog.form_error = Some(failure.user_message());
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
                    // Passive end of a live session: back to home + reason.
                    self.menu = None;
                    self.delete_confirm = None;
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
            }
        }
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
        if self.ui.pending.is_some() {
            return;
        }
        let Some(profile) = self.store.get(&id).cloned() else {
            return;
        };
        self.menu = None;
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
            .ui
            .start_attempt(profile, profile.display_name(), source)
        {
            return false;
        }
        let request = ConnectRequest::from_profile(profile, credential);
        if !self.ssh.connect(request) {
            self.ui.cancel_pending();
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
                    if let Some(dialog) = self.dialog.as_mut() {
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
        if self.ui.answer_host_key(decision) {
            self.ssh.respond_host_key(decision);
            self.hostkey_focus_pending = false;
            cx.notify();
        }
    }

    /// User disconnect (pill menu 断开连接).
    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        if matches!(self.ui.screen, Screen::Remote(_)) || self.ui.pending.is_some() {
            self.ssh.disconnect();
        }
        cx.notify();
    }

    /// Best-effort disconnect on exit (window close / `--exit-after-ms`).
    fn disconnect_for_exit(&mut self) {
        if matches!(self.ui.screen, Screen::Remote(_)) || self.ui.pending.is_some() {
            self.ssh.disconnect();
        }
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
        self.menu = Some(OpenMenu {
            kind: MenuKind::Profile(profile_id),
            x,
            y,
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
        self.menu = Some(OpenMenu {
            kind: MenuKind::Pill,
            x,
            y,
        });
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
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
        let Some(menu) = self.menu.take() else {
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
                self.open_connect_dialog(DialogMode::New, None, window, cx);
            }
            (MenuAction::Disconnect, MenuKind::Pill) => {
                self.disconnect(cx);
            }
            (MenuAction::DownloadTo, MenuKind::FileRow { .. }) => {
                self.pick_download_dir(window, cx);
            }
            (MenuAction::DownloadToDownloads, MenuKind::FileRow { .. }) => {
                self.download_to_downloads_folder(cx);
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
            (MenuAction::UploadFile, MenuKind::Blank) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx);
            }
            (MenuAction::UploadFolder, MenuKind::Blank) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFolder, window, cx);
            }
            (MenuAction::NewFolder, MenuKind::Blank) => {
                self.start_new_folder(window, cx);
            }
            (MenuAction::RefreshRemote, MenuKind::Blank) => {
                self.remote_refresh(window, cx);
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
        self.menu = None;
        self.delete_confirm = Some(DeleteConfirm {
            profile_id: id.clone(),
            display_name,
        });
        self.delete_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.delete_confirm = None;
        self.delete_focus_pending = false;
        cx.notify();
    }

    /// Confirms the deletion: removes the profile and its saved secrets.
    pub(crate) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.delete_confirm.take() else {
            return;
        };
        self.delete_focus_pending = false;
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
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            self.handle_escape(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.on_remote_shortcut(event, window, cx) {
            cx.stop_propagation();
        }
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.ui.host_key.is_some() {
            self.cancel_host_key(cx);
            return;
        }
        if self.delete_confirm.is_some() {
            self.cancel_delete(cx);
            return;
        }
        if self.remote_delete.is_some() {
            self.cancel_remote_delete(window, cx);
            return;
        }
        if self.dialog.is_some() {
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
                self.dialog_focus_pending = false;
                if let Some(dialog) = self.dialog.as_ref() {
                    set_input(&dialog.name, "linux-lab", window, cx);
                    set_input(&dialog.host, "192.0.2.10", window, cx);
                    set_input(&dialog.port, "22", window, cx);
                    set_input(&dialog.username, "user", window, cx);
                    set_input(&dialog.password, "demo-password", window, cx);
                }
            }
            AutomationScenario::DialogPrivateKey => {
                self.open_connect_dialog(DialogMode::New, None, window, cx);
                self.dialog_focus_pending = false;
                if let Some(dialog) = self.dialog.as_mut() {
                    dialog.auth_method = AuthMethodKind::PrivateKey;
                    dialog.remember_password = false;
                    dialog.remember_passphrase = false;
                }
                if let Some(dialog) = self.dialog.as_ref() {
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
                self.dialog_focus_pending = false;
                if let Some(dialog) = self.dialog.as_ref() {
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
                self.remote.path = "/home/user/empty".to_string();
                self.remote.entries.clear();
                self.remote.visible.clear();
                self.remote.selection.clear();
                self.remote.anchor = None;
                self.remote.load_error = None;
                self.remote.loaded_once = true;
                self.remote.loading = false;
            }
            AutomationScenario::RemoteError => {
                self.apply_connected_scenario(window, cx);
                self.remote.path = "/root/private".to_string();
                self.remote.entries.clear();
                self.remote.visible.clear();
                self.remote.selection.clear();
                self.remote.anchor = None;
                self.remote.load_error = Some(crate::sftp::FsError::new(
                    crate::sftp::FsErrorKind::PermissionDenied,
                ));
                self.remote.loaded_once = true;
                self.remote.loading = false;
            }
            AutomationScenario::RemoteFilterEmpty => {
                self.apply_connected_scenario(window, cx);
                self.remote.set_filter("pdf");
                set_input(&self.remote_ui.filter_input, "pdf", window, cx);
            }
            AutomationScenario::RemoteDeleteConfirm => {
                self.apply_connected_scenario(window, cx);
                let wanted = [
                    "/home/user/project/old_config",
                    "/home/user/project/train.log",
                    "/home/user/project/notes.md",
                ];
                self.remote.selection = wanted.iter().map(|path| path.to_string()).collect();
                self.remote.anchor = Some(wanted[0].to_string());
                let entries = self.remote.selected_entries();
                self.remote_delete = Some(RemoteDeleteConfirm { entries });
                self.delete_focus_pending = false;
            }
            AutomationScenario::RemoteFileMenu => {
                self.apply_connected_scenario(window, cx);
                if let Some(index) = self.remote.visible_index_of("/home/user/project/notes.md") {
                    self.remote.select_only_index(index);
                    self.open_file_menu(index, px(600.), px(400.), window, cx);
                }
            }
            AutomationScenario::RemoteBlankMenu => {
                self.apply_connected_scenario(window, cx);
                self.remote.clear_selection();
                self.open_blank_menu(px(420.), px(400.), window, cx);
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
                self.toggle_log_console(window, cx);
            }
            AutomationScenario::RemoteRename => {
                self.apply_connected_scenario(window, cx);
                if let Some(entry) = self
                    .remote
                    .entries
                    .iter()
                    .find(|entry| entry.path == "/home/user/project/notes.md")
                    .cloned()
                {
                    self.remote.selection.clear();
                    self.remote.selection.insert(entry.path.clone());
                    self.remote.anchor = Some(entry.path.clone());
                    self.start_inline_edit(
                        crate::ui::files::InlineEditKind::Rename,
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
        self.ui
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
        // A home attempt failed for a missing/unusable secret: open the
        // prefilled connection dialog (while still on the home view) with the
        // failure message in its banner and focus on the secret field.
        if let Some((profile_id, message)) = self.pending_connect_dialog.take() {
            if self.store.get(&profile_id).is_some() {
                self.open_connect_dialog(DialogMode::Connect, Some(profile_id), window, cx);
                if let Some(dialog) = self.dialog.as_mut() {
                    dialog.connecting = false;
                    dialog.form_error = Some(message);
                }
            } else {
                // The profile disappeared before the dialog could open.
                self.toasts.push(ToastKind::Error, message, Instant::now());
            }
        }

        let home = matches!(self.ui.screen, Screen::Home);

        // Top bar + main view of the current screen.
        let mut content: Vec<AnyElement> = Vec::new();
        if home {
            content.push(self.render_home_top_bar(cx).into_any_element());
            content.push(self.render_home(cx).into_any_element());
        } else {
            content.push(self.render_remote_top_bar(cx).into_any_element());
            content.push(self.render_remote_body(window, cx).into_any_element());
        }

        // Persistent bottom status bar (all screens) and the upward log
        // console drawer anchored above it.
        content.push(self.render_global_status_bar(cx).into_any_element());
        if let Some(drawer) = self.render_log_console(cx) {
            content.push(drawer);
        }

        // Overlays, bottom to top: toasts, context menu, connection dialog,
        // host-key modal, delete confirmation.
        let mut overlays: Vec<AnyElement> = Vec::new();
        overlays.push(self.render_toast_layer(cx));
        if let Some(layer) = self.render_menu_layer(window, cx) {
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

        v_flex()
            .id("rfm-root")
            .relative()
            .track_focus(&self.root_focus)
            .size_full()
            .bg(rgb(WHITE))
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.on_root_key_down(event, window, cx);
            }))
            .children(content)
            .children(overlays)
    }
}
