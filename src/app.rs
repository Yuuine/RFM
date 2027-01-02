//! Main-window root: shared state, startup wiring, root rendering, and exit.
//!
//! `AppShell` owns window-wide state (stores, logger, tabs, active tab slot,
//! toasts, window geometry/update/focus handles). The polling constant,
//! constructor, toast dismissal, root `Render` and `Drop` stay here; feature
//! modules live under `src/app/`:
//!
//! * `automation` — demo scenario seeding for automation launches;
//! * `connection` — connection dialog actions and SSH event folding;
//! * `events` — foreground engine/transfer event polling;
//! * `lifecycle` — unified close confirmation relay and disconnect lifecycle;
//! * `menu` — context-menu state and actions;
//! * `preferences` — persisted preference and pinned-path actions;
//! * `profiles` — profile duplicate and delete-confirmation actions;
//! * `services` — data-path service initialization before the window exists;
//! * `shortcuts` — root keyboard routing and non-remote shortcut guards;
//! * `update_guards` — update notice/dialog suppression guards for overlays, focus and drag state;
//! * `updates` — update scheduling, background controller and runtime;
//! * `window` — window options, geometry persistence and drag bookkeeping.
//!
//! `POLL_INTERVAL_MS` (~25 ms) drives engine event folding and toast expiry;
//! the UI thread never blocks on network or credential access.

mod automation;
mod connection;
mod events;
mod lifecycle;
mod menu;
mod preferences;
mod profiles;
mod services;
mod shortcuts;
mod update_guards;
mod updates;
mod window;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::config::{
    MAX_SAVED_TABS, ProfileId, ProfileStore, SavedTab, SettingsStore, WindowGeometry,
    format_endpoint,
};
use crate::launch::AutomationScenario;
use crate::logging::{AppLog, LogLevel, raw_event};
use crate::ssh::SshServiceConfig;
use crate::ui::activity::LogConsoleState;
use crate::ui::connection::dialog::DialogMode;
use crate::ui::remote::PinDragState;
use crate::ui::settings::{SettingsFocus, SettingsFocusSlot};
use crate::ui::shell::notifications::{ToastKind, ToastQueue};
use crate::ui::shell::state::{PendingRemote, Screen};
use crate::ui::shell::tabs::{RestoredRemoteLocation, TabDragState, TabEntry, TabId, TabSlot};
use crate::ui::style::palette::{BAR_BG, TEXT};
use crate::ui::system::crash::CrashView;
use window::WindowGeometryDebounce;

pub(crate) use lifecycle::{CloseIntent, PendingCloseConfirm};
pub(crate) use menu::{MenuAction, MenuKind, OpenMenu};
pub(crate) use profiles::DeleteConfirm;
pub use services::AppServices;
pub use window::{window_options, window_options_with_geometry};

/// Engine event / toast expiry poll interval on the UI thread.
const POLL_INTERVAL_MS: u64 = 25;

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
    /// Update scheduling, background controller and prompt runtime.
    pub(crate) update_runtime: updates::UpdateRuntime,
    /// Keyboard focus target for the 自动检查更新 switch.
    pub(crate) settings_auto_check_focus: FocusHandle,
    /// Focus target for the update details/prompt layer.
    pub(crate) update_prompt_focus: FocusHandle,
    /// Window-private update prompt state (keyboard cursor and note summary cache).
    pub(crate) update_prompt_ui: crate::ui::overlays::UpdatePromptUi,
    /// Keyboard focus targets for the settings switches (Tab / Enter / Space).
    pub(crate) settings_show_hidden_focus: FocusHandle,
    pub(crate) settings_remember_focus: FocusHandle,
    pub(crate) settings_remember_tabs_focus: FocusHandle,
    pub(crate) settings_show_permission_focus: FocusHandle,
    pub(crate) settings_show_whats_new_focus: FocusHandle,
    /// Focus targets for settings navigation and update-card actions.
    pub(crate) settings_focus: SettingsFocus,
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
            allow_auto_updates,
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
            update_runtime: updates::UpdateRuntime::new(allow_auto_updates),
            settings_auto_check_focus: cx.focus_handle().tab_stop(true),
            update_prompt_focus: cx.focus_handle(),
            update_prompt_ui: Default::default(),
            settings_show_hidden_focus: cx.focus_handle().tab_stop(true),
            settings_remember_focus: cx.focus_handle().tab_stop(true),
            settings_remember_tabs_focus: cx.focus_handle().tab_stop(true),
            settings_show_permission_focus: cx.focus_handle().tab_stop(true),
            settings_show_whats_new_focus: cx.focus_handle().tab_stop(true),
            settings_focus: SettingsFocus::new(cx),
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

    /// Closes one toast (error close button).
    pub(crate) fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.toasts.dismiss(id) {
            cx.notify();
        }
    }

    /// Maps a focused handle owned by settings controls (including the switch
    /// rows stored directly on `AppShell`) to its mounted-state rule.
    fn settings_focus_slot(&self, focused: &FocusHandle) -> Option<SettingsFocusSlot> {
        if let Some(slot) = self.settings_focus.slot(focused) {
            return Some(slot);
        }
        if focused == &self.settings_show_hidden_focus
            || focused == &self.settings_remember_focus
            || focused == &self.settings_remember_tabs_focus
            || focused == &self.settings_show_permission_focus
        {
            return Some(SettingsFocusSlot::GeneralRow);
        }
        if focused == &self.settings_auto_check_focus
            || focused == &self.settings_show_whats_new_focus
        {
            return Some(SettingsFocusSlot::AboutRow);
        }
        None
    }

    /// If window focus still points at an update prompt, close confirmation or
    /// settings control whose element has unmounted, focus the root view so
    /// keyboard routing keeps working. Text inputs and higher-priority modal
    /// focus targets are left untouched.
    fn restore_unmounted_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        let update_prompt_mounted = self.update_dialog_visible() && !self.update_prompt_blocked();
        let unmounted = if focused == self.update_prompt_focus {
            !update_prompt_mounted
        } else if focused == self.close_cancel_focus {
            self.pending_close_confirm.is_none()
        } else if let Some(slot) = self.settings_focus_slot(&focused) {
            let on_settings = matches!(self.active.ui.screen, Screen::Settings);
            let portable = self.update_install_mode == crate::update::InstallMode::Portable;
            let canceling = self
                .update_cancel
                .load(std::sync::atomic::Ordering::Relaxed);
            !slot.is_mounted(
                on_settings,
                self.settings_section,
                &self.update_state,
                portable,
                canceling,
            )
        } else {
            false
        };
        if unmounted {
            window.focus(&self.root_focus, cx);
        }
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(crash) = &self.crash_view {
            return v_flex().size_full().child(crash.clone()).into_any_element();
        }
        self.restore_unmounted_focus(window, cx);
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
        if let Some(layer) = self.render_update_layer(window, cx) {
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
                drop_view.update(cx, |this, cx| {
                    if this.update_layer_blocks_background() {
                        return;
                    }
                    this.handle_external_drop(&paths, window, cx);
                });
            })
            .on_drag_move::<ExternalPaths>(cx.listener(
                |this, event: &DragMoveEvent<ExternalPaths>, _window, cx| {
                    if this.update_layer_blocks_background() {
                        return;
                    }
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
