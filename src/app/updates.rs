//! In-app update runtime, schedule polling, notifications and controller
//! actions.
//!
//! This module owns the background workers, schedule runtime and update state
//! machine; the prompt layer renders the notice/details dialog and the
//! Settings page renders the About card.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::app::{AppShell, CloseIntent};
use crate::config::{Clock, UpdateSchedule, system_clock};
use crate::logging::{LogLevel, raw_event};
use crate::ui::shell::notifications::ToastKind;
use crate::update::download;
use crate::update::manifest::{MANIFEST_MAX_BYTES, MANIFEST_URL};
use crate::update::{
    InstallMode, UpdateError, UpdateErrorKind, UpdateEvent, UpdateManifest, UpdateState,
};

/// Do not contact the network for an automatic check immediately after launch.
const AUTO_CHECK_STARTUP_DELAY: Duration = Duration::from_secs(30);
/// Low-frequency cadence for evaluating the wall-clock schedule while idle.
const AUTO_CHECK_POLL_INTERVAL: Duration = Duration::from_secs(60);
/// How long the non-focus-stealing update notice stays on screen.
const UPDATE_NOTICE_DURATION: Duration = Duration::from_secs(10);
/// Retry cadence for a notice or manual details prompt that was deferred by a
/// modal dialog, text editing, drag or toast.
const UPDATE_PROMPT_RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// After failing to persist a check result, wait before checking again so a
/// read-only settings file cannot trigger a network retry storm.
const SCHEDULE_PERSIST_RETRY_DELAY: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
enum UpdateNoticeState {
    Pending { version: String },
    Visible { version: String, hide_at: Instant },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManualCheckAction {
    ReuseInFlight,
    Start,
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisconnectFailureStage {
    Check,
    Download,
}

impl DisconnectFailureStage {
    fn key(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Download => "download",
        }
    }
}

enum CheckOutcome {
    Ignored,
    Available(UpdateManifest),
    UpToDate,
    Failed(UpdateError),
}

/// In-memory runtime for update checks and prompts.
///
/// `poll_update` only compares monotonic deadlines on each 25 ms tick. The
/// wall clock and schedule policy are consulted at most at the low-frequency
/// auto-check deadline, when a worker reports a result, or on an explicit
/// user action.
pub(crate) struct UpdateRuntime {
    /// Release notes expanded inside the open details dialog (UI state).
    pub(crate) expanded: bool,
    /// Whether the dialog UI should focus its primary control on the next
    /// frame (opening the dialog never focuses from the notice itself).
    pub(crate) focus_pending: bool,
    /// Whether the update details dialog is open.
    dialog_open: bool,
    allow_auto: bool,
    clock: Arc<dyn Clock>,
    wall_now: u64,
    next_auto_check_at: Option<Instant>,
    next_prompt_check_at: Option<Instant>,
    notice: Option<UpdateNoticeState>,
    notice_attempted_version: Option<String>,
    auto_notice_version: Option<String>,
    manual_check_requested: bool,
    manual_dialog_pending: bool,
    /// State before the running check; failures restore existing available
    /// or retryable manifests instead of discarding them.
    check_previous_state: Option<UpdateState>,
    schedule_persist_hold_until: Option<Instant>,
}

impl UpdateRuntime {
    pub(crate) fn new(allow_auto: bool) -> Self {
        Self::at(allow_auto, Instant::now(), system_clock())
    }

    fn at(allow_auto: bool, now: Instant, clock: Arc<dyn Clock>) -> Self {
        let wall_now = clock.now_unix_secs();
        Self {
            expanded: false,
            focus_pending: false,
            dialog_open: false,
            allow_auto,
            clock,
            wall_now,
            next_auto_check_at: allow_auto.then(|| now + AUTO_CHECK_STARTUP_DELAY),
            next_prompt_check_at: None,
            notice: None,
            notice_attempted_version: None,
            auto_notice_version: None,
            manual_check_requested: false,
            manual_dialog_pending: false,
            check_previous_state: None,
            schedule_persist_hold_until: None,
        }
    }

    fn now_unix(&self) -> u64 {
        self.clock.now_unix_secs()
    }

    fn show_dialog(&mut self) {
        self.dialog_open = true;
        self.expanded = false;
        self.focus_pending = true;
        self.manual_dialog_pending = false;
    }

    fn hide_dialog(&mut self) {
        self.dialog_open = false;
        self.expanded = false;
        self.focus_pending = false;
        self.manual_dialog_pending = false;
    }

    fn auto_checks_enabled(&self, schedule: &UpdateSchedule) -> bool {
        self.allow_auto && schedule.auto_check
    }

    fn has_runtime_work(&self) -> bool {
        self.next_auto_check_at.is_some()
            || self.next_prompt_check_at.is_some()
            || matches!(self.notice, Some(UpdateNoticeState::Visible { .. }))
    }

    fn auto_tick_due(&self, now: Instant) -> bool {
        self.next_auto_check_at.is_some_and(|at| now >= at)
    }

    fn prompt_tick_due(&self, now: Instant) -> bool {
        self.next_prompt_check_at.is_some_and(|at| now >= at)
    }

    fn notice_visible(&self) -> bool {
        matches!(self.notice, Some(UpdateNoticeState::Visible { .. }))
    }

    fn pending_notice_version(&self) -> Option<&str> {
        match &self.notice {
            Some(UpdateNoticeState::Pending { version }) => Some(version),
            _ => None,
        }
    }

    fn visible_notice_version(&self) -> Option<&str> {
        match &self.notice {
            Some(UpdateNoticeState::Visible { version, .. }) => Some(version),
            _ => None,
        }
    }

    fn clear_notice(&mut self) -> bool {
        let was_visible = self.notice_visible();
        let had_notice = self.notice.take().is_some();
        if had_notice && !self.manual_dialog_pending {
            self.next_prompt_check_at = None;
        }
        was_visible
    }

    fn defer_prompt(&mut self, now: Instant) {
        self.next_prompt_check_at = Some(now + UPDATE_PROMPT_RETRY_INTERVAL);
    }

    /// Advances the visible-notice timer from the low-frequency prompt guard.
    /// While the notice is obscured or the window is inactive, the remaining
    /// time is reset instead of letting the notice expire unseen.
    fn guard_visible_notice(&mut self, now: Instant, showable: bool) -> bool {
        let Some(UpdateNoticeState::Visible { hide_at, .. }) = &mut self.notice else {
            return false;
        };
        if !showable {
            *hide_at = now + UPDATE_NOTICE_DURATION;
            self.next_prompt_check_at = Some(now + UPDATE_PROMPT_RETRY_INTERVAL);
            return false;
        }
        if now >= *hide_at {
            return self.clear_notice();
        }
        self.next_prompt_check_at = Some(now + UPDATE_PROMPT_RETRY_INTERVAL);
        false
    }

    fn show_pending_notice(&mut self, now: Instant) -> bool {
        let Some(UpdateNoticeState::Pending { version }) = &self.notice else {
            return false;
        };
        let version = version.clone();
        self.notice = Some(UpdateNoticeState::Visible {
            version,
            hide_at: now + UPDATE_NOTICE_DURATION,
        });
        self.next_prompt_check_at = Some(now + UPDATE_PROMPT_RETRY_INTERVAL);
        true
    }

    /// Queues at most one lightweight notice for an automatically discovered
    /// version, respecting skip/snooze/auto-check policy and a currently open
    /// details dialog.
    fn sync_auto_notice(
        &mut self,
        now: Instant,
        now_wall: u64,
        schedule: &UpdateSchedule,
        available_version: Option<&str>,
        dialog_open: bool,
    ) -> bool {
        self.wall_now = now_wall;
        let Some(version) = available_version else {
            self.auto_notice_version = None;
            return self.clear_notice();
        };
        let mut changed = false;
        let stale_notice = match &self.notice {
            Some(UpdateNoticeState::Pending {
                version: pending_version,
            })
            | Some(UpdateNoticeState::Visible {
                version: pending_version,
                ..
            }) => pending_version != version,
            None => false,
        };
        if stale_notice {
            changed |= self.clear_notice();
        }
        if self.auto_notice_version.as_deref() != Some(version)
            || dialog_open
            || self.manual_dialog_pending
        {
            return changed;
        }
        if self.notice_attempted_version.as_deref() == Some(version) {
            return changed;
        }
        if !schedule.can_notify(version, now_wall) {
            return changed;
        }
        self.notice = Some(UpdateNoticeState::Pending {
            version: version.to_string(),
        });
        self.notice_attempted_version = Some(version.to_string());
        self.next_prompt_check_at = Some(now);
        true
    }

