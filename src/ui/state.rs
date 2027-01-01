//! Pure UI state, event-to-screen logic and formatting helpers (M1b).
//!
//! Nothing in this module touches GPUI, the network or the credential store:
//! the same code is driven by `AppShell` and by unit tests, so the connection
//! state machine, host-key dialog behaviour, toast queue and "上次连接" time
//! formatting are covered without opening a window.

use std::time::{Duration, Instant};

use crate::config::{AuthMethod, AuthMethodKind, Profile, ProfileId};
use crate::ssh::{
    ConnectCredential, ConnectError, ConnectFailure, ConnectionState, DisconnectReason,
    DisconnectedInfo, Event, HostKeyDecision, HostKeyPrompt, ReconnectPhase, ReconnectSnapshot,
};

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

/// Auto-dismiss delay of success toasts (3–4 s per the design notes).
pub const TOAST_SUCCESS_MS: u64 = 3_500;
/// Auto-dismiss delay of informational toasts (3–4 s).
pub const TOAST_INFO_MS: u64 = 3_500;
/// Auto-dismiss delay of warning toasts.
pub const TOAST_WARNING_MS: u64 = 6_000;
/// Auto-dismiss delay of error toasts (they can also be closed manually).
pub const TOAST_ERROR_MS: u64 = 6_000;
/// At most this many toasts are kept on screen (oldest are dropped first).
pub const TOAST_MAX_VISIBLE: usize = 4;

/// Toast category; selects icon, colour and auto-dismiss delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Green check: an operation completed.
    Success,
    /// Blue info: a neutral status message.
    Info,
    /// Amber triangle: a warning that does not stop the flow.
    Warning,
    /// Red cross: an error; closable manually and kept for 6 s.
    Error,
}

impl ToastKind {
    /// How long a toast of this kind stays on screen.
    pub fn duration_ms(self) -> u64 {
        match self {
            ToastKind::Success => TOAST_SUCCESS_MS,
            ToastKind::Info => TOAST_INFO_MS,
            ToastKind::Warning => TOAST_WARNING_MS,
            ToastKind::Error => TOAST_ERROR_MS,
        }
    }

    /// Whether the toast shows a manual close button (errors only, per design).
    pub fn closable(self) -> bool {
        matches!(self, ToastKind::Error)
    }
}

/// One queued toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem {
    /// Monotonic id used to dismiss a specific toast.
    pub id: u64,
    /// Category (icon/colour).
    pub kind: ToastKind,
    /// Simplified Chinese message.
    pub message: String,
    /// When the toast disappears on its own.
    pub expires_at: Instant,
    /// Whether a close button is shown.
    pub closable: bool,
}

/// Bottom-right toast queue with time-based expiry (pure, testable).
#[derive(Debug, Default)]
pub struct ToastQueue {
    next_id: u64,
    items: Vec<ToastItem>,
}

impl ToastQueue {
    /// Empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a toast; returns its id. When more than [`TOAST_MAX_VISIBLE`]
    /// toasts are pending, the oldest ones are dropped first.
    pub fn push(&mut self, kind: ToastKind, message: impl Into<String>, now: Instant) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            kind,
            message: message.into(),
            expires_at: now + Duration::from_millis(kind.duration_ms()),
            closable: kind.closable(),
        });
        while self.items.len() > TOAST_MAX_VISIBLE {
            self.items.remove(0);
        }
        id
    }

    /// Removes the toast with `id`; returns `true` when it existed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    /// Drops expired toasts (`now >= expires_at`); returns `true` if any were
    /// removed (the caller should repaint).
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|item| now < item.expires_at);
        self.items.len() != before
    }

    /// Live toasts in insertion order (oldest first).
    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }

    /// Number of live toasts (test oracle for the queue cap / expiry).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` when no toast is queued.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Local-time formatting of `last_used_at` (US-101, home view "上次连接")
// ---------------------------------------------------------------------------

