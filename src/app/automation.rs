//! Automation scenario seeding for documented CLI review/screenshot launches.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::{AppShell, CloseIntent, PendingCloseConfirm};
use crate::config::{AuthMethod, AuthMethodKind, Profile, ProfileId};
use crate::launch::AutomationScenario;
use crate::logging::{LogLevel, raw_event};
use crate::sftp::{EntryKind, FsEntry, SearchHit};
use crate::ssh::{
    ConnectError, ConnectedInfo, ConnectionState, DisconnectReason, Event, HostKeyPrompt,
    HostKeyPromptKind, ReconnectPhase, ReconnectSnapshot,
};
use crate::ui::connection::dialog::DialogMode;
use crate::ui::connection::state::ConnectSource;
use crate::ui::remote::RemoteDeleteConfirm;
use crate::ui::remote::search::{SearchScope, visible_hits};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::tabs::tab_title;
use crate::ui::system::crash::CrashView;

impl AppShell {
    // -- automation scenarios (screenshots / visual checks only) -------------

    /// Applies `--automation-scenario` through the same handlers the real
    /// flows use, with RFC 5737 demo data only (`192.0.2.x`, `linux-lab`,
    /// `user`).
    pub(super) fn apply_scenario(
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