    /// Evaluates one low-frequency automatic-check deadline. Returns `true`
    /// when the caller should start a background check now.
    fn evaluate_auto_check(
        &mut self,
        now: Instant,
        now_wall: u64,
        schedule: &UpdateSchedule,
        state: &UpdateState,
        prompts_blocked: bool,
        notice_on_screen: bool,
    ) -> bool {
        let Some(deadline) = self.next_auto_check_at else {
            return false;
        };
        if now < deadline {
            return false;
        }
        self.wall_now = now_wall;
        if !self.auto_checks_enabled(schedule) {
            self.next_auto_check_at = None;
            return false;
        }
        if let Some(hold_until) = self.schedule_persist_hold_until {
            if now < hold_until {
                self.next_auto_check_at = Some(hold_until);
                return false;
            }
            self.schedule_persist_hold_until = None;
        }
        // Only a notice that is actually on screen protects Available from
        // being refreshed. A pending or obscured notice is superseded by the
        // due check and can be shown again for the refreshed result.
        let notice_blocks_refresh = notice_on_screen && matches!(state, UpdateState::Available(_));
        let blocked = prompts_blocked
            || self.dialog_open
            || self.manual_dialog_pending
            || notice_blocks_refresh;
        if blocked || !auto_check_allowed_by_state(state) || !schedule.is_due(now_wall) {
            self.next_auto_check_at = Some(now + AUTO_CHECK_POLL_INTERVAL);
            return false;
        }
        if self.notice.is_some() {
            let _ = self.clear_notice();
            self.notice_attempted_version = None;
        }
        self.next_auto_check_at = None;
        self.manual_check_requested = false;
        true
    }

    fn reschedule_auto_poll(&mut self, now: Instant, schedule: &UpdateSchedule) {
        if !self.auto_checks_enabled(schedule) {
            self.next_auto_check_at = None;
            return;
        }
        if let Some(hold_until) = self.schedule_persist_hold_until
            && now < hold_until
        {
            self.next_auto_check_at = Some(hold_until);
            return;
        }
        self.schedule_persist_hold_until = None;
        self.next_auto_check_at = Some(now + AUTO_CHECK_POLL_INTERVAL);
    }

    fn arm_auto_check_after_terminal(
        &mut self,
        now: Instant,
        schedule: &UpdateSchedule,
        persistence_failed: bool,
    ) {
        if persistence_failed {
            let hold_until = now + SCHEDULE_PERSIST_RETRY_DELAY;
            self.schedule_persist_hold_until = Some(hold_until);
            self.next_auto_check_at = if self.auto_checks_enabled(schedule) {
                Some(hold_until)
            } else {
                None
            };
            return;
        }
        self.schedule_persist_hold_until = None;
        self.reschedule_auto_poll(now, schedule);
    }