/// Returns the local UTC offset in seconds (e.g. `28800` for UTC+8), or `0`
/// when the platform cannot provide it.
pub fn local_offset_secs() -> i64 {
    #[cfg(target_os = "windows")]
    {
        time::UtcOffset::current_local_offset()
            .map(|offset| i64::from(offset.whole_seconds()))
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

/// Parses the fixed RFC 3339 UTC form written by
/// [`crate::config::format_rfc3339`] (`YYYY-MM-DDTHH:MM:SSZ`) into Unix
/// seconds. Any other shape returns `None`.
pub fn parse_rfc3339_utc(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let text = value.get(range)?;
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse::<i64>().ok()
    };
    let year = num(0..4)?;
    let month = num(5..7)?;
    let day = num(8..10)?;
    let hour = num(11..13)?;
    let minute = num(14..16)?;
    let second = num(17..19)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month as u32, day as u32);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`, inverse of `config::civil_from_days`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Converts days since 1970-01-01 to (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

/// Formats Unix seconds as local `YYYY-MM-DD HH:MM` using `offset_secs`
/// (seconds east of UTC).
pub fn format_local_minute(unix_secs: i64, offset_secs: i64) -> String {
    let local = unix_secs + offset_secs;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Formats Unix seconds as local `HH:MM:SS` using `offset_secs` (seconds east
/// of UTC) for the log console.
pub fn format_local_clock(unix_secs: u64, offset_secs: i64) -> String {
    let local = unix_secs as i64 + offset_secs;
    let secs = local.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

/// Formats Unix seconds as local `YYYY-MM-DD HH:MM:SS` using `offset_secs`
/// (seconds east of UTC) for the crash error page.
pub fn format_local_datetime(unix_secs: u64, offset_secs: i64) -> String {
    let local = unix_secs as i64 + offset_secs;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    let second = secs % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// Text shown in the home connection list: the stored UTC timestamp rendered
/// in local time as `YYYY-MM-DD HH:MM`, or `从未连接` when absent/unreadable.
pub fn format_last_used(last_used_at: Option<&str>, offset_secs: i64) -> String {
    match last_used_at.and_then(parse_rfc3339_utc) {
        Some(unix_secs) => format_local_minute(unix_secs, offset_secs),
        None => "从未连接".to_string(),
    }
}

/// Seconds shown in reconnect countdowns: ceiling of the remaining wait,
/// never below 1.
pub fn reconnect_remaining_secs(next_retry_at: Instant, now: Instant) -> u64 {
    let secs = next_retry_at
        .saturating_duration_since(now)
        .as_secs_f64()
        .ceil() as u64;
    secs.max(1)
}

/// Reconnect attempt/countdown label (kept for state tests).
#[cfg(test)]
pub fn reconnect_status_label(
    display_name: &str,
    snapshot: &ReconnectSnapshot,
    now: Instant,
) -> String {
    match &snapshot.phase {
        ReconnectPhase::Attempting => {
            format!("正在重连 {display_name}（第 {} 次）", snapshot.attempt)
        }
        ReconnectPhase::Waiting { next_retry_at } => format!(
            "正在重连 {display_name}（第 {} 次，{} 秒后）",
            snapshot.attempt,
            reconnect_remaining_secs(*next_retry_at, now)
        ),
    }
}

/// Banner text above the remote list while reconnecting.
pub fn reconnect_banner_message(snapshot: &ReconnectSnapshot, now: Instant) -> String {
    match (&snapshot.phase, &snapshot.last_error) {
        (ReconnectPhase::Attempting, _) => {
            format!("连接已断开，正在重连（第 {} 次）…", snapshot.attempt)
        }
        (ReconnectPhase::Waiting { next_retry_at }, Some(error)) => {
            let secs = reconnect_remaining_secs(*next_retry_at, now);
            format!(
                "无法连接到 {}：{}（第 {} 次重连失败）。将在 {} 秒后重试。",
                snapshot.host,
                error.user_message(),
                snapshot.failures,
                secs
            )
        }
        (ReconnectPhase::Waiting { next_retry_at }, None) => {
            let secs = reconnect_remaining_secs(*next_retry_at, now);
            format!(
                "连接已断开，正在重连（第 {} 次，{} 秒后）…",
                snapshot.attempt, secs
            )
        }
    }
}

/// Shortens a `SHA256:` fingerprint for the changed-key card while keeping
/// its head and tail: `SHA256:7f3c9a2e41b8…d0c41d`.
pub fn abbreviate_fingerprint(fingerprint: &str) -> String {
    let Some(body) = fingerprint.strip_prefix("SHA256:") else {
        // Other formats are shown verbatim.
        return fingerprint.to_string();
    };
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= 18 {
        return fingerprint.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("SHA256:{head}…{tail}")
}

// ---------------------------------------------------------------------------
// Connection form / credential decisions (US-101..US-103, US-106)
// ---------------------------------------------------------------------------

/// What a home-list "连接" click (button, double-click or menu) does for a
/// saved profile, given which secrets the credential store currently holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeConnectAction {
    /// A matching saved secret exists (password for password auth, passphrase
    /// for private-key auth): connect directly with `ConnectCredential::Saved`.
    UseSavedCredential,
    /// Private-key auth without a saved passphrase: try connecting directly
    /// with `ConnectCredential::PrivateKey { passphrase: None }`. An
    /// unencrypted key connects without a dialog; an encrypted key fails with
    /// `PrivateKeyPassphraseRequired` and falls back to the dialog.
    TryPrivateKeyWithoutPassphrase,
    /// Nothing usable is saved (password auth without a saved password): open
    /// the prefilled connection dialog so the user can type the secret.
    OpenDialog,
}

impl HomeConnectAction {
    /// Credential for a direct home attempt, or `None` when the dialog must
    /// open first.
    pub fn direct_credential(self) -> Option<ConnectCredential> {
        match self {
            HomeConnectAction::UseSavedCredential => Some(ConnectCredential::Saved),
            HomeConnectAction::TryPrivateKeyWithoutPassphrase => {
                Some(ConnectCredential::PrivateKey { passphrase: None })
            }
            HomeConnectAction::OpenDialog => None,
        }
    }
}

/// Decides what the home-list "连接" action does for `profile`.
///
/// * password auth: saved password → `Saved`, otherwise the dialog;
/// * private-key auth: saved passphrase → `Saved`, otherwise try the key
///   directly without a passphrase (an unencrypted key must never pop the
///   dialog on every connect after a restart).
pub fn home_connect_action(
    profile: &Profile,
    has_saved_password: bool,
    has_saved_passphrase: bool,
) -> HomeConnectAction {
    match profile.auth {
        AuthMethod::Password => {
            if has_saved_password {
                HomeConnectAction::UseSavedCredential
            } else {
                HomeConnectAction::OpenDialog
            }
        }
        AuthMethod::PrivateKey { .. } => {
            if has_saved_passphrase {
                HomeConnectAction::UseSavedCredential
            } else {
                HomeConnectAction::TryPrivateKeyWithoutPassphrase
            }
        }
    }
}

/// Whether a failed attempt should turn into the prefilled connection dialog
/// (with the failure message shown in the form error area) instead of a
/// toast. Only home-originated attempts that failed because a secret is
/// missing or unusable get the dialog: an encrypted key without a passphrase,
/// a stale/wrong passphrase, or a saved credential that vanished from the
/// store. Dialog-originated attempts already show their error in the dialog
/// banner, and every other error keeps the existing behaviour (home → toast,
/// dialog → banner).
pub fn should_reopen_connect_dialog(source: ConnectSource, error: &ConnectError) -> bool {
    matches!(source, ConnectSource::Home)
        && matches!(
            error,
            ConnectError::PrivateKeyPassphraseRequired
                | ConnectError::PrivateKeyWrongPassphrase
                | ConnectError::SavedCredentialMissing
        )
}

/// Picks the credential for a connection submitted from the dialog.
///
/// * typed secret → used for this attempt (and saved by `sync_credentials`
///   when the matching "记住" box is checked);
/// * empty + "记住" checked + a saved secret exists → `Saved` (keeps the
///   existing secret, the "已保存（留空则不修改）" placeholder case);
/// * empty otherwise → password auth reports `Err("请输入密码")` (shown under
///   the password field); private-key auth connects without a passphrase
///   (`Err` only for passwords).
pub fn resolve_dialog_credential(
    auth: AuthMethodKind,
    typed_secret: &str,
    remember: bool,
    has_saved: bool,
) -> Result<ConnectCredential, &'static str> {
    match auth {
        AuthMethodKind::Password => {
            if !typed_secret.is_empty() {
                Ok(ConnectCredential::Password(typed_secret.to_string()))
            } else if remember && has_saved {
                Ok(ConnectCredential::Saved)
            } else {
                Err("请输入密码")
            }
        }
        AuthMethodKind::PrivateKey => {
            if !typed_secret.is_empty() {
                Ok(ConnectCredential::PrivateKey {
                    passphrase: Some(typed_secret.to_string()),
                })
            } else if remember && has_saved {
                Ok(ConnectCredential::Saved)
            } else {
                Ok(ConnectCredential::PrivateKey { passphrase: None })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Connection state machine shown by the UI (events → screen)
// ---------------------------------------------------------------------------

/// A live remote session (what the remote-view shell displays).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    /// Profile that owns the session.
    pub profile_id: ProfileId,
    /// Display name shown in the sidebar, status bar and pill.
    pub display_name: String,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User name.
    pub username: String,
    /// Remote home directory (`realpath(".")`) the remote view opens at.
    pub home_dir: String,
}

impl RemoteSession {
    /// `host:port` (test oracle for the connected session payload).
    #[cfg(test)]
    pub fn endpoint(&self) -> String {
        crate::config::format_endpoint(&self.host, self.port)
    }
}

/// Placeholder for a remote tab restored from the previous session that has
/// not connected yet (clicking/activating it starts the normal connection).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRemote {
    /// Profile this tab reconnects to.
    pub profile_id: ProfileId,
    /// Profile display name used as the tab title.
    pub display_name: String,
    /// `host:port` shown on the placeholder card.
    pub endpoint: String,
}

/// Main view shown below the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Connection list / home view (also used when disconnected).
    Home,
    /// Remote-view shell of the connected session.
    Remote(RemoteSession),
    /// Restored remote tab waiting for the user to connect.
    RemotePending(PendingRemote),
    /// Application settings page (opened as its own tab).
    Settings,
    /// What's-new highlights page (opened as its own tab after an update).
    WhatsNew,
}

/// Where a connection attempt was started (decides where failures are shown).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectSource {
    /// Home list "连接" (direct connect with saved credentials) → failure is a toast.
    Home,
    /// Connection dialog "保存并连接" → failure stays in the dialog.
    Dialog,
}

/// The in-flight connection attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingConnect {
    /// Profile being connected.
    pub profile_id: ProfileId,
    /// Display name for buttons/status text.
    pub display_name: String,
    /// `host:port`.
    pub endpoint: String,
    /// Where the attempt started.
    pub source: ConnectSource,
    /// Latest engine phase (`Connecting` / `WaitingHostKey` / `Authenticating`).
    pub phase: ConnectionState,
}

impl PendingConnect {
    /// Chinese progress label shown while the attempt is in flight.
    pub fn progress_label(&self) -> &'static str {
        match self.phase {
            ConnectionState::Connecting => "正在连接…",
            ConnectionState::WaitingHostKey => "正在等待确认主机指纹…",
            ConnectionState::Authenticating => "正在认证…",
            _ => "正在连接…",
        }
    }
}

/// Result of clicking the primary button of the changed-host-key warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePress {
    /// First click: the button now reads "确认更新并继续"; the caller only
    /// repaints and must not answer the engine yet.
    Armed,
    /// Second click: the caller sends `HostKeyDecision::UpdateAndContinue`.
    Confirmed,
}

/// State of the host-key modal (first contact or changed key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKeyState {
    /// Prompt received from the engine.
    pub prompt: HostKeyPrompt,
    /// Changed key only: `true` after the first click on "更新指纹并继续".
    pub confirm_update: bool,
}

impl HostKeyState {
    /// Fresh dialog state for a prompt (second confirmation not armed).
    pub fn new(prompt: HostKeyPrompt) -> Self {
        Self {
            prompt,
            confirm_update: false,
        }
    }

    /// `true` for the changed-key warning (`HostKeyPromptKind::Changed`).
    pub fn is_changed(&self) -> bool {
        self.prompt.is_changed()
    }

    /// Primary button label: the changed-key warning requires two clicks.
    pub fn primary_label(&self) -> &'static str {
        if !self.is_changed() {
            "信任并保存"
        } else if self.confirm_update {
            "确认更新并继续"
        } else {
            "更新指纹并继续"
        }
    }

    /// Handles a click on the primary button. For a changed key the first
    /// click only arms the confirmation; the second confirms the update.
    pub fn press_primary(&mut self) -> UpdatePress {
        if self.confirm_update {
            UpdatePress::Confirmed
        } else {
            self.confirm_update = true;
            UpdatePress::Armed
        }
    }
}

/// Side effects the UI must apply after feeding an engine event to
/// [`ConnectionUi`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiSignal {
    /// A session became ready: record `last_used_at`, close the dialog and
    /// show the remote view (already reflected in `ConnectionUi::screen`).
    Connected(RemoteSession),
    /// The attempt failed. `source` tells whether to show the error in the
    /// open connection dialog or as a toast.
    ConnectFailed {
        /// Engine failure with its Chinese `user_message()`.
        failure: ConnectFailure,
        /// Where the attempt started.
        source: ConnectSource,
    },
    /// A session ended without a new attempt replacing it: show the reason.
    Disconnected {
        /// Engine disconnect payload (reason, host, port).
        info: DisconnectedInfo,
    },
    /// An unexpected disconnect started automatic reconnect: keep the remote
    /// snapshot disabled and switch the tab/status UI to reconnecting.
    ReconnectStarted(ReconnectSnapshot),
    /// A reconnect cycle succeeded: refresh the existing remote session
    /// instead of resetting it to the home directory.
    Reconnected(RemoteSession),
    /// Automatic reconnect stopped for a terminal error (auth, key, host key,
    /// etc.): return the tab to the home view with the error.
    ReconnectFailed {
        /// Terminal failure from the engine.
        failure: ConnectFailure,
    },
}

/// All connection-related UI state, independent of GPUI.
#[derive(Debug)]
pub struct ConnectionUi {
    /// Current main view.
    pub screen: Screen,
    /// In-flight connection attempt, if any.
    pub pending: Option<PendingConnect>,
    /// Host-key prompt currently shown, if any.
    pub host_key: Option<HostKeyState>,
    /// Last engine connection state (drives subtle UI states).
    pub state: ConnectionState,
    /// Active automatic reconnect cycle, if any.
    pub reconnect: Option<ReconnectSnapshot>,
}

impl Default for ConnectionUi {
    fn default() -> Self {
        Self {
            screen: Screen::Home,
            pending: None,
            host_key: None,
            state: ConnectionState::Disconnected,
            reconnect: None,
        }
    }
}

impl ConnectionUi {
    /// Fresh UI state: home view, disconnected.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a connection attempt as started. Returns `false` (and changes
    /// nothing) when another attempt is already in flight.
    pub fn start_attempt(
        &mut self,
        profile: &Profile,
        display_name: String,
        source: ConnectSource,
    ) -> bool {
        if self.pending.is_some() {
            return false;
        }
        self.pending = Some(PendingConnect {
            profile_id: profile.id.clone(),
            display_name,
            endpoint: profile.endpoint(),
            source,
            phase: ConnectionState::Connecting,
        });
        self.host_key = None;
        self.reconnect = None;
        self.state = ConnectionState::Connecting;
        true
    }

    /// Forgets the in-flight attempt and any open host-key dialog (used when
    /// the user cancels the dialog or the attempt is abandoned).
    pub fn cancel_pending(&mut self) {
        self.pending = None;
        self.host_key = None;
    }

    /// Answers the open host-key prompt: clears the dialog if one was open and
    /// returns `true` so the caller forwards `decision` to the engine.
    pub fn answer_host_key(&mut self, _decision: HostKeyDecision) -> bool {
        self.host_key.take().is_some()
    }

    /// Feeds one engine event and returns the UI signals to act on.
    ///
    /// Event order is the one documented by the M1a engine:
    /// `StateChanged(Connecting)` → [`HostKeyPrompt`] → `StateChanged(Authenticating)`
    /// → `Connected` → `StateChanged(Connected)`; failures emit
    /// `ConnectFailed` then `StateChanged(Disconnected)`; endings emit
    /// `StateChanged(Disconnecting)` → `Disconnected` → `StateChanged(Disconnected)`.
    pub fn on_event(&mut self, event: &Event) -> Vec<UiSignal> {
        let mut signals = Vec::new();
        match event {
            Event::StateChanged(state) => {
                // Reconnect attempts keep the authoritative state at
                // `Reconnecting`; intermediate auth phases must not replace
                // the banner/status state.
                if !(self.reconnect.is_some()
                    && matches!(
                        state,
                        ConnectionState::Connecting
                            | ConnectionState::WaitingHostKey
                            | ConnectionState::Authenticating
                            | ConnectionState::Disconnecting
                    ))
                {
                    self.state = *state;
                }
                if let Some(pending) = self.pending.as_mut()
                    && matches!(
                        state,
                        ConnectionState::Connecting
                            | ConnectionState::WaitingHostKey
                            | ConnectionState::Authenticating
                    )
                {
                    pending.phase = *state;
                }
            }
            Event::HostKeyPrompt(prompt) => {
                self.host_key = Some(HostKeyState::new(prompt.clone()));
            }
            Event::Connected(info) => {
                let was_reconnecting = self.reconnect.is_some();
                let display_name = self
                    .pending
                    .as_ref()
                    .filter(|pending| pending.profile_id == info.profile_id)
                    .map(|pending| pending.display_name.clone())
                    .or_else(|| match &self.screen {
                        Screen::Remote(existing) if existing.profile_id == info.profile_id => {
                            Some(existing.display_name.clone())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| format!("{}@{}", info.username, info.host));
                let session = RemoteSession {
                    profile_id: info.profile_id.clone(),
                    display_name,
                    host: info.host.clone(),
                    port: info.port,
                    username: info.username.clone(),
                    home_dir: info.home_dir.clone(),
                };
                self.screen = Screen::Remote(session.clone());
                self.pending = None;
                self.host_key = None;
                self.reconnect = None;
                self.state = ConnectionState::Connected;
                if was_reconnecting {
                    signals.push(UiSignal::Reconnected(session));
                } else {
                    signals.push(UiSignal::Connected(session));
                }
            }
            Event::ConnectFailed(failure) => {
                // Only the attempt currently in flight owns a failure; a
                // failure for another profile (an attempt the user already
                // cancelled/closed, or a stale one) is ignored so the current
                // attempt is untouched.
                if let Some(pending) = self
                    .pending
                    .as_ref()
                    .filter(|pending| pending.profile_id == failure.profile_id)
                {
                    let source = pending.source;
                    self.pending = None;
                    self.host_key = None;
                    self.state = ConnectionState::Disconnected;
                    signals.push(UiSignal::ConnectFailed {
                        failure: failure.clone(),
                        source,
                    });
                } else if self
                    .reconnect
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.profile_id == failure.profile_id)
                {
                    self.reconnect = None;
                    self.host_key = None;
                    self.state = ConnectionState::Disconnected;
                    self.screen = Screen::Home;
                    signals.push(UiSignal::ReconnectFailed {
                        failure: failure.clone(),
                    });
                }
                // The engine's trailing StateChanged(Disconnected) still
                // updates `state` when an ignored failure belonged to a
                // cancelled attempt.
            }
            Event::Disconnected(info) => {
                let replaced = matches!(info.reason, DisconnectReason::ReplacedByNewConnection);
                let was_remote = matches!(self.screen, Screen::Remote(_));
                if was_remote {
                    self.screen = Screen::Home;
                }
                self.host_key = None;
                self.reconnect = None;
                if !replaced {
                    signals.push(UiSignal::Disconnected { info: info.clone() });
                }
            }
            Event::Reconnect(snapshot) => {
                let first = self.reconnect.is_none();
                self.reconnect = Some(snapshot.clone());
                self.state = ConnectionState::Reconnecting;
                if first {
                    signals.push(UiSignal::ReconnectStarted(snapshot.clone()));
                }
            }
            // Console failures are reported by the shell layer as a toast; no
            // connection state changes.
            Event::ConsoleFailed(_) => {}
        }
        signals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AuthMethod, ProfileId};
    use crate::ssh::{
        ConnectStage, ConnectedInfo, DisconnectReason, HostKeyPrompt, HostKeyPromptKind,
    };

    fn profile(id: &str) -> Profile {
        Profile {
            id: ProfileId::from(id),
            name: Some("linux-lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: true,
            remember_passphrase: false,
            last_used_at: None,
        }
    }

    fn failed(id: &str, error: ConnectError) -> ConnectFailure {
        let stage = error.stage();
        ConnectFailure {
            profile_id: ProfileId::from(id),
            host: "192.0.2.10".to_string(),
            port: 22,
            stage,
            error,
        }
    }

    fn connected(id: &str) -> ConnectedInfo {
        ConnectedInfo {
            profile_id: ProfileId::from(id),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            home_dir: "/home/user".to_string(),
        }
    }

    fn unknown_prompt() -> HostKeyPrompt {
        HostKeyPrompt {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".to_string(),
            port: 22,
            algorithm: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:hK3x9Qp2vR7mLwT4yNc8Zs1fJb6Dg0EaUoXiPqWnYtM".to_string(),
            kind: HostKeyPromptKind::Unknown,
        }
    }

    fn changed_prompt() -> HostKeyPrompt {
        HostKeyPrompt {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".to_string(),
            port: 22,
            algorithm: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:new".to_string(),
            kind: HostKeyPromptKind::Changed {
                saved_fingerprint: "SHA256:7f3c9a2e41b8f6a2e5b9c3d7f1a0e6b2c4d5e8f9a0b1c2d0c41d"
                    .to_string(),
                saved_algorithm: "ssh-ed25519".to_string(),
                current_fingerprint: "SHA256:9b1e0d77c2a5f4e3d2c1b0a9f8e7d6c5b4a3e8a2f0"
                    .to_string(),
                current_algorithm: "ssh-ed25519".to_string(),
            },
        }
    }

    // -- time formatting ---------------------------------------------------

    #[test]
    fn rfc3339_parser_accepts_the_store_format_only() {
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_utc("2023-11-14T22:13:20Z"),
            Some(1_700_000_000)
        );
        assert_eq!(
            parse_rfc3339_utc("2024-02-29T00:00:00Z"),
            Some(1_709_164_800)
        );
        for bad in [
            "",
            "2023-11-14 22:13:20",
            "2023-11-14T22:13:20+08:00",
            "2023-13-01T00:00:00Z",
            "2023-11-14T24:00:00Z",
            "2023-11-14T22:13:20",
            "abcd-ef-ghTij:kl:mnZ",
        ] {
            assert_eq!(parse_rfc3339_utc(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn last_used_is_formatted_in_local_time() {
        // 2026-12-23 06:02 UTC -> 14:02 at UTC+8 (design 01-home: 2026-12-23 14:02).
        assert_eq!(
            format_last_used(Some("2026-12-23T06:02:00Z"), 8 * 3600),
            "2026-12-23 14:02"
        );
        // Crossing midnight forwards and backwards.
        assert_eq!(
            format_last_used(Some("2023-11-14T22:13:20Z"), 8 * 3600),
            "2023-11-15 06:13"
        );
        assert_eq!(
            format_last_used(Some("2026-12-23T06:02:00Z"), -5 * 3600),
            "2026-12-23 01:02"
        );
        assert_eq!(
            format_last_used(Some("2026-01-01T00:30:00Z"), -3600),
            "2025-12-31 23:30"
        );
        // UTC.
        assert_eq!(
            format_last_used(Some("2026-12-20T09:15:00Z"), 0),
            "2026-12-20 09:15"
        );
    }

    #[test]
    fn missing_or_unreadable_last_used_shows_never_connected() {
        assert_eq!(format_last_used(None, 8 * 3600), "从未连接");
        assert_eq!(format_last_used(Some("garbage"), 8 * 3600), "从未连接");
        // Local offset helper always yields a sane offset (within ±14 h).
        let offset = local_offset_secs();
        assert!(offset.abs() <= 14 * 3600, "offset {offset}");
    }

    #[test]
    fn fingerprint_is_abbreviated_in_the_middle_like_design_06b() {
        assert_eq!(
            abbreviate_fingerprint("SHA256:7f3c9a2e41b8f6a2e5b9c3d7f1a0e6b2c4d5e8f9a0b1c2d0c41d"),
            "SHA256:7f3c9a2e41b8…d0c41d"
        );
        assert_eq!(
            abbreviate_fingerprint("SHA256:9b1e0d77c2a5f4e3d2c1b0a9f8e7d6c5b4a3e8a2f0"),
            "SHA256:9b1e0d77c2a5…e8a2f0"
        );
        // Short fingerprints stay untouched and non-SHA256 prefixes are kept short.
        assert_eq!(abbreviate_fingerprint("SHA256:short"), "SHA256:short");
        assert_eq!(
            abbreviate_fingerprint("MD5:0123456789abcdef"),
            "MD5:0123456789abcdef"
        );
    }

    // -- credential decisions ----------------------------------------------

    #[test]
    fn home_connect_action_depends_on_auth_method_and_saved_secrets() {
        use HomeConnectAction::*;
        let mut p = profile("p1");
        // Password auth: only a saved password allows a direct connect.
        assert_eq!(home_connect_action(&p, true, false), UseSavedCredential);
        assert_eq!(home_connect_action(&p, true, true), UseSavedCredential);
        assert_eq!(home_connect_action(&p, false, false), OpenDialog);
        assert_eq!(
            home_connect_action(&p, false, true),
            OpenDialog,
            "a saved passphrase is irrelevant to password auth"
        );
        // Private-key auth: a saved passphrase wins; without one the key is
        // tried directly with no passphrase (no dialog for unencrypted keys).
        p.auth = AuthMethod::PrivateKey {
            key_path: "C:\\keys\\id_ed25519".to_string(),
        };
        assert_eq!(home_connect_action(&p, false, true), UseSavedCredential);
        assert_eq!(home_connect_action(&p, true, true), UseSavedCredential);
        assert_eq!(
            home_connect_action(&p, false, false),
            TryPrivateKeyWithoutPassphrase
        );
        assert_eq!(
            home_connect_action(&p, true, false),
            TryPrivateKeyWithoutPassphrase,
            "a saved password is irrelevant to private-key auth"
        );
    }

    #[test]
    fn home_connect_action_maps_to_the_direct_credential() {
        assert_eq!(
            HomeConnectAction::UseSavedCredential.direct_credential(),
            Some(ConnectCredential::Saved)
        );
        assert_eq!(
            HomeConnectAction::TryPrivateKeyWithoutPassphrase.direct_credential(),
            Some(ConnectCredential::PrivateKey { passphrase: None })
        );
        assert_eq!(HomeConnectAction::OpenDialog.direct_credential(), None);
    }

    #[test]
    fn home_secret_errors_reopen_the_connect_dialog_but_other_failures_do_not() {
        let reopen = [
            ConnectError::PrivateKeyPassphraseRequired,
            ConnectError::PrivateKeyWrongPassphrase,
            ConnectError::SavedCredentialMissing,
        ];
        for error in &reopen {
            assert!(
                should_reopen_connect_dialog(ConnectSource::Home, error),
                "home failure {error:?} should open the prefilled dialog"
            );
            assert!(
                !should_reopen_connect_dialog(ConnectSource::Dialog, error),
                "dialog failure {error:?} already stays in the dialog"
            );
        }

        // Everything else keeps the existing behaviour: a toast on home, the
        // dialog banner when the attempt started from the dialog.
        let keep = [
            ConnectError::ConnectionRefused,
            ConnectError::ConnectionTimedOut,
            ConnectError::HostUnreachable,
            ConnectError::DnsResolutionFailed,
            ConnectError::AuthFailedPassword,
            ConnectError::PublicKeyRejected,
            ConnectError::PrivateKeyNotFound,
            ConnectError::PrivateKeyUnreadable,
            ConnectError::PrivateKeyUnsupported,
            ConnectError::CredentialStore("boom".to_string()),
            ConnectError::CredentialMissing,
            ConnectError::HostKeyCancelled,
            ConnectError::HostKeyChangedRejected {
                saved_algorithm: "ssh-ed25519".to_string(),
                saved_fingerprint: "SHA256:old".to_string(),
                current_algorithm: "ssh-ed25519".to_string(),
                current_fingerprint: "SHA256:new".to_string(),
            },
            ConnectError::HostKeyStore("boom".to_string()),
            ConnectError::SftpUnavailable("boom".to_string()),
            ConnectError::Cancelled,
            ConnectError::Transport("boom".to_string()),
        ];
        for error in &keep {
            assert!(
                !should_reopen_connect_dialog(ConnectSource::Home, error),
                "home failure {error:?} stays a toast"
            );
            assert!(
                !should_reopen_connect_dialog(ConnectSource::Dialog, error),
                "dialog failure {error:?} stays in the dialog banner"
            );
        }
    }

    #[test]
    fn dialog_credential_prefers_typed_secret_then_saved_then_empty_key_passphrase() {
        // Password auth.
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::Password, "pw", true, true),
            Ok(ConnectCredential::Password("pw".to_string()))
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::Password, "", true, true),
            Ok(ConnectCredential::Saved)
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::Password, "", false, true),
            Err("请输入密码"),
            "unchecking remember deletes the saved password, so a typed one is required"
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::Password, "", true, false),
            Err("请输入密码")
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::Password, "", false, false),
            Err("请输入密码")
        );

        // Private-key auth: an empty passphrase is valid (unencrypted key).
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::PrivateKey, "pp", false, false),
            Ok(ConnectCredential::PrivateKey {
                passphrase: Some("pp".to_string())
            })
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::PrivateKey, "", true, true),
            Ok(ConnectCredential::Saved)
        );
        assert_eq!(
            resolve_dialog_credential(AuthMethodKind::PrivateKey, "", false, false),
            Ok(ConnectCredential::PrivateKey { passphrase: None })
        );
    }

    // -- toasts ------------------------------------------------------------

    #[test]
    fn toast_queue_expires_by_kind_and_respects_manual_close() {
        let t0 = Instant::now();
        let mut q = ToastQueue::new();
        assert!(q.is_empty());
        let success = q.push(ToastKind::Success, "已复制配置", t0);
        let info = q.push(ToastKind::Info, "已断开连接", t0);
        let warning = q.push(ToastKind::Warning, "连接已断开", t0);
        let error = q.push(ToastKind::Error, "连接被拒绝", t0);
        assert_eq!(q.len(), 4);
        assert_eq!(q.items()[0].id, success);
        assert!(!q.items()[0].closable);
        assert!(!q.items()[1].closable);
        assert!(!q.items()[2].closable);
        assert!(q.items()[3].closable, "errors can be closed manually");
        assert_eq!(q.items()[3].id, error);

        // Success/info (3.5 s) expire before warning/error (6 s).
        assert!(!q.expire(t0 + Duration::from_millis(3_499)));
        assert!(q.expire(t0 + Duration::from_millis(3_500)));
        let ids: Vec<u64> = q.items().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![warning, error]);
        assert!(!q.expire(t0 + Duration::from_millis(5_999)));
        assert!(q.expire(t0 + Duration::from_millis(6_000)));
        assert!(q.is_empty());
        assert_eq!(info, 2);

        // Manual dismiss removes only that toast and is idempotent.
        let _a = q.push(ToastKind::Error, "一", t0);
        let b = q.push(ToastKind::Error, "二", t0);
        assert!(q.dismiss(b));
        assert!(!q.dismiss(b));
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn toast_queue_caps_the_visible_toasts_and_keeps_the_newest() {
        let t0 = Instant::now();
        let mut q = ToastQueue::new();
        for i in 0..6 {
            q.push(ToastKind::Info, format!("toast {i}"), t0);
        }
        assert_eq!(q.len(), TOAST_MAX_VISIBLE);
        let messages: Vec<&str> = q.items().iter().map(|t| t.message.as_str()).collect();
        assert_eq!(messages, vec!["toast 2", "toast 3", "toast 4", "toast 5"]);
    }

    // -- connection UI state machine ---------------------------------------

    #[test]
    fn successful_connection_flow_with_first_contact_host_key() {
        let mut ui = ConnectionUi::new();
        let p = profile("p1");
        assert!(ui.start_attempt(&p, "linux-lab".to_string(), ConnectSource::Home));
        assert!(!ui.start_attempt(&p, "again".to_string(), ConnectSource::Home));
        assert_eq!(
            ui.pending.as_ref().unwrap().phase,
            ConnectionState::Connecting
        );

        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Connecting))
                .is_empty()
        );
        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::WaitingHostKey))
                .is_empty()
        );
        assert!(
            ui.on_event(&Event::HostKeyPrompt(unknown_prompt()))
                .is_empty()
        );
        let host_key = ui.host_key.as_ref().expect("prompt shown");
        assert!(!host_key.is_changed());
        assert_eq!(host_key.primary_label(), "信任并保存");
        assert_eq!(
            ui.pending.as_ref().unwrap().phase,
            ConnectionState::WaitingHostKey
        );
        assert_eq!(
            ui.pending.as_ref().unwrap().progress_label(),
            "正在等待确认主机指纹…"
        );

        assert!(ui.answer_host_key(HostKeyDecision::TrustAndSave));
        assert!(ui.host_key.is_none());
        assert!(
            !ui.answer_host_key(HostKeyDecision::Cancel),
            "no prompt open"
        );

        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Authenticating))
                .is_empty()
        );
        assert_eq!(
            ui.pending.as_ref().unwrap().phase,
            ConnectionState::Authenticating
        );

        let signals = ui.on_event(&Event::Connected(connected("p1")));
        assert_eq!(signals.len(), 1);
        let UiSignal::Connected(session) = &signals[0] else {
            panic!("expected Connected, got {:?}", signals[0]);
        };
        assert_eq!(session.display_name, "linux-lab");
        assert_eq!(session.home_dir, "/home/user");
        assert_eq!(session.endpoint(), "192.0.2.10:22");
        assert_eq!(ui.screen, Screen::Remote(session.clone()));
        assert!(ui.pending.is_none());
        assert!(ui.host_key.is_none());
        assert_eq!(ui.state, ConnectionState::Connected);
        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Connected))
                .is_empty()
        );
    }

    #[test]
    fn failed_attempt_reports_its_source_and_ignores_stale_failures() {
        // From the home list: failure is reported with source Home.
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "p1",
            ConnectError::ConnectionRefused,
        )));
        assert_eq!(signals.len(), 1);
        let UiSignal::ConnectFailed { failure, source } = &signals[0] else {
            panic!("expected ConnectFailed");
        };
        assert_eq!(*source, ConnectSource::Home);
        assert_eq!(failure.user_message(), "连接被拒绝，请检查主机地址和端口");
        assert!(ui.pending.is_none());
        assert_eq!(ui.screen, Screen::Home);
        // The trailing StateChanged(Disconnected) only updates the state.
        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Disconnected))
                .is_empty()
        );
        assert_eq!(ui.state, ConnectionState::Disconnected);

        // From the dialog: failure carries source Dialog (stays in the dialog).
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Dialog);
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "p1",
            ConnectError::AuthFailedPassword,
        )));
        let UiSignal::ConnectFailed { failure, source } = &signals[0] else {
            panic!("expected ConnectFailed");
        };
        assert_eq!(*source, ConnectSource::Dialog);
        assert_eq!(failure.user_message(), "认证失败，请检查用户名或密码");

        // A cancelled attempt: its late failure is ignored.
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Dialog);
        ui.cancel_pending();
        let signals = ui.on_event(&Event::ConnectFailed(failed("p1", ConnectError::Cancelled)));
        assert!(signals.is_empty());
        // Even a failure for a different profile is stale.
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "other",
            ConnectError::Cancelled,
        )));
        assert!(signals.is_empty());
        assert!(ui.pending.is_some(), "the current attempt is untouched");
    }

    #[test]
    fn host_key_cancel_reaches_the_engine_as_an_error_signal() {
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        ui.on_event(&Event::HostKeyPrompt(unknown_prompt()));
        assert!(ui.answer_host_key(HostKeyDecision::Cancel));
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "p1",
            ConnectError::HostKeyCancelled,
        )));
        assert_eq!(signals.len(), 1);
        assert_eq!(
            ui.screen,
            Screen::Home,
            "cancelling never leaves the home view"
        );
        assert!(ui.host_key.is_none());
    }

    #[test]
    fn changed_host_key_needs_two_clicks_before_updating() {
        let prompt = changed_prompt();
        let mut state = HostKeyState::new(prompt);
        assert!(state.is_changed());
        assert_eq!(state.primary_label(), "更新指纹并继续");
        assert_eq!(state.press_primary(), UpdatePress::Armed);
        assert_eq!(state.primary_label(), "确认更新并继续");
        assert_eq!(state.press_primary(), UpdatePress::Confirmed);

        // Unknown hosts do not use the two-step confirmation.
        let mut unknown = HostKeyState::new(unknown_prompt());
        assert!(!unknown.is_changed());
        assert_eq!(unknown.press_primary(), UpdatePress::Armed);

        // Through the UI state machine: the prompt surfaces as changed and
        // the update decision clears it.
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        ui.on_event(&Event::HostKeyPrompt(changed_prompt()));
        let host_key = ui.host_key.as_mut().unwrap();
        assert!(host_key.is_changed());
        assert_eq!(host_key.press_primary(), UpdatePress::Armed);
        assert_eq!(host_key.press_primary(), UpdatePress::Confirmed);
        assert!(ui.answer_host_key(HostKeyDecision::UpdateAndContinue));
        assert!(ui.host_key.is_none());
        assert!(
            ui.pending.is_some(),
            "the attempt continues after confirmation"
        );
    }

    #[test]
    fn user_disconnect_returns_to_home_and_reports_the_reason() {
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        ui.on_event(&Event::Connected(connected("p1")));
        // Engine order for an active disconnect.
        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Disconnecting))
                .is_empty()
        );
        let info = DisconnectedInfo {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".into(),
            port: 22,
            reason: DisconnectReason::UserRequested,
        };
        let signals = ui.on_event(&Event::Disconnected(info));
        assert_eq!(signals.len(), 1);
        let UiSignal::Disconnected { info } = &signals[0] else {
            panic!("expected Disconnected");
        };
        assert_eq!(info.reason.user_message(), "已断开连接");
        assert_eq!(ui.screen, Screen::Home);
        assert!(
            ui.on_event(&Event::StateChanged(ConnectionState::Disconnected))
                .is_empty()
        );
        assert_eq!(ui.state, ConnectionState::Disconnected);
    }

    #[test]
    fn passive_disconnect_reports_the_engine_reason() {
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home);
        ui.on_event(&Event::Connected(connected("p1")));
        let info = DisconnectedInfo {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".into(),
            port: 22,
            reason: DisconnectReason::KeepaliveTimeout,
        };
        let signals = ui.on_event(&Event::Disconnected(info));
        let UiSignal::Disconnected { info } = &signals[0] else {
            panic!("expected Disconnected");
        };
        assert!(info.reason.user_message().contains("服务器长时间无响应"));
        assert_eq!(ui.screen, Screen::Home);
    }

    #[test]
    fn local_clock_formats_hh_mm_ss_with_offset() {
        assert_eq!(format_local_clock(0, 0), "00:00:00");
        assert_eq!(format_local_clock(3_661, 0), "01:01:01");
        assert_eq!(format_local_clock(0, 8 * 3_600), "08:00:00");
        assert_eq!(
            format_local_datetime(1_700_000_000, 8 * 3_600),
            "2023-11-15 06:13:20"
        );
        assert_eq!(format_local_datetime(0, 0), "1970-01-01 00:00:00");
        assert_eq!(format_local_clock(0, -5 * 3_600), "19:00:00");
    }

    #[test]
    fn replaced_session_returns_to_home_without_a_disconnect_toast() {
        let mut ui = ConnectionUi::new();
        ui.start_attempt(&profile("p1"), "old".into(), ConnectSource::Home);
        ui.on_event(&Event::Connected(connected("p1")));
        // Starting a new connection while connected: the engine replaces the
        // old session first and emits Disconnected(ReplacedByNewConnection).
        assert!(ui.start_attempt(&profile("p2"), "new".into(), ConnectSource::Dialog));
        let info = DisconnectedInfo {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".into(),
            port: 22,
            reason: DisconnectReason::ReplacedByNewConnection,
        };
        let signals = ui.on_event(&Event::Disconnected(info));
        assert!(
            signals.is_empty(),
            "replacement is not a user-facing disconnect"
        );
        assert_eq!(
            ui.screen,
            Screen::Home,
            "old session is gone behind the dialog"
        );
        assert!(ui.pending.is_some());
        // The new attempt then fails inside the dialog (source Dialog).
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "p2",
            ConnectError::ConnectionTimedOut,
        )));
        assert!(matches!(
            &signals[0],
            UiSignal::ConnectFailed {
                source: ConnectSource::Dialog,
                ..
            }
        ));
        assert_eq!(ui.screen, Screen::Home);
        assert!(ui.pending.is_none());
    }

    #[test]
    fn failure_for_a_superseded_attempt_does_not_steal_the_connected_screen() {
        let mut ui = ConnectionUi::new();
        assert!(ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home));
        ui.on_event(&Event::Connected(connected("p1")));
        assert!(matches!(ui.screen, Screen::Remote(_)));
        // A stale failure for another profile is ignored and the remote view stays.
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "stale",
            ConnectError::Cancelled,
        )));
        assert!(signals.is_empty());
        assert!(matches!(ui.screen, Screen::Remote(_)));
        let _ = ConnectStage::Connecting; // keep the import used in debug builds
    }
    fn reconnect_snapshot(
        profile_id: &str,
        attempt: u32,
        failures: u32,
        phase: crate::ssh::ReconnectPhase,
    ) -> ReconnectSnapshot {
        ReconnectSnapshot {
            profile_id: ProfileId::from(profile_id),
            host: "192.0.2.10".to_string(),
            port: 22,
            attempt,
            failures,
            phase,
            last_error: None,
            last_disconnect: Some(DisconnectReason::KeepaliveTimeout),
        }
    }

    #[test]
    fn reconnect_keeps_the_remote_snapshot_until_it_succeeds() {
        let mut ui = ConnectionUi::new();
        assert!(ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home));
        ui.on_event(&Event::Connected(connected("p1")));
        assert!(matches!(ui.screen, Screen::Remote(_)));

        let first = reconnect_snapshot("p1", 1, 0, crate::ssh::ReconnectPhase::Attempting);
        let signals = ui.on_event(&Event::Reconnect(first.clone()));
        assert_eq!(ui.state, ConnectionState::Reconnecting);
        assert!(matches!(ui.screen, Screen::Remote(_)));
        assert_eq!(ui.reconnect.as_ref(), Some(&first));
        assert!(matches!(
            signals.as_slice(),
            [UiSignal::ReconnectStarted(snapshot)] if snapshot == &first
        ));

        // Attempt progress updates do not re-emit ReconnectStarted and auth
        // phases must not overwrite the Reconnecting state.
        let waiting = reconnect_snapshot(
            "p1",
            2,
            1,
            crate::ssh::ReconnectPhase::Waiting {
                next_retry_at: Instant::now(),
            },
        );
        assert!(ui.on_event(&Event::Reconnect(waiting.clone())).is_empty());
        assert_eq!(ui.reconnect.as_ref(), Some(&waiting));
        ui.on_event(&Event::StateChanged(ConnectionState::Authenticating));
        assert_eq!(ui.state, ConnectionState::Reconnecting);

        // A successful reconnect keeps the profile display name and emits
        // Reconnected instead of resetting a brand-new session.
        let signals = ui.on_event(&Event::Connected(connected("p1")));
        let [UiSignal::Reconnected(session)] = signals.as_slice() else {
            panic!("expected Reconnected, got {signals:?}");
        };
        assert_eq!(session.display_name, "linux-lab");
        assert!(ui.reconnect.is_none());
        assert_eq!(ui.state, ConnectionState::Connected);
        assert!(matches!(ui.screen, Screen::Remote(_)));

        // A terminal failure ends automatic reconnect and returns to home.
        ui.on_event(&Event::Reconnect(reconnect_snapshot(
            "p1",
            1,
            0,
            crate::ssh::ReconnectPhase::Attempting,
        )));
        let signals = ui.on_event(&Event::ConnectFailed(failed(
            "p1",
            ConnectError::AuthFailedPassword,
        )));
        assert!(matches!(
            signals.as_slice(),
            [UiSignal::ReconnectFailed { failure }] if failure.error == ConnectError::AuthFailedPassword
        ));
        assert_eq!(ui.screen, Screen::Home);
        assert!(ui.reconnect.is_none());
        assert_eq!(ui.state, ConnectionState::Disconnected);
    }

    #[test]
    fn user_disconnect_during_reconnect_returns_home_and_clears_reconnect() {
        let mut ui = ConnectionUi::new();
        assert!(ui.start_attempt(&profile("p1"), "linux-lab".into(), ConnectSource::Home));
        ui.on_event(&Event::Connected(connected("p1")));
        ui.on_event(&Event::Reconnect(reconnect_snapshot(
            "p1",
            1,
            0,
            crate::ssh::ReconnectPhase::Attempting,
        )));
        let info = DisconnectedInfo {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".to_string(),
            port: 22,
            reason: DisconnectReason::UserRequested,
        };
        let signals = ui.on_event(&Event::Disconnected(info));
        assert!(matches!(
            signals.as_slice(),
            [UiSignal::Disconnected { .. }]
        ));
        assert_eq!(ui.screen, Screen::Home);
        assert!(ui.reconnect.is_none());
    }

    #[test]
    fn reconnect_copy_uses_ceiling_countdown_and_failure_details() {
        let now = Instant::now();
        let next = now + Duration::from_millis(1500);
        assert_eq!(
            reconnect_remaining_secs(next, now),
            2,
            "1.5s rounds up to 2s"
        );
        assert_eq!(
            reconnect_remaining_secs(now + Duration::from_millis(50), now),
            1,
            "countdown never shows 0"
        );
        let attempting = ReconnectSnapshot {
            profile_id: ProfileId::from("p1"),
            host: "192.0.2.10".to_string(),
            port: 22,
            attempt: 1,
            failures: 0,
            phase: ReconnectPhase::Attempting,
            last_error: None,
            last_disconnect: Some(DisconnectReason::KeepaliveTimeout),
        };
        assert_eq!(
            reconnect_status_label("linux-lab", &attempting, now),
            "正在重连 linux-lab（第 1 次）"
        );
        assert_eq!(
            reconnect_banner_message(&attempting, now),
            "连接已断开，正在重连（第 1 次）…"
        );
        let waiting = ReconnectSnapshot {
            attempt: 3,
            failures: 2,
            phase: ReconnectPhase::Waiting {
                next_retry_at: next,
            },
            last_error: Some(ConnectError::ConnectionTimedOut),
            ..attempting
        };
        assert_eq!(
            reconnect_status_label("linux-lab", &waiting, now),
            "正在重连 linux-lab（第 3 次，2 秒后）"
        );
        let banner = reconnect_banner_message(&waiting, now);
        assert!(banner.contains("无法连接到 192.0.2.10："), "{banner}");
        assert!(banner.contains("（第 2 次重连失败）"), "{banner}");
        assert!(banner.ends_with("将在 2 秒后重试。"), "{banner}");
    }
}