    /// Applies a successfully persisted automatic-check setting.
    fn apply_auto_check_setting(&mut self, enabled: bool, now: Instant) -> bool {
        if enabled {
            self.schedule_persist_hold_until = None;
            self.next_auto_check_at = if self.allow_auto {
                Some(now + AUTO_CHECK_STARTUP_DELAY)
            } else {
                None
            };
            false
        } else {
            self.next_auto_check_at = None;
            let changed = self.clear_notice();
            if !self.manual_dialog_pending {
                self.next_prompt_check_at = None;
            }
            changed
        }
    }
}

fn available_update_version(state: &UpdateState) -> Option<&str> {
    match state {
        UpdateState::Available(manifest) => Some(&manifest.version),
        _ => None,
    }
}

fn manifest_version(state: &UpdateState) -> Option<&str> {
    match state {
        UpdateState::Available(manifest)
        | UpdateState::Downloading { manifest, .. }
        | UpdateState::Verifying(manifest)
        | UpdateState::Ready { manifest, .. } => Some(&manifest.version),
        UpdateState::Error {
            manifest: Some(manifest),
            ..
        } => Some(&manifest.version),
        _ => None,
    }
}

fn badge_visible_for(schedule: &UpdateSchedule, state: &UpdateState, now_wall: u64) -> bool {
    manifest_version(state).is_some_and(|version| schedule.can_notify(version, now_wall))
}

fn auto_check_allowed_by_state(state: &UpdateState) -> bool {
    matches!(
        state,
        UpdateState::Idle
            | UpdateState::UpToDate
            | UpdateState::Available(_)
            | UpdateState::Error { manifest: None, .. }
    )
}

/// Restores a quiet prior state after a failed automatic check. Error states
/// are never carried over, so an old error message cannot look like the
/// result of this attempt.
fn auto_failure_state(previous: Option<&UpdateState>) -> UpdateState {
    match previous {
        Some(UpdateState::Available(manifest)) => UpdateState::Available(manifest.clone()),
        Some(UpdateState::UpToDate) => UpdateState::UpToDate,
        _ => UpdateState::Idle,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CheckFailureOutcome {
    state: UpdateState,
    toast: Option<String>,
    clears_notice: bool,
}

fn check_failure_outcome(
    manual: bool,
    previous: Option<&UpdateState>,
    message: String,
) -> CheckFailureOutcome {
    if !manual {
        return CheckFailureOutcome {
            state: auto_failure_state(previous),
            toast: None,
            clears_notice: false,
        };
    }
    match previous {
        Some(state @ UpdateState::Available(_))
        | Some(
            state @ UpdateState::Error {
                manifest: Some(_), ..
            },
        ) => CheckFailureOutcome {
            state: state.clone(),
            toast: Some(format!("检查更新失败：{message}")),
            clears_notice: false,
        },
        _ => CheckFailureOutcome {
            state: UpdateState::Error {
                message,
                manifest: None,
            },
            toast: None,
            clears_notice: true,
        },
    }
}

fn download_failure_toast(dialog_open: bool, message: &str) -> Option<String> {
    (!dialog_open).then(|| format!("更新下载失败：{message}"))
}

fn manual_detail_prompt_allowed(
    prompt_blocked: bool,
    window_visible: bool,
    window_active: bool,
) -> bool {
    !prompt_blocked && window_visible && window_active
}

fn manual_check_action(
    state: &UpdateState,
    dialog_open: bool,
    prompt_blocked: bool,
    manual_dialog_pending: bool,
) -> ManualCheckAction {
    if matches!(state, UpdateState::Checking) {
        return ManualCheckAction::ReuseInFlight;
    }
    let dialog_can_retry = matches!(
        state,
        UpdateState::Idle | UpdateState::Error { manifest: None, .. }
    );
    if state.is_busy()
        || matches!(state, UpdateState::Ready { .. })
        || (dialog_open && !dialog_can_retry)
        || prompt_blocked
        || manual_dialog_pending
    {
        return ManualCheckAction::Ignore;
    }
    ManualCheckAction::Start
}

fn worker_disconnect_failure(state: &UpdateState) -> Option<(DisconnectFailureStage, UpdateState)> {
    match state {
        UpdateState::Checking => Some((
            DisconnectFailureStage::Check,
            UpdateState::Error {
                message: "更新检查意外中断，请重试".to_string(),
                manifest: None,
            },
        )),
        UpdateState::Downloading { manifest, .. } | UpdateState::Verifying(manifest) => Some((
            DisconnectFailureStage::Download,
            UpdateState::Error {
                message: "下载意外中断，请重试".to_string(),
                manifest: Some(manifest.clone()),
            },
        )),
        _ => None,
    }
}

fn classify_check_result(
    state: &UpdateState,
    result: Result<UpdateManifest, UpdateError>,
) -> CheckOutcome {
    if !matches!(state, UpdateState::Checking) {
        return CheckOutcome::Ignored;
    }
    match result {
        Ok(manifest) => match manifest.is_newer_than(env!("CARGO_PKG_VERSION")) {
            Ok(true) => CheckOutcome::Available(manifest),
            Ok(false) => CheckOutcome::UpToDate,
            Err(error) => CheckOutcome::Failed(error),
        },
        Err(error) => CheckOutcome::Failed(error),
    }
}

impl AppShell {
    fn refresh_update_wall_now(&mut self) -> u64 {
        let now = self.update_runtime.now_unix();
        self.update_runtime.wall_now = now;
        now
    }

    /// Starts a manual background manifest check. Reuses an in-flight check,
    /// and never preempts a download, verification, ready installer or an
    /// open dialog.
    pub(crate) fn start_update_check(&mut self, cx: &mut Context<Self>) {
        match manual_check_action(
            &self.update_state,
            self.update_runtime.dialog_open,
            self.update_prompt_blocked(),
            self.update_runtime.manual_dialog_pending,
        ) {
            ManualCheckAction::ReuseInFlight => {
                self.update_runtime.manual_check_requested = true;
                cx.notify();
            }
            ManualCheckAction::Ignore => {}
            ManualCheckAction::Start => {
                let now = Instant::now();
                self.begin_update_check(true, now);
                cx.notify();
            }
        }
    }

    fn begin_update_check(&mut self, manual: bool, now: Instant) -> bool {
        if self.update_state.is_busy() {
            return false;
        }
        if manual {
            let _ = self.update_runtime.clear_notice();
            self.update_runtime.next_prompt_check_at = None;
        }
        self.update_runtime.manual_dialog_pending = false;
        self.update_runtime.manual_check_requested = manual;
        let previous_state = Some(self.update_state.clone());
        self.update_runtime.check_previous_state = previous_state;
        self.update_runtime.next_auto_check_at = None;
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        self.update_state = UpdateState::Checking;
        let fetcher = self.update_fetcher.clone();
        let spawned = std::thread::Builder::new()
            .name("rfm-update-check".to_string())
            .spawn(move || {
                let result = fetcher
                    .fetch_manifest(MANIFEST_URL, MANIFEST_MAX_BYTES, &cancel)
                    .and_then(|bytes| UpdateManifest::parse(&bytes));
                let _ = tx.send(UpdateEvent::Checked(result));
            });
        match spawned {
            Err(error) => {
                self.update_rx = None;
                self.fail_check_attempt("spawn", format!("无法启动更新检查：{error}"), now);
            }
            Ok(_) => {
                self.log_event(
                    LogLevel::Info,
                    "update",
                    raw_event(
                        "update_check",
                        &[("action", "start"), ("version", env!("CARGO_PKG_VERSION"))],
                    ),
                );
            }
        }
        true
    }

    fn fail_check_attempt(&mut self, kind: &str, manual_message: String, now: Instant) {
        let manual = self.update_runtime.manual_check_requested;
        let previous = self.update_runtime.check_previous_state.take();
        self.log_event(
            LogLevel::Warn,
            "update",
            raw_event("update_failed", &[("stage", "check"), ("kind", kind)]),
        );
        let outcome = check_failure_outcome(manual, previous.as_ref(), manual_message);
        self.update_state = outcome.state;
        if outcome.clears_notice {
            self.update_runtime.auto_notice_version = None;
            self.update_runtime.notice_attempted_version = None;
            let _ = self.update_runtime.clear_notice();
            self.update_runtime.next_prompt_check_at = None;
        }
        if let Some(message) = outcome.toast {
            self.toasts.push(ToastKind::Error, message, Instant::now());
        }
        self.update_runtime.manual_check_requested = false;
        self.update_runtime.manual_dialog_pending = false;
        let now_wall = self.refresh_update_wall_now();
        let persisted = self.persist_check_schedule(false, now_wall);
        let schedule = self.settings.settings().update_schedule.clone();
        self.update_runtime
            .arm_auto_check_after_terminal(now, &schedule, !persisted);
    }

    fn persist_check_schedule(&mut self, success: bool, now_wall: u64) -> bool {
        let result = self.settings.update(|settings| {
            if success {
                settings.update_schedule.record_success(now_wall);
            } else {
                settings.update_schedule.record_failure(now_wall);
            }
        });
        match result {
            Ok(()) => true,
            Err(_) => {
                self.log_event(
                    LogLevel::Warn,
                    "update",
                    raw_event(
                        "update_failed",
                        &[("stage", "schedule"), ("kind", "persist")],
                    ),
                );
                false
            }
        }
    }

    fn notify_download_failure(&mut self, message: &str) {
        if let Some(toast) = download_failure_toast(self.update_runtime.dialog_open, message) {
            self.toasts.push(ToastKind::Error, toast, Instant::now());
        }
    }

    /// Starts downloading the installer for the available update.
    pub(crate) fn start_update_download(&mut self, cx: &mut Context<Self>) {
        let manifest = match &self.update_state {
            UpdateState::Available(manifest) => manifest.clone(),
            UpdateState::Error {
                manifest: Some(manifest),
                ..
            } => manifest.clone(),
            _ => return,
        };
        if self.update_install_mode == InstallMode::Portable {
            self.open_release_page(cx);
            return;
        }
        let _ = self.update_runtime.clear_notice();
        self.update_runtime.next_prompt_check_at = None;
        self.update_runtime.manual_dialog_pending = false;
        self.update_runtime.auto_notice_version = None;
        self.update_runtime.check_previous_state = None;
        let asset = manifest.assets.installer.clone();
        let version = manifest.version.clone();
        let version_log = version.clone();
        let root = download::updates_root_dir();
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        self.update_state = UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 0,
            total: asset.size,
        };
        let fetcher = self.update_fetcher.clone();
        let spawned = std::thread::Builder::new()
            .name("rfm-update-download".to_string())
            .spawn(move || {
                let progress_tx = tx.clone();
                let result = (|| -> Result<std::path::PathBuf, UpdateError> {
                    let downloaded = download::download_part(
                        fetcher.as_ref(),
                        &asset,
                        &version,
                        &root,
                        &cancel,
                        &mut |received, total| {
                            let _ =
                                progress_tx.send(UpdateEvent::DownloadProgress { received, total });
                        },
                    )?;
                    let _ = tx.send(UpdateEvent::DownloadVerifying);
                    download::verify_and_finalize(downloaded, &asset)
                })();
                let _ = tx.send(UpdateEvent::DownloadFinished(result));
            });
        if let Err(error) = spawned {
            self.update_rx = None;
            let message = format!("无法启动更新下载：{error}");
            self.notify_download_failure(&message);
            self.update_state = UpdateState::Error {
                message,
                manifest: Some(manifest),
            };
            self.log_event(
                LogLevel::Warn,
                "update",
                raw_event("update_failed", &[("stage", "download"), ("kind", "spawn")]),
            );
            let now = Instant::now();
            let schedule = self.settings.settings().update_schedule.clone();
            self.update_runtime.reschedule_auto_poll(now, &schedule);
        } else {
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event(
                    "update_download",
                    &[("action", "start"), ("version", &version_log)],
                ),
            );
        }
        cx.notify();
    }

    /// Requests cancellation of an in-flight download. The state returns to
    /// `Available` when the worker finishes cleaning up its `.part` file.
    pub(crate) fn cancel_update_download(&mut self, cx: &mut Context<Self>) {
        if matches!(self.update_state, UpdateState::Downloading { .. }) {
            self.update_cancel.store(true, Ordering::SeqCst);
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event("update_cancel", &[("stage", "download")]),
            );
            cx.notify();
        }
    }

    /// Opens the GitHub Releases page in the default browser.
    pub(crate) fn open_release_page(&mut self, cx: &mut Context<Self>) {
        cx.open_url(crate::update::RELEASES_PAGE_URL);
        self.log_event(
            LogLevel::Info,
            "update",
            raw_event("update_open_releases", &[]),
        );
    }

    /// Drains update worker events and driving deadlines (called from the
    /// 25 ms poll loop).
    pub(crate) fn poll_update(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let mut changed = self.drain_update_worker(now);
        if self.update_runtime.has_runtime_work() {
            changed |= self.poll_update_runtime(window, now, cx);
        }
        if changed {
            cx.notify();
        }
        changed
    }

    fn drain_update_worker(&mut self, now: Instant) -> bool {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.update_rx {
            loop {
                match rx.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.update_rx = None;
        }
        let mut changed = false;
        for event in events {
            changed |= self.handle_update_event(event, now);
        }
        if disconnected {
            changed |= self.handle_update_worker_disconnected(now);
        }
        changed
    }

    fn poll_update_runtime(
        &mut self,
        window: &mut Window,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        // Prompts run before the low-frequency auto tick so an allowed notice
        // claimed this tick is recognized as on screen by the refresh gate.
        if self.update_runtime.prompt_tick_due(now) {
            changed |= self.poll_update_prompt_tick(window, now, cx);
        }
        if self.update_runtime.auto_tick_due(now) {
            changed |= self.poll_update_auto_tick(window, now, cx);
        }
        changed
    }

    fn poll_update_auto_tick(
        &mut self,
        window: &Window,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> bool {
        let schedule = self.settings.settings().update_schedule.clone();
        let now_wall = self.refresh_update_wall_now();
        let available = available_update_version(&self.update_state).map(str::to_owned);
        let dialog_open = self.update_runtime.dialog_open;
        let notice_changed = self.update_runtime.sync_auto_notice(
            now,
            now_wall,
            &schedule,
            available.as_deref(),
            dialog_open,
        );
        let prompts_blocked = self.update_prompt_blocked();
        let notice_on_screen = !prompts_blocked
            && self.update_runtime.notice_visible()
            && self.update_notice_allowed(window, cx);
        let start = self.update_runtime.evaluate_auto_check(
            now,
            now_wall,
            &schedule,
            &self.update_state,
            prompts_blocked,
            notice_on_screen,
        );
        if start {
            return self.begin_update_check(false, now);
        }
        notice_changed
    }

    fn poll_update_prompt_tick(
        &mut self,
        window: &Window,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.update_runtime.manual_dialog_pending {
            self.update_runtime.next_prompt_check_at = None;
            let available = matches!(self.update_state, UpdateState::Available(_));
            if !available || self.update_runtime.dialog_open {
                self.update_runtime.manual_dialog_pending = false;
                return false;
            }
            if !manual_detail_prompt_allowed(
                self.update_prompt_blocked(),
                window.is_visible(),
                window.is_window_active(),
            ) {
                self.update_runtime.defer_prompt(now);
                return false;
            }
            self.update_runtime.show_dialog();
            let _ = self.update_runtime.clear_notice();
            self.update_runtime.next_prompt_check_at = None;
            return true;
        }
        if let Some(version) = self
            .update_runtime
            .visible_notice_version()
            .map(str::to_owned)
        {
            if available_update_version(&self.update_state) != Some(version.as_str()) {
                return self.update_runtime.clear_notice();
            }
            let showable = !self.update_prompt_blocked() && self.update_notice_allowed(window, cx);
            return self.update_runtime.guard_visible_notice(now, showable);
        }
        let Some(version) = self
            .update_runtime
            .pending_notice_version()
            .map(str::to_owned)
        else {
            self.update_runtime.next_prompt_check_at = None;
            return false;
        };
        self.update_runtime.next_prompt_check_at = None;
        let available = available_update_version(&self.update_state);
        let schedule = self.settings.settings().update_schedule.clone();
        if available != Some(version.as_str())
            || self.update_runtime.dialog_open
            || !schedule.can_notify(&version, self.update_runtime.wall_now)
        {
            let _ = self.update_runtime.clear_notice();
            return false;
        }
        if !self.update_notice_allowed(window, cx) {
            self.update_runtime.defer_prompt(now);
            return false;
        }
        self.update_runtime.show_pending_notice(now)
    }

    fn handle_update_event(&mut self, event: UpdateEvent, now: Instant) -> bool {
        match event {
            UpdateEvent::Checked(result) => {
                let manual = self.update_runtime.manual_check_requested;
                match classify_check_result(&self.update_state, result) {
                    CheckOutcome::Ignored => false,
                    CheckOutcome::Available(manifest) => {
                        let version = manifest.version.clone();
                        let now_wall = self.refresh_update_wall_now();
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event(
                                "update_check",
                                &[("result", "available"), ("version", &version)],
                            ),
                        );
                        self.update_state = UpdateState::Available(manifest);
                        let persisted = self.persist_check_schedule(true, now_wall);
                        self.update_runtime.manual_check_requested = false;
                        self.update_runtime.check_previous_state = None;
                        self.update_runtime.auto_notice_version = Some(version.clone());
                        if manual {
                            self.update_runtime.manual_dialog_pending = false;
                            let _ = self.update_runtime.clear_notice();
                            if self.update_runtime.dialog_open {
                                self.update_runtime.next_prompt_check_at = None;
                            } else {
                                self.update_runtime.manual_dialog_pending = true;
                                self.update_runtime.next_prompt_check_at = Some(now);
                            }
                        } else {
                            self.update_runtime.manual_dialog_pending = false;
                            let schedule = self.settings.settings().update_schedule.clone();
                            let dialog_open = self.update_runtime.dialog_open;
                            let _ = self.update_runtime.sync_auto_notice(
                                now,
                                now_wall,
                                &schedule,
                                Some(&version),
                                dialog_open,
                            );
                        }
                        let schedule = self.settings.settings().update_schedule.clone();
                        self.update_runtime
                            .arm_auto_check_after_terminal(now, &schedule, !persisted);
                        true
                    }
                    CheckOutcome::UpToDate => {
                        let now_wall = self.refresh_update_wall_now();
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event("update_check", &[("result", "up_to_date")]),
                        );
                        self.update_state = UpdateState::UpToDate;
                        let persisted = self.persist_check_schedule(true, now_wall);
                        self.update_runtime.manual_check_requested = false;
                        self.update_runtime.manual_dialog_pending = false;
                        self.update_runtime.check_previous_state = None;
                        self.update_runtime.auto_notice_version = None;
                        self.update_runtime.notice_attempted_version = None;
                        let _ = self.update_runtime.clear_notice();
                        self.update_runtime.next_prompt_check_at = None;
                        let schedule = self.settings.settings().update_schedule.clone();
                        self.update_runtime
                            .arm_auto_check_after_terminal(now, &schedule, !persisted);
                        true
                    }
                    CheckOutcome::Failed(error) => {
                        self.fail_check_attempt(error.kind.key(), error.message, now);
                        true
                    }
                }
            }
            UpdateEvent::DownloadProgress { received, total } => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. } => manifest.clone(),
                    _ => return false,
                };
                self.update_state = UpdateState::Downloading {
                    manifest,
                    received,
                    total,
                };
                true
            }
            UpdateEvent::DownloadVerifying => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. } => manifest.clone(),
                    _ => return false,
                };
                self.update_state = UpdateState::Verifying(manifest);
                true
            }
            UpdateEvent::DownloadFinished(result) => {
                let manifest = match &self.update_state {
                    UpdateState::Downloading { manifest, .. }
                    | UpdateState::Verifying(manifest) => manifest.clone(),
                    _ => return false,
                };
                let cancel_requested = self.update_cancel.load(Ordering::Relaxed);
                match result {
                    Ok(installer_path) => {
                        self.log_event(
                            LogLevel::Info,
                            "update",
                            raw_event(
                                "update_download",
                                &[("result", "verified"), ("version", &manifest.version)],
                            ),
                        );
                        self.toasts.push(
                            ToastKind::Success,
                            format!("v{} 更新包已下载并校验通过", manifest.version),
                            Instant::now(),
                        );
                        self.update_state = UpdateState::Ready {
                            manifest,
                            installer_path,
                        };
                    }
                    Err(error) if error.kind == UpdateErrorKind::Canceled || cancel_requested => {
                        self.update_state = UpdateState::Available(manifest);
                    }
                    Err(error) => {
                        self.log_event(
                            LogLevel::Warn,
                            "update",
                            raw_event(
                                "update_failed",
                                &[("stage", "download"), ("kind", error.kind.key())],
                            ),
                        );
                        self.notify_download_failure(&error.message);
                        self.update_state = UpdateState::Error {
                            message: error.message,
                            manifest: Some(manifest),
                        };
                    }
                }
                let schedule = self.settings.settings().update_schedule.clone();
                self.update_runtime.reschedule_auto_poll(now, &schedule);
                true
            }
        }
    }

    fn handle_update_worker_disconnected(&mut self, now: Instant) -> bool {
        let Some((stage, state)) = worker_disconnect_failure(&self.update_state) else {
            return false;
        };
        match stage {
            DisconnectFailureStage::Check => {
                self.fail_check_attempt("worker", "更新检查意外中断，请重试".to_string(), now);
            }
            DisconnectFailureStage::Download => {
                let (message, manifest) = match state {
                    UpdateState::Error {
                        message,
                        manifest: Some(manifest),
                    } => (message, manifest),
                    _ => return false,
                };
                if self.update_cancel.load(Ordering::Relaxed) {
                    self.update_state = UpdateState::Available(manifest);
                } else {
                    self.log_event(
                        LogLevel::Warn,
                        "update",
                        raw_event(
                            "update_failed",
                            &[("stage", stage.key()), ("kind", "worker")],
                        ),
                    );
                    self.notify_download_failure(&message);
                    self.update_state = UpdateState::Error {
                        message,
                        manifest: Some(manifest),
                    };
                }
                self.update_runtime.check_previous_state = None;
                let _ = self.update_runtime.clear_notice();
                self.update_runtime.next_prompt_check_at = None;
                let schedule = self.settings.settings().update_schedule.clone();
                self.update_runtime.reschedule_auto_poll(now, &schedule);
            }
        }
        true
    }

    /// Install button handler: portable builds open the release page;
    /// installed builds go through the close confirmation before launching
    /// the installer and exiting.
    pub(crate) fn request_install_update(&mut self, cx: &mut Context<Self>) {
        let ready = matches!(self.update_state, UpdateState::Ready { .. });
        if !ready {
            return;
        }
        if self.update_install_mode == InstallMode::Portable {
            self.open_release_page(cx);
            return;
        }
        if self.guard_close(CloseIntent::InstallUpdate, cx) {
            self.begin_update_install(cx);
        }
    }

    pub(crate) fn begin_update_install(&mut self, cx: &mut Context<Self>) {
        let (path, version, notes, published_at) = match &self.update_state {
            UpdateState::Ready {
                manifest,
                installer_path,
            } => (
                installer_path.clone(),
                manifest.version.clone(),
                manifest.notes.clone(),
                manifest.published_at.clone(),
            ),
            _ => return,
        };
        match crate::update::install::launch_installer(&path) {
            Ok(()) => {
                // Cache the manifest notes so the new version can show the
                // 新功能 page once on its first start.
                let _ = self.settings.update(|settings| {
                    settings.pending_whats_new = Some(crate::config::WhatsNewEntry {
                        version: version.clone(),
                        published_at,
                        notes,
                    });
                });
                self.log_event(
                    LogLevel::Info,
                    "update",
                    raw_event("update_install", &[("version", &version)]),
                );
                self.disconnect_all();
                cx.quit();
            }
            Err(error) => {
                self.log_event(
                    LogLevel::Warn,
                    "update",
                    raw_event(
                        "update_failed",
                        &[("stage", "install"), ("kind", error.kind.key())],
                    ),
                );
                self.toasts
                    .push(ToastKind::Error, error.message, Instant::now());
                cx.notify();
            }
        }
    }

    pub(crate) fn update_badge_visible(&self) -> bool {
        badge_visible_for(
            &self.settings.settings().update_schedule,
            &self.update_state,
            self.update_runtime.wall_now,
        )
    }

    pub(crate) fn update_dialog_visible(&self) -> bool {
        self.update_runtime.dialog_open
    }

    pub(crate) fn update_notice_visible(&self) -> bool {
        self.update_runtime.notice_visible()
    }

    pub(crate) fn open_update_dialog(&mut self, cx: &mut Context<Self>) {
        self.update_runtime.show_dialog();
        let _ = self.update_runtime.clear_notice();
        self.update_runtime.next_prompt_check_at = None;
        cx.notify();
    }

    pub(crate) fn dismiss_update_dialog(&mut self, cx: &mut Context<Self>) {
        let available_version = match &self.update_state {
            UpdateState::Available(manifest) => Some(manifest.version.clone()),
            _ => None,
        };
        self.update_runtime.hide_dialog();
        let _ = self.update_runtime.clear_notice();
        self.update_runtime.next_prompt_check_at = None;
        if let Some(version) = available_version {
            let now_wall = self.refresh_update_wall_now();
            let result = self
                .settings
                .update(|settings| settings.update_schedule.snooze(&version, now_wall));
            match result {
                Ok(()) => {
                    self.update_runtime.notice_attempted_version = None;
                }
                Err(error) => {
                    self.update_runtime.notice_attempted_version = Some(version);
                    self.log_event(
                        LogLevel::Warn,
                        "update",
                        raw_event(
                            "update_failed",
                            &[("stage", "schedule"), ("kind", "persist")],
                        ),
                    );
                    self.toasts.push(
                        ToastKind::Warning,
                        format!("无法保存设置：{}", error.user_message()),
                        Instant::now(),
                    );
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn skip_update_version(&mut self, cx: &mut Context<Self>) {
        let Some(version) = manifest_version(&self.update_state).map(str::to_owned) else {
            return;
        };
        let _ = self.refresh_update_wall_now();
        let result = self
            .settings
            .update(|settings| settings.update_schedule.skip(&version));
        self.update_runtime.hide_dialog();
        let _ = self.update_runtime.clear_notice();
        self.update_runtime.next_prompt_check_at = None;
        self.update_runtime.auto_notice_version = None;
        self.update_runtime.notice_attempted_version = Some(version);
        if let Err(error) = result {
            self.log_event(
                LogLevel::Warn,
                "update",
                raw_event(
                    "update_failed",
                    &[("stage", "schedule"), ("kind", "persist")],
                ),
            );
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(crate) fn toggle_auto_check(&mut self, cx: &mut Context<Self>) {
        let enabled = !self.settings.settings().update_schedule.auto_check;
        if let Err(error) = self
            .settings
            .update(|settings| settings.update_schedule.auto_check = enabled)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        let now = Instant::now();
        self.update_runtime.apply_auto_check_setting(enabled, now);
        if enabled {
            let now_wall = self.refresh_update_wall_now();
            let schedule = self.settings.settings().update_schedule.clone();
            let available = manifest_version(&self.update_state).map(str::to_owned);
            let dialog_open = self.update_runtime.dialog_open;
            let _ = self.update_runtime.sync_auto_notice(
                now,
                now_wall,
                &schedule,
                available.as_deref(),
                dialog_open,
            );
        }
        cx.notify();
    }
}

#[cfg(test)]
mod ui {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::{
        AUTO_CHECK_POLL_INTERVAL, AUTO_CHECK_STARTUP_DELAY, CheckOutcome, DisconnectFailureStage,
        ManualCheckAction, SCHEDULE_PERSIST_RETRY_DELAY, UPDATE_NOTICE_DURATION,
        UPDATE_PROMPT_RETRY_INTERVAL, UpdateRuntime, auto_check_allowed_by_state,
        available_update_version, badge_visible_for, check_failure_outcome, classify_check_result,
        download_failure_toast, manifest_version, manual_check_action,
        manual_detail_prompt_allowed, worker_disconnect_failure,
    };
    use crate::config::{UpdateSchedule, system_clock};
    use crate::update::manifest::demo_manifest;
    use crate::update::{UpdateError, UpdateState};

    const T: u64 = 1_700_000_000;
    const DAY: u64 = 24 * 60 * 60;

    fn runtime_at(allow_auto: bool, now: Instant) -> UpdateRuntime {
        UpdateRuntime::at(allow_auto, now, system_clock())
    }

    #[test]
    fn auto_check_waits_30s_then_runs_once_per_deadline() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let schedule = UpdateSchedule::default();
        let state = UpdateState::Idle;

        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_STARTUP_DELAY)
        );
        assert!(!runtime.evaluate_auto_check(
            base + Duration::from_secs(29),
            T,
            &schedule,
            &state,
            false,
            false,
        ));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_STARTUP_DELAY)
        );
        assert!(runtime.evaluate_auto_check(
            base + AUTO_CHECK_STARTUP_DELAY,
            T,
            &schedule,
            &state,
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, None);
        assert!(!runtime.evaluate_auto_check(
            base + AUTO_CHECK_STARTUP_DELAY + Duration::from_secs(1),
            T,
            &schedule,
            &state,
            false,
            false,
        ));
    }

    #[test]
    fn auto_check_reschedules_when_not_due_blocked_or_disabled() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let mut schedule = UpdateSchedule::default();
        schedule.record_success(T);

        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(base, T, &schedule, &UpdateState::Idle, false, false));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_POLL_INTERVAL)
        );

        // Available refreshes once due provide no dialog/notice is active.
        runtime.next_auto_check_at = Some(base);
        assert!(runtime.evaluate_auto_check(
            base,
            T + DAY,
            &schedule,
            &UpdateState::Available(demo_manifest()),
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, None);

        // Downloading/verifying/ready and a retryable download failure are
        // never preempted by an automatic check.
        for state in [
            UpdateState::Downloading {
                manifest: demo_manifest(),
                received: 0,
                total: 10,
            },
            UpdateState::Verifying(demo_manifest()),
            UpdateState::Ready {
                manifest: demo_manifest(),
                installer_path: PathBuf::from("RFM-Setup.exe"),
            },
            UpdateState::Error {
                message: "download failed".to_string(),
                manifest: Some(demo_manifest()),
            },
        ] {
            runtime.next_auto_check_at = Some(base);
            assert!(!runtime.evaluate_auto_check(base, T + DAY, &schedule, &state, false, false));
            assert_eq!(
                runtime.next_auto_check_at,
                Some(base + AUTO_CHECK_POLL_INTERVAL)
            );
        }

        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(
            base,
            T + DAY,
            &schedule,
            &UpdateState::Idle,
            true,
            false,
        ));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_POLL_INTERVAL)
        );

        schedule.auto_check = false;
        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(
            base,
            T + 2 * DAY,
            &schedule,
            &UpdateState::Idle,
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, None);
    }

    #[test]
    fn persistence_failure_holds_retry_for_one_hour_without_storm() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let schedule = UpdateSchedule::default();
        runtime.next_auto_check_at = Some(base);
        runtime.arm_auto_check_after_terminal(base, &schedule, true);

        let hold = base + SCHEDULE_PERSIST_RETRY_DELAY;
        assert_eq!(runtime.next_auto_check_at, Some(hold));
        assert_eq!(runtime.schedule_persist_hold_until, Some(hold));
        assert!(!runtime.evaluate_auto_check(
            base + Duration::from_secs(60),
            T,
            &schedule,
            &UpdateState::Idle,
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, Some(hold));
        assert!(runtime.evaluate_auto_check(hold, T, &schedule, &UpdateState::Idle, false, false));
        assert_eq!(runtime.schedule_persist_hold_until, None);
    }

    #[test]
    fn successful_terminal_arms_poll_and_sleep_resume_catches_up_once() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let mut schedule = UpdateSchedule::default();
        runtime.arm_auto_check_after_terminal(base, &schedule, false);
        let first_poll = base + AUTO_CHECK_POLL_INTERVAL;
        assert_eq!(runtime.next_auto_check_at, Some(first_poll));

        schedule.record_success(T);
        let next_poll = first_poll + AUTO_CHECK_POLL_INTERVAL;
        assert!(!runtime.evaluate_auto_check(
            first_poll,
            T + 60,
            &schedule,
            &UpdateState::Idle,
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, Some(next_poll));

        // Returning from sleep far past the deadline catches up exactly once
        // and clears the deadline while the request is in flight.
        let resume = next_poll + Duration::from_secs(25 * 60 * 60);
        assert!(runtime.evaluate_auto_check(
            resume,
            T + DAY,
            &schedule,
            &UpdateState::Idle,
            false,
            false,
        ));
        assert_eq!(runtime.next_auto_check_at, None);
        assert!(!runtime.evaluate_auto_check(
            resume + Duration::from_secs(1),
            T + DAY,
            &schedule,
            &UpdateState::Idle,
            false,
            false,
        ));
    }

    #[test]
    fn auto_check_state_gate_preserves_known_update_info() {
        assert!(auto_check_allowed_by_state(&UpdateState::Idle));
        assert!(auto_check_allowed_by_state(&UpdateState::UpToDate));
        assert!(auto_check_allowed_by_state(&UpdateState::Error {
            message: "offline".to_string(),
            manifest: None,
        }));
        assert!(auto_check_allowed_by_state(&UpdateState::Available(
            demo_manifest()
        )));
        assert!(!auto_check_allowed_by_state(&UpdateState::Downloading {
            manifest: demo_manifest(),
            received: 0,
            total: 10,
        }));
        assert!(!auto_check_allowed_by_state(&UpdateState::Verifying(
            demo_manifest()
        )));
        assert!(!auto_check_allowed_by_state(&UpdateState::Ready {
            manifest: demo_manifest(),
            installer_path: PathBuf::from("RFM-Setup.exe"),
        }));
        assert!(!auto_check_allowed_by_state(&UpdateState::Error {
            message: "download failed".to_string(),
            manifest: Some(demo_manifest()),
        }));
    }

    #[test]
    fn dialog_open_blocks_auto_check_while_notes_expansion_does_not() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let schedule = UpdateSchedule::default();
        runtime.show_dialog();
        assert!(runtime.dialog_open);
        assert!(!runtime.expanded);
        assert!(runtime.focus_pending);

        // The dialog UI toggles `expanded` for release notes; that must not
        // change whether the dialog is open or block automatic checks.
        runtime.expanded = true;
        assert!(runtime.dialog_open);

        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(base, T, &schedule, &UpdateState::Idle, false, false));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_POLL_INTERVAL)
        );
        assert!(!runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), true));

        runtime.hide_dialog();
        assert!(!runtime.dialog_open);
        assert!(!runtime.expanded);
        assert!(!runtime.focus_pending);
        runtime.next_auto_check_at = Some(base);
        assert!(runtime.evaluate_auto_check(base, T, &schedule, &UpdateState::Idle, false, false));
    }

    #[test]
    fn disabling_auto_check_preserves_pending_manual_dialog_deadline() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        runtime.manual_dialog_pending = true;
        runtime.next_prompt_check_at = Some(base);
        assert!(!runtime.apply_auto_check_setting(false, base));
        assert_eq!(runtime.next_prompt_check_at, Some(base));
        assert!(runtime.manual_dialog_pending);
        assert_eq!(runtime.next_auto_check_at, None);
    }

    #[test]
    fn available_refresh_respects_dialog_and_visible_notice_but_not_pending_notice() {
        let base = Instant::now();
        let schedule = UpdateSchedule::default();
        let manifest = demo_manifest();
        let version = manifest.version.clone();
        let state = UpdateState::Available(manifest);

        // A pending notice that has not been displayed must not block the
        // due refresh for 24 hours or longer.
        let mut runtime = runtime_at(true, base);
        runtime.auto_notice_version = Some(version.clone());
        assert!(runtime.sync_auto_notice(base, T, &schedule, Some(&version), false));
        assert!(runtime.pending_notice_version().is_some());
        runtime.next_auto_check_at = Some(base);
        assert!(runtime.evaluate_auto_check(base, T, &schedule, &state, false, false));
        assert_eq!(runtime.pending_notice_version(), None);
        assert_eq!(runtime.notice_attempted_version, None);
        assert_eq!(
            runtime.auto_notice_version.as_deref(),
            Some(version.as_str())
        );
        assert_eq!(runtime.next_auto_check_at, None);

        // A visible notice currently on screen protects Available from being
        // refreshed while the user can still see it.
        let mut runtime = runtime_at(true, base);
        runtime.auto_notice_version = Some(version.clone());
        assert!(runtime.sync_auto_notice(base, T, &schedule, Some(&version), false));
        assert!(runtime.show_pending_notice(base));
        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(base, T, &schedule, &state, false, true,));
        assert!(runtime.notice_visible());
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_POLL_INTERVAL)
        );

        // When the visible notice is obscured or the window is inactive, a
        // due refresh supersedes it and resets the attempt for the next
        // notification opportunity.
        runtime.next_auto_check_at = Some(base);
        assert!(runtime.evaluate_auto_check(base, T, &schedule, &state, false, false,));
        assert!(!runtime.notice_visible());
        assert_eq!(runtime.notice_attempted_version, None);

        // An open dialog always blocks the automatic refresh.
        runtime.show_dialog();
        runtime.next_auto_check_at = Some(base);
        assert!(!runtime.evaluate_auto_check(base, T, &schedule, &state, false, false,));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_POLL_INTERVAL)
        );
    }

    #[test]
    fn auto_failure_restores_valid_state_without_replaying_old_error() {
        let manifest = demo_manifest();
        let available = UpdateState::Available(manifest.clone());
        let outcome = check_failure_outcome(false, Some(&available), "ignored".to_string());
        assert_eq!(outcome.state, available);
        assert_eq!(outcome.toast, None);
        assert!(!outcome.clears_notice);

        let outcome =
            check_failure_outcome(false, Some(&UpdateState::UpToDate), "ignored".to_string());
        assert_eq!(outcome.state, UpdateState::UpToDate);
        assert_eq!(outcome.toast, None);

        let outcome = check_failure_outcome(false, Some(&UpdateState::Idle), "ignored".to_string());
        assert_eq!(outcome.state, UpdateState::Idle);
        assert_eq!(outcome.toast, None);

        let old_error = UpdateState::Error {
            message: "old failure".to_string(),
            manifest: None,
        };
        let outcome = check_failure_outcome(false, Some(&old_error), "ignored".to_string());
        assert_eq!(outcome.state, UpdateState::Idle);
        assert_eq!(outcome.toast, None);

        let outcome = check_failure_outcome(false, None, "ignored".to_string());
        assert_eq!(outcome.state, UpdateState::Idle);
        assert_eq!(outcome.toast, None);
    }

    #[test]
    fn manual_recheck_failure_preserves_manifest_and_toasts_once() {
        let manifest = demo_manifest();
        let available = UpdateState::Available(manifest.clone());
        let outcome =
            check_failure_outcome(true, Some(&available), "network unavailable".to_string());
        assert_eq!(outcome.state, available);
        assert_eq!(
            outcome.toast.as_deref(),
            Some("检查更新失败：network unavailable")
        );
        assert!(!outcome.clears_notice);

        let retryable = UpdateState::Error {
            message: "download failed".to_string(),
            manifest: Some(manifest),
        };
        let outcome =
            check_failure_outcome(true, Some(&retryable), "request timed out".to_string());
        assert_eq!(outcome.state, retryable);
        assert_eq!(
            outcome.toast.as_deref(),
            Some("检查更新失败：request timed out")
        );
        assert!(!outcome.clears_notice);

        // Without an existing manifest, manual failure keeps the existing
        // error-state feedback instead of adding a toast.
        let outcome = check_failure_outcome(true, Some(&UpdateState::Idle), "offline".to_string());
        assert_eq!(
            outcome.state,
            UpdateState::Error {
                message: "offline".to_string(),
                manifest: None,
            }
        );
        assert_eq!(outcome.toast, None);
        assert!(outcome.clears_notice);
    }

    #[test]
    fn up_to_date_result_respects_withdrawn_manifest() {
        let mut current = demo_manifest();
        current.version = env!("CARGO_PKG_VERSION").to_string();
        assert!(matches!(
            classify_check_result(&UpdateState::Checking, Ok(current)),
            CheckOutcome::UpToDate
        ));
        assert_eq!(available_update_version(&UpdateState::UpToDate), None);
        assert_eq!(manifest_version(&UpdateState::UpToDate), None);
    }

    #[test]
    fn manual_check_available_can_remind_tomorrow() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let mut schedule = UpdateSchedule::default();
        runtime.auto_notice_version = Some("99.0.0".to_string());
        runtime.show_dialog();
        assert!(!runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), true));

        runtime.hide_dialog();
        schedule.snooze("99.0.0", T);
        runtime.notice_attempted_version = None;
        let _ = runtime.clear_notice();
        assert!(!runtime.sync_auto_notice(
            base + Duration::from_secs(60),
            T + DAY - 1,
            &schedule,
            Some("99.0.0"),
            false,
        ));
        assert!(runtime.sync_auto_notice(
            base + Duration::from_secs(120),
            T + DAY,
            &schedule,
            Some("99.0.0"),
            false,
        ));
        assert_eq!(runtime.pending_notice_version(), Some("99.0.0"));

        // A pending manual details dialog suppresses the light notice until
        // it is either opened and postponed or dismissed.
        let mut runtime = runtime_at(true, base);
        runtime.auto_notice_version = Some("99.0.0".to_string());
        runtime.manual_dialog_pending = true;
        assert!(!runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), false));
        assert_eq!(runtime.pending_notice_version(), None);
    }

    #[test]
    fn manual_check_reuses_or_avoids_preempting_active_work() {
        assert_eq!(
            manual_check_action(&UpdateState::Checking, true, true, true),
            ManualCheckAction::ReuseInFlight
        );
        for state in [
            UpdateState::Downloading {
                manifest: demo_manifest(),
                received: 0,
                total: 10,
            },
            UpdateState::Verifying(demo_manifest()),
            UpdateState::Ready {
                manifest: demo_manifest(),
                installer_path: PathBuf::from("RFM-Setup.exe"),
            },
        ] {
            assert_eq!(
                manual_check_action(&state, false, false, false),
                ManualCheckAction::Ignore
            );
        }
        assert_eq!(
            manual_check_action(&UpdateState::Available(demo_manifest()), true, false, false),
            ManualCheckAction::Ignore
        );
        assert_eq!(
            manual_check_action(
                &UpdateState::Available(demo_manifest()),
                false,
                false,
                false
            ),
            ManualCheckAction::Start
        );
        assert_eq!(
            manual_check_action(
                &UpdateState::Error {
                    message: "download failed".to_string(),
                    manifest: Some(demo_manifest()),
                },
                true,
                false,
                false,
            ),
            ManualCheckAction::Ignore
        );
        assert_eq!(
            manual_check_action(&UpdateState::Idle, false, true, false),
            ManualCheckAction::Ignore
        );
        assert_eq!(
            manual_check_action(&UpdateState::Idle, false, false, true),
            ManualCheckAction::Ignore
        );
        assert_eq!(
            manual_check_action(&UpdateState::Idle, false, false, false),
            ManualCheckAction::Start
        );
        // Retry check inside an open Idle/Error dialog is explicitly allowed.
        assert_eq!(
            manual_check_action(&UpdateState::Idle, true, false, false),
            ManualCheckAction::Start
        );
        assert_eq!(
            manual_check_action(
                &UpdateState::Error {
                    message: "offline".to_string(),
                    manifest: None,
                },
                true,
                false,
                false,
            ),
            ManualCheckAction::Start
        );
    }

    #[test]
    fn delayed_check_events_are_ignored_outside_checking() {
        assert!(matches!(
            classify_check_result(
                &UpdateState::Available(demo_manifest()),
                Ok(demo_manifest())
            ),
            CheckOutcome::Ignored
        ));
        assert!(matches!(
            classify_check_result(&UpdateState::Idle, Ok(demo_manifest())),
            CheckOutcome::Ignored
        ));
        assert!(matches!(
            classify_check_result(&UpdateState::UpToDate, Err(UpdateError::canceled())),
            CheckOutcome::Ignored
        ));
        assert!(matches!(
            classify_check_result(&UpdateState::Checking, Ok(demo_manifest())),
            CheckOutcome::Available(_)
        ));
        let mut current = demo_manifest();
        current.version = env!("CARGO_PKG_VERSION").to_string();
        assert!(matches!(
            classify_check_result(&UpdateState::Checking, Ok(current)),
            CheckOutcome::UpToDate
        ));
        assert!(matches!(
            classify_check_result(&UpdateState::Checking, Err(UpdateError::canceled())),
            CheckOutcome::Failed(_)
        ));
    }

    #[test]
    fn worker_disconnect_only_fails_in_flight_operations() {
        let (stage, state) =
            worker_disconnect_failure(&UpdateState::Checking).expect("checking disconnect");
        assert_eq!(stage, DisconnectFailureStage::Check);
        assert!(matches!(state, UpdateState::Error { manifest: None, .. }));

        let manifest = demo_manifest();
        let (stage, state) = worker_disconnect_failure(&UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 4,
            total: 10,
        })
        .expect("downloading disconnect");
        assert_eq!(stage, DisconnectFailureStage::Download);
        assert!(matches!(
            state,
            UpdateState::Error {
                manifest: Some(_),
                ..
            }
        ));

        let (stage, _) = worker_disconnect_failure(&UpdateState::Verifying(manifest.clone()))
            .expect("verifying disconnect");
        assert_eq!(stage, DisconnectFailureStage::Download);

        for terminal in [
            UpdateState::Idle,
            UpdateState::UpToDate,
            UpdateState::Available(manifest.clone()),
            UpdateState::Ready {
                manifest,
                installer_path: PathBuf::from("RFM-Setup.exe"),
            },
            UpdateState::Error {
                message: "offline".to_string(),
                manifest: None,
            },
        ] {
            assert!(worker_disconnect_failure(&terminal).is_none());
        }
    }

    #[test]
    fn notice_guard_pauses_while_hidden_and_expires_on_low_frequency_checks() {
        let base = Instant::now();
        let mut runtime = runtime_at(false, base);
        let schedule = UpdateSchedule::default();
        runtime.auto_notice_version = Some("99.0.0".to_string());

        assert!(runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), false));
        assert_eq!(runtime.pending_notice_version(), Some("99.0.0"));
        assert_eq!(runtime.next_prompt_check_at, Some(base));
        assert!(runtime.has_runtime_work());
        assert!(runtime.prompt_tick_due(base));

        // A deferred prompt retries on the low-frequency deadline, not every
        // 25 ms poll tick.
        runtime.defer_prompt(base);
        assert_eq!(
            runtime.next_prompt_check_at,
            Some(base + UPDATE_PROMPT_RETRY_INTERVAL)
        );
        assert!(!runtime.prompt_tick_due(base + Duration::from_millis(500)));

        let shown_at = base + UPDATE_PROMPT_RETRY_INTERVAL;
        assert!(runtime.prompt_tick_due(shown_at));
        assert!(runtime.show_pending_notice(shown_at));
        assert!(runtime.notice_visible());
        assert_eq!(runtime.pending_notice_version(), None);
        assert_eq!(runtime.visible_notice_version(), Some("99.0.0"));
        assert_eq!(
            runtime.next_prompt_check_at,
            Some(shown_at + UPDATE_PROMPT_RETRY_INTERVAL)
        );

        for step in 1u32..=9 {
            let now = shown_at + UPDATE_PROMPT_RETRY_INTERVAL * step;
            assert!(!runtime.guard_visible_notice(now, true));
            assert!(runtime.notice_visible());
            assert_eq!(
                runtime.next_prompt_check_at,
                Some(now + UPDATE_PROMPT_RETRY_INTERVAL)
            );
        }

        // Obscured at the 10 s boundary: expiry pauses and the remaining
        // display time resets instead of expiring unseen.
        let hidden_at = shown_at + UPDATE_NOTICE_DURATION;
        assert!(!runtime.guard_visible_notice(hidden_at, false));
        assert!(runtime.notice_visible());
        assert_eq!(
            runtime.next_prompt_check_at,
            Some(hidden_at + UPDATE_PROMPT_RETRY_INTERVAL)
        );
        assert!(!runtime.guard_visible_notice(hidden_at + Duration::from_secs(9), true));
        assert!(runtime.notice_visible());
        assert!(!runtime.guard_visible_notice(
            hidden_at + UPDATE_NOTICE_DURATION - Duration::from_millis(1),
            true,
        ));
        assert!(runtime.notice_visible());
        assert!(runtime.guard_visible_notice(hidden_at + UPDATE_NOTICE_DURATION, true));
        assert!(!runtime.notice_visible());
        assert_eq!(runtime.next_prompt_check_at, None);
        assert!(!runtime.has_runtime_work());

        // The lightweight notice is shown at most once per version; the blue
        // dot remains available through the schedule state.
        assert!(!runtime.sync_auto_notice(
            hidden_at + UPDATE_NOTICE_DURATION,
            T,
            &schedule,
            Some("99.0.0"),
            false,
        ));
        assert_eq!(runtime.pending_notice_version(), None);
        assert!(badge_visible_for(
            &schedule,
            &UpdateState::Available(demo_manifest()),
            T,
        ));
    }

    #[test]
    fn notice_only_queues_for_available_state() {
        let manifest = demo_manifest();
        assert_eq!(
            available_update_version(&UpdateState::Available(manifest.clone())),
            Some("99.0.0")
        );
        let non_available = [
            UpdateState::Idle,
            UpdateState::Checking,
            UpdateState::UpToDate,
            UpdateState::Downloading {
                manifest: manifest.clone(),
                received: 1,
                total: 2,
            },
            UpdateState::Verifying(manifest.clone()),
            UpdateState::Ready {
                manifest: manifest.clone(),
                installer_path: PathBuf::from("RFM-Setup.exe"),
            },
            UpdateState::Error {
                message: "download failed".to_string(),
                manifest: Some(manifest),
            },
            UpdateState::Error {
                message: "offline".to_string(),
                manifest: None,
            },
        ];
        for state in &non_available {
            assert_eq!(available_update_version(state), None, "{state:?}");
        }

        let base = Instant::now();
        let schedule = UpdateSchedule::default();
        let mut runtime = runtime_at(false, base);
        runtime.auto_notice_version = Some("99.0.0".to_string());
        assert!(runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), false));
        assert!(runtime.show_pending_notice(base));
        assert!(runtime.notice_visible());

        // The auto tick passes no available version for download/ready/error
        // states, so a due reminder clears instead of showing a stale notice.
        assert!(runtime.sync_auto_notice(base, T, &schedule, None, false));
        assert!(!runtime.notice_visible());
        assert_eq!(runtime.auto_notice_version, None);
        assert_eq!(runtime.pending_notice_version(), None);
    }

    #[test]
    fn download_failure_toast_only_when_dialog_hidden() {
        assert_eq!(
            download_failure_toast(false, "网络错误").as_deref(),
            Some("更新下载失败：网络错误")
        );
        assert_eq!(download_failure_toast(true, "网络错误"), None);
    }

    #[test]
    fn manual_detail_prompt_requires_visible_active_window() {
        assert!(manual_detail_prompt_allowed(false, true, true));
        assert!(!manual_detail_prompt_allowed(true, true, true));
        assert!(!manual_detail_prompt_allowed(false, false, true));
        assert!(!manual_detail_prompt_allowed(false, true, false));
    }

    #[test]
    fn skip_and_snooze_control_badge_and_next_day_reminder() {
        let base = Instant::now();
        let state = UpdateState::Available(demo_manifest());
        let mut schedule = UpdateSchedule::default();
        assert!(badge_visible_for(&schedule, &state, T));

        schedule.skip("99.0.0");
        assert!(!badge_visible_for(&schedule, &state, T));
        assert!(!schedule.can_notify("99.0.0", T + DAY));

        let mut schedule = UpdateSchedule::default();
        let mut runtime = runtime_at(true, base);
        runtime.auto_notice_version = Some("99.0.0".to_string());
        assert!(runtime.sync_auto_notice(base, T, &schedule, Some("99.0.0"), false));
        assert!(runtime.show_pending_notice(base));

        schedule.snooze("99.0.0", T);
        runtime.notice_attempted_version = None;
        let _ = runtime.clear_notice();
        assert!(!badge_visible_for(&schedule, &state, T));
        assert!(!badge_visible_for(&schedule, &state, T + DAY - 1));
        assert!(!runtime.sync_auto_notice(
            base + Duration::from_secs(60),
            T + DAY - 1,
            &schedule,
            Some("99.0.0"),
            false,
        ));
        assert!(runtime.sync_auto_notice(
            base + Duration::from_secs(120),
            T + DAY,
            &schedule,
            Some("99.0.0"),
            false,
        ));
        assert!(badge_visible_for(&schedule, &state, T + DAY));
    }

    #[test]
    fn disabling_auto_check_clears_notice_but_not_download_state() {
        let base = Instant::now();
        let mut runtime = runtime_at(true, base);
        let now_wall = T;
        let schedule = UpdateSchedule::default();
        runtime.auto_notice_version = Some("99.0.0".to_string());
        assert!(runtime.sync_auto_notice(base, now_wall, &schedule, Some("99.0.0"), false));
        assert!(runtime.show_pending_notice(base));

        // AppShell toggles only the settings policy and runtime, never the
        // in-progress download state.
        let download = UpdateState::Downloading {
            manifest: demo_manifest(),
            received: 3,
            total: 10,
        };
        assert!(runtime.apply_auto_check_setting(false, base));
        assert!(!runtime.notice_visible());
        assert_eq!(runtime.next_auto_check_at, None);
        assert!(matches!(download, UpdateState::Downloading { .. }));

        let disabled = UpdateSchedule {
            auto_check: false,
            ..UpdateSchedule::default()
        };
        assert!(!badge_visible_for(
            &disabled,
            &UpdateState::Available(demo_manifest()),
            T
        ));
        assert!(!runtime.sync_auto_notice(base, now_wall, &disabled, Some("99.0.0"), false,));

        assert!(!runtime.apply_auto_check_setting(true, base));
        assert_eq!(
            runtime.next_auto_check_at,
            Some(base + AUTO_CHECK_STARTUP_DELAY)
        );
    }

    #[test]
    fn badge_requires_a_manifest_and_notification_policy() {
        let schedule = UpdateSchedule::default();
        assert!(!badge_visible_for(&schedule, &UpdateState::Idle, T));
        assert!(!badge_visible_for(&schedule, &UpdateState::UpToDate, T));
        assert!(!badge_visible_for(
            &schedule,
            &UpdateState::Error {
                message: "offline".to_string(),
                manifest: None,
            },
            T
        ));
        assert!(badge_visible_for(
            &schedule,
            &UpdateState::Available(demo_manifest()),
            T
        ));
        assert!(badge_visible_for(
            &schedule,
            &UpdateState::Ready {
                manifest: demo_manifest(),
                installer_path: PathBuf::from("RFM-Setup.exe"),
            },
            T
        ));

        let disabled = UpdateSchedule {
            auto_check: false,
            ..UpdateSchedule::default()
        };
        assert!(!badge_visible_for(
            &disabled,
            &UpdateState::Available(demo_manifest()),
            T
        ));
    }
}
