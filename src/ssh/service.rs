//! SSH connection engine: background runtime, commands/events, host-key
//! verification, authentication and SFTP session setup (M1a).
//!
//! # How the UI (M1b) uses it
//!
//! ```text
//! UI thread (GPUI)                         background (dedicated tokio runtime)
//! ────────────────                         ───────────────────────────────────
//! let mut ssh = SshService::new(config)?;  worker task + connect task
//! ssh.connect(ConnectRequest::from_profile(&profile, credential));
//!                                          StateChanged(Connecting)
//!                                          ... handshake pauses in check_server_key
//!                                          StateChanged(WaitingHostKey)
//!                                          HostKeyPrompt { kind: Unknown }
//! poll with a GPUI timer:                  ── wait, no credentials sent yet ──
//! while let Some(event) = ssh.try_recv_event() { ... }
//! ssh.respond_host_key(HostKeyDecision::TrustAndSave);
//!                                          learns known_hosts, continues
//!                                          StateChanged(Authenticating)
//!                                          Connected { home_dir } + StateChanged(Connected)
//! ssh.active_sftp();                       // SFTP session for M2 browsing
//! ssh.disconnect();
//!                                          StateChanged(Disconnecting)
//!                                          Disconnected { reason: UserRequested }
//!                                          StateChanged(Disconnected)
//! ```
//!
//! * [`SshService::try_recv_event`] never blocks (use it from a GPUI timer or
//!   `cx.spawn` loop); [`SshService::recv_event`] is the async equivalent for
//!   tests. Commands are sent through an unbounded channel and never block.
//! * At most one session exists at a time (US-107 AC1): a new
//!   `Connect` cleanly disconnects the previous session first and emits
//!   `Disconnected { reason: ReplacedByNewConnection }`.
//! * A host key that differs from the saved record is **never** accepted or
//!   overwritten automatically: the engine emits
//!   `HostKeyPrompt { kind: Changed { .. } }` and only continues after
//!   `HostKeyDecision::UpdateAndContinue`. `Cancel` (or `TrustAndSave`, which
//!   is not valid for a changed host) aborts the connection and keeps the old
//!   record (US-105). For an unknown host only `TrustAndSave` continues.
//! * KeepAlive defaults: interval 10 s, max 2, `inactivity_timeout =
//!   None`, `nodelay = true`.
//! * Auto-reconnect/backoff, directory snapshot/restore and SFTP browsing are
//!   M2/M4; M1a deliberately has no retry loop.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use russh::Disconnect;
use russh::client::{self, DisconnectReason as RusshDisconnectReason, Handle};
use russh::keys::ssh_key::{Algorithm, HashAlg, PublicKey};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::client::{RawSftpSession, SftpSession};
use tokio::net::{TcpStream, lookup_host};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::config::{
    AuthMethod, AuthMethodKind, Clock, Profile, ProfileId, default_known_hosts_path,
    default_log_path, format_endpoint, system_clock,
};
use crate::credentials::{CredentialKind, CredentialStore};
use crate::logging::{AppLog, LogLevel, raw_event};

use super::auth::{self, KeyError, KeyErrorKind};
use super::console::{self, ConsoleFailure, ConsoleOpenError, ConsoleRequest, ConsoleSignal};
use super::known_hosts::{self, KnownHostStatus};

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Connection state shown in the UI (status bar / navigation / dialogs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// No session and no attempt in flight.
    Disconnected,
    /// Resolving / TCP connect / SSH handshake in progress.
    Connecting,
    /// Handshake paused: waiting for the user to answer a `HostKeyPrompt`.
    WaitingHostKey,
    /// Key exchange finished, authenticating (and opening SFTP).
    Authenticating,
    /// Authenticated, SFTP subsystem ready.
    Connected,
    /// A live session dropped unexpectedly and is being re-established
    /// automatically (with backoff).
    Reconnecting,
    /// Cleanly closing an existing session (or cancelling an attempt).
    Disconnecting,
}

impl ConnectionState {
    /// Short label for status indicators (Simplified Chinese).
    pub fn label(&self) -> &'static str {
        match self {
            ConnectionState::Disconnected => "已断开",
            ConnectionState::Connecting => "连接中",
            ConnectionState::WaitingHostKey => "等待确认主机指纹",
            ConnectionState::Authenticating => "正在认证",
            ConnectionState::Connected => "已连接",
            ConnectionState::Reconnecting => "正在重连",
            ConnectionState::Disconnecting => "正在断开",
        }
    }

    /// `true` only in [`ConnectionState::Connected`].
    pub fn is_connected(&self) -> bool {
        matches!(self, ConnectionState::Connected)
    }
}

/// Phase in which a connection attempt failed (`ConnectFailure::stage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectStage {
    /// Reading credentials from the credential store / loading the private key.
    Preparing,
    /// DNS resolution, TCP connect and SSH handshake.
    Connecting,
    /// Host key confirmation was cancelled or the changed key was rejected.
    HostKey,
    /// Password / public-key authentication.
    Authenticating,
    /// Opening the SFTP subsystem and resolving the home directory.
    OpeningSftp,
}

impl ConnectStage {
    /// Short label for UI details (Simplified Chinese).
    pub fn label(&self) -> &'static str {
        match self {
            ConnectStage::Preparing => "准备连接",
            ConnectStage::Connecting => "建立连接",
            ConnectStage::HostKey => "主机密钥校验",
            ConnectStage::Authenticating => "身份认证",
            ConnectStage::OpeningSftp => "打开 SFTP 会话",
        }
    }

    /// Stable snake_case name for raw log events.
    pub fn name(&self) -> &'static str {
        match self {
            ConnectStage::Preparing => "preparing",
            ConnectStage::Connecting => "connecting",
            ConnectStage::HostKey => "host_key",
            ConnectStage::Authenticating => "authenticating",
            ConnectStage::OpeningSftp => "opening_sftp",
        }
    }
}

/// Stable failure categories with a Simplified Chinese user message
/// (US-102 AC2, US-103 AC3, US-104, US-105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    /// Password authentication was rejected by the server.
    AuthFailedPassword,
    /// The server rejected the private key (not in `authorized_keys`).
    PublicKeyRejected,
    /// DNS lookup, TCP connect, handshake or authentication timed out.
    ConnectionTimedOut,
    /// TCP connection refused (nothing listening on host:port).
    ConnectionRefused,
    /// Host / network unreachable.
    HostUnreachable,
    /// The host name could not be resolved (DNS failure).
    DnsResolutionFailed,
    /// The private key file does not exist.
    PrivateKeyNotFound,
    /// The private key file exists but cannot be read.
    PrivateKeyUnreadable,
    /// The private key format is not supported / the file is not a key.
    PrivateKeyUnsupported,
    /// The private key is encrypted and no passphrase was supplied.
    PrivateKeyPassphraseRequired,
    /// The private key passphrase is wrong (or the key is corrupt).
    PrivateKeyWrongPassphrase,
    /// No saved credential exists for a `ConnectCredential::Saved` request.
    SavedCredentialMissing,
    /// The credential store (Windows Credential Manager) could not be read.
    CredentialStore(String),
    /// The request has no usable credential for its authentication method.
    CredentialMissing,
    /// The user cancelled the first-contact host key confirmation (US-104).
    HostKeyCancelled,
    /// The host key changed and the user did not accept the new key (US-105).
    HostKeyChangedRejected {
        /// Algorithm of the saved record.
        saved_algorithm: String,
        /// Fingerprint of the saved record.
        saved_fingerprint: String,
        /// Algorithm presented by the server.
        current_algorithm: String,
        /// Fingerprint presented by the server.
        current_fingerprint: String,
    },
    /// `known_hosts` could not be read, parsed, learned or updated.
    HostKeyStore(String),
    /// Authenticated, but the SFTP subsystem or `realpath(".")` failed.
    SftpUnavailable(String),
    /// The attempt was cancelled by `Disconnect` / a new `Connect`.
    Cancelled,
    /// Any other SSH transport / protocol error.
    Transport(String),
}

impl ConnectError {
    /// Simplified Chinese message for a toast / dialog.
    pub fn user_message(&self) -> String {
        match self {
            ConnectError::AuthFailedPassword => "认证失败，请检查用户名或密码".to_string(),
            ConnectError::PublicKeyRejected => {
                "认证失败：服务器拒绝了该私钥，请确认对应公钥已添加到服务器的 authorized_keys"
                    .to_string()
            }
            ConnectError::ConnectionTimedOut => {
                "连接超时，请检查主机地址、端口和网络连接".to_string()
            }
            ConnectError::ConnectionRefused => "连接被拒绝，请检查主机地址和端口".to_string(),
            ConnectError::HostUnreachable => "无法访问主机，请检查网络连接".to_string(),
            ConnectError::DnsResolutionFailed => "无法解析主机名，请检查主机地址".to_string(),
            ConnectError::PrivateKeyNotFound => "找不到私钥文件，请检查文件路径".to_string(),
            ConnectError::PrivateKeyUnreadable => "无法读取私钥文件，请检查文件权限".to_string(),
            ConnectError::PrivateKeyUnsupported => {
                "不支持的私钥格式（仅支持 OpenSSH/PEM 的 RSA、ECDSA、Ed25519 私钥）".to_string()
            }
            ConnectError::PrivateKeyPassphraseRequired => "该私钥已加密，请输入口令".to_string(),
            ConnectError::PrivateKeyWrongPassphrase => "私钥口令错误，请重新输入".to_string(),
            ConnectError::SavedCredentialMissing => {
                "未找到已保存的凭据，请重新输入密码或口令".to_string()
            }
            ConnectError::CredentialStore(detail) => {
                format!("无法读取 Windows 凭据管理器：{detail}")
            }
            ConnectError::CredentialMissing => "缺少连接凭据，请重新输入密码或口令".to_string(),
            ConnectError::HostKeyCancelled => "已取消主机密钥确认，连接已中止".to_string(),
            ConnectError::HostKeyChangedRejected { .. } => {
                "主机密钥与已保存记录不一致，连接已中止（原记录未修改）".to_string()
            }
            ConnectError::HostKeyStore(detail) => {
                format!("无法读写主机密钥记录（known_hosts）：{detail}")
            }
            ConnectError::SftpUnavailable(detail) => {
                format!("已登录，但无法启动 SFTP 会话：{detail}")
            }
            ConnectError::Cancelled => "连接已取消".to_string(),
            ConnectError::Transport(detail) => format!("SSH 连接出错：{detail}"),
        }
    }

    /// Phase in which this error occurred (used for `ConnectFailure::stage`).
    pub fn stage(&self) -> ConnectStage {
        match self {
            ConnectError::PrivateKeyNotFound
            | ConnectError::PrivateKeyUnreadable
            | ConnectError::PrivateKeyUnsupported
            | ConnectError::PrivateKeyPassphraseRequired
            | ConnectError::PrivateKeyWrongPassphrase
            | ConnectError::SavedCredentialMissing
            | ConnectError::CredentialStore(_)
            | ConnectError::CredentialMissing => ConnectStage::Preparing,
            ConnectError::HostKeyCancelled | ConnectError::HostKeyChangedRejected { .. } => {
                ConnectStage::HostKey
            }
            ConnectError::HostKeyStore(_) => ConnectStage::HostKey,
            ConnectError::AuthFailedPassword | ConnectError::PublicKeyRejected => {
                ConnectStage::Authenticating
            }
            ConnectError::SftpUnavailable(_) => ConnectStage::OpeningSftp,
            ConnectError::ConnectionTimedOut
            | ConnectError::ConnectionRefused
            | ConnectError::HostUnreachable
            | ConnectError::DnsResolutionFailed
            | ConnectError::Cancelled
            | ConnectError::Transport(_) => ConnectStage::Connecting,
        }
    }

    /// Stable label for logs and tests (never contains credentials).
    pub fn kind(&self) -> &'static str {
        match self {
            ConnectError::AuthFailedPassword => "auth_failed_password",
            ConnectError::PublicKeyRejected => "public_key_rejected",
            ConnectError::ConnectionTimedOut => "connection_timed_out",
            ConnectError::ConnectionRefused => "connection_refused",
            ConnectError::HostUnreachable => "host_unreachable",
            ConnectError::DnsResolutionFailed => "dns_resolution_failed",
            ConnectError::PrivateKeyNotFound => "private_key_not_found",
            ConnectError::PrivateKeyUnreadable => "private_key_unreadable",
            ConnectError::PrivateKeyUnsupported => "private_key_unsupported",
            ConnectError::PrivateKeyPassphraseRequired => "private_key_passphrase_required",
            ConnectError::PrivateKeyWrongPassphrase => "private_key_wrong_passphrase",
            ConnectError::SavedCredentialMissing => "saved_credential_missing",
            ConnectError::CredentialStore(_) => "credential_store_error",
            ConnectError::CredentialMissing => "credential_missing",
            ConnectError::HostKeyCancelled => "host_key_cancelled",
            ConnectError::HostKeyChangedRejected { .. } => "host_key_changed_rejected",
            ConnectError::HostKeyStore(_) => "host_key_store_error",
            ConnectError::SftpUnavailable(_) => "sftp_unavailable",
            ConnectError::Cancelled => "cancelled",
            ConnectError::Transport(_) => "transport_error",
        }
    }
}

impl ConnectError {
    /// Whether an automatic reconnect attempt should retry after this error.
    /// Authentication, key, credential and host-key failures are terminal so
    /// the application never loops against a locked account or a changed key.
    pub fn is_reconnect_retryable(&self) -> bool {
        matches!(
            self,
            ConnectError::ConnectionTimedOut
                | ConnectError::ConnectionRefused
                | ConnectError::HostUnreachable
                | ConnectError::DnsResolutionFailed
                | ConnectError::Transport(_)
                | ConnectError::SftpUnavailable(_)
        )
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for ConnectError {}

/// Why a live session ended (passive) or was closed (active).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// `Disconnect` was sent while connected.
    UserRequested,
    /// A new `Connect` replaced the previous session (US-107 AC1).
    ReplacedByNewConnection,
    /// The server sent `SSH_MSG_DISCONNECT` (graceful shutdown, idle timeout, ...).
    Remote {
        /// Disconnect reason code name, e.g. `ByApplication`.
        reason: String,
        /// Server-provided description (may be empty).
        message: String,
    },
    /// No data from the server for `(keepalive_max + 1) × keepalive_interval`
    /// (~30 s for 10 s × 2).
    KeepaliveTimeout,
    /// Transport error / connection closed locally or by the network.
    Transport(String),
}

impl DisconnectReason {
    /// Simplified Chinese message for a status bar / toast.
    pub fn user_message(&self) -> String {
        match self {
            DisconnectReason::UserRequested => "已断开连接".to_string(),
            DisconnectReason::ReplacedByNewConnection => "已切换到新的连接".to_string(),
            DisconnectReason::Remote { reason, message } if message.is_empty() => {
                format!("服务器已断开连接（{reason}）")
            }
            DisconnectReason::Remote { reason, message } => {
                format!("服务器已断开连接（{reason}：{message}）")
            }
            DisconnectReason::KeepaliveTimeout => "连接已断开：服务器长时间无响应".to_string(),
            DisconnectReason::Transport(detail) => format!("连接已断开：{detail}"),
        }
    }

    /// Stable label for logs and tests.
    pub fn kind(&self) -> &'static str {
        match self {
            DisconnectReason::UserRequested => "user_requested",
            DisconnectReason::ReplacedByNewConnection => "replaced_by_new_connection",
            DisconnectReason::Remote { .. } => "remote_disconnect",
            DisconnectReason::KeepaliveTimeout => "keepalive_timeout",
            DisconnectReason::Transport(_) => "transport_error",
        }
    }

    /// Whether losing the session this way should trigger automatic
    /// reconnect (network/server drops). Explicit user disconnect and
    /// replacement never reconnect.
    pub fn is_unexpected(&self) -> bool {
        matches!(
            self,
            DisconnectReason::Remote { .. }
                | DisconnectReason::KeepaliveTimeout
                | DisconnectReason::Transport(_)
        )
    }
}

impl fmt::Display for DisconnectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

/// The user's answer to a `HostKeyPrompt` event (US-104, US-105).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyDecision {
    /// Unknown host: trust the key and append it to `known_hosts`, continue.
    TrustAndSave,
    /// Changed host: replace the saved record and continue. This is only
    /// valid for `HostKeyPromptKind::Changed`; for an unknown host it is
    /// treated as `Cancel`.
    UpdateAndContinue,
    /// Abort the connection and leave `known_hosts` untouched.
    Cancel,
}

/// Details of a host key prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyPrompt {
    /// Profile being connected.
    pub profile_id: ProfileId,
    /// Host as entered in the profile.
    pub host: String,
    /// Port as entered in the profile.
    pub port: u16,
    /// Algorithm presented by the server (e.g. `ssh-ed25519`).
    pub algorithm: String,
    /// SHA-256 fingerprint presented by the server (`SHA256:...`).
    pub fingerprint: String,
    /// First contact or changed key.
    pub kind: HostKeyPromptKind,
}

impl HostKeyPrompt {
    /// `host:port` for the dialog title.
    pub fn endpoint(&self) -> String {
        format_endpoint(&self.host, self.port)
    }

    /// `true` for a changed host key warning (US-105).
    pub fn is_changed(&self) -> bool {
        matches!(self.kind, HostKeyPromptKind::Changed { .. })
    }
}

/// Whether the prompt is for a new host or a changed key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyPromptKind {
    /// No key was recorded for this `host:port` (US-104).
    Unknown,
    /// A key was recorded and differs from the presented key (US-105).
    Changed {
        /// Algorithm of the saved record.
        saved_fingerprint: String,
        /// Algorithm of the saved record.
        saved_algorithm: String,
        /// Fingerprint presented by the server.
        current_fingerprint: String,
        /// Algorithm presented by the server.
        current_algorithm: String,
    },
}

/// Payload of `Event::Connected`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedInfo {
    /// Profile that connected.
    pub profile_id: ProfileId,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User name.
    pub username: String,
    /// Remote home directory from `realpath(".")` (the remote view opens here).
    pub home_dir: String,
}

impl ConnectedInfo {
    /// `host:port`.
    pub fn endpoint(&self) -> String {
        format_endpoint(&self.host, self.port)
    }
}

/// Payload of `Event::ConnectFailed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectFailure {
    /// Profile of the failed attempt.
    pub profile_id: ProfileId,
    /// Host of the failed attempt.
    pub host: String,
    /// Port of the failed attempt.
    pub port: u16,
    /// Phase in which the attempt failed.
    pub stage: ConnectStage,
    /// Stable error category with `user_message()`.
    pub error: ConnectError,
}

impl ConnectFailure {
    fn new(ctx: &ConnectContext, error: ConnectError) -> Self {
        Self {
            profile_id: ctx.profile_id.clone(),
            host: ctx.host.clone(),
            port: ctx.port,
            stage: error.stage(),
            error,
        }
    }

    /// `host:port`.
    pub fn endpoint(&self) -> String {
        format_endpoint(&self.host, self.port)
    }

    /// Simplified Chinese message for the UI.
    pub fn user_message(&self) -> String {
        self.error.user_message()
    }
}

/// Payload of `Event::Disconnected`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisconnectedInfo {
    /// Profile of the ended session.
    pub profile_id: ProfileId,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Why it ended.
    pub reason: DisconnectReason,
}

/// Phase of an automatic reconnect cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconnectPhase {
    /// A connection attempt is currently in flight.
    Attempting,
    /// Waiting for the backoff timer before the next attempt.
    Waiting {
        /// When the next attempt will start (process-local clock).
        next_retry_at: Instant,
    },
}

/// Snapshot of an automatic reconnect cycle, emitted by
/// [`Event::Reconnect`] whenever the attempt/failure state changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconnectSnapshot {
    /// Profile that is being reconnected.
    pub profile_id: ProfileId,
    /// Host of the profile.
    pub host: String,
    /// Port of the profile.
    pub port: u16,
    /// Number of the current (or next) reconnect attempt, starting at 1.
    pub attempt: u32,
    /// Number of failed reconnect attempts so far.
    pub failures: u32,
    /// Whether an attempt is in flight or a backoff timer is pending.
    pub phase: ReconnectPhase,
    /// Failure of the most recent attempt, if any.
    pub last_error: Option<ConnectError>,
    /// Reason the live session ended before reconnecting.
    pub last_disconnect: Option<DisconnectReason>,
}

impl ReconnectSnapshot {
    /// `host:port` for banners and logs.
    pub fn endpoint(&self) -> String {
        format_endpoint(&self.host, self.port)
    }
}

/// Events emitted by [`SshService`] (poll from the UI thread).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Authoritative state transitions: `Connecting`, `WaitingHostKey`,
    /// `Authenticating`, `Connected`, `Disconnecting`, `Disconnected`.
    StateChanged(ConnectionState),
    /// The handshake is paused until `respond_host_key` is called.
    HostKeyPrompt(HostKeyPrompt),
    /// Connected and SFTP ready; `active_sftp()` now returns the session.
    Connected(ConnectedInfo),
    /// The attempt failed; a `StateChanged(Disconnected)` follows.
    ConnectFailed(ConnectFailure),
    /// A live session ended (user, new connection, server or network).
    Disconnected(DisconnectedInfo),
    /// Automatic reconnect status changed (first emitted immediately after an
    /// unexpected disconnect; `Disconnected` is only emitted when reconnect
    /// terminates).
    Reconnect(ReconnectSnapshot),
    /// Opening a remote console window (`cmd` / `powershell` in the path bar)
    /// failed before the shell started.
    ConsoleFailed(ConsoleFailure),
}

/// Authentication method requested for a connection attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectAuth {
    /// Password authentication.
    Password,
    /// Public-key authentication with a local key file.
    PrivateKey {
        /// Path of the private key file.
        key_path: String,
    },
}

/// Credential supplied for a connection attempt (redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub enum ConnectCredential {
    /// Password typed in the dialog (kept in memory for this request only).
    Password(String),
    /// Private-key passphrase typed in the dialog (`None` for an unencrypted
    /// key; an empty string is treated as `None`).
    PrivateKey {
        /// Passphrase shown in the dialog, if any.
        passphrase: Option<String>,
    },
    /// Read the secret saved in the credential store: the password for
    /// password auth, the passphrase for private-key auth (no saved
    /// passphrase simply means "try without a passphrase").
    Saved,
}

impl fmt::Debug for ConnectCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectCredential::Password(_) => f.write_str("Password(<redacted>)"),
            ConnectCredential::PrivateKey { passphrase } => write!(
                f,
                "PrivateKey {{ passphrase: {} }}",
                if passphrase.as_deref().is_some_and(|p| !p.is_empty()) {
                    "<redacted>"
                } else {
                    "none"
                }
            ),
            ConnectCredential::Saved => f.write_str("Saved"),
        }
    }
}

/// Everything the engine needs to connect once (redacted in `Debug`).
///
/// Build it with [`ConnectRequest::from_profile`]; the credential is typed in
/// the dialog ([`ConnectCredential::Password`] /
/// [`ConnectCredential::PrivateKey`]) or read from the saved credential store
/// ([`ConnectCredential::Saved`]). The engine never writes credentials.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectRequest {
    /// Profile being connected (also the credential store key).
    pub profile_id: ProfileId,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User name.
    pub username: String,
    /// Authentication method.
    pub auth: ConnectAuth,
    /// Credential for this attempt.
    pub credential: ConnectCredential,
}

impl ConnectRequest {
    /// Builds a request from a saved profile and a credential source.
    pub fn from_profile(profile: &Profile, credential: ConnectCredential) -> Self {
        let auth = match &profile.auth {
            AuthMethod::Password => ConnectAuth::Password,
            AuthMethod::PrivateKey { key_path } => ConnectAuth::PrivateKey {
                key_path: key_path.clone(),
            },
        };
        Self {
            profile_id: profile.id.clone(),
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            auth,
            credential,
        }
    }
}

impl fmt::Debug for ConnectRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectRequest")
            .field("profile_id", &self.profile_id)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth", &self.auth)
            .field("credential", &self.credential)
            .finish()
    }
}

/// Failure while opening an extra SFTP channel for transfers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferChannelError {
    /// No authenticated session is active.
    NotConnected,
    /// Opening the channel or initializing SFTP timed out.
    Timeout,
    /// The SSH server rejected or failed the channel/subsystem request.
    Transport(String),
}

impl TransferChannelError {
    /// Stable snake_case name for logs.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::Timeout => "timeout",
            Self::Transport(_) => "transport",
        }
    }
}

impl fmt::Display for TransferChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected => f.write_str("会话未连接"),
            Self::Timeout => f.write_str("打开传输通道超时"),
            Self::Transport(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TransferChannelError {}

/// Event forwarded from an SSH `exec` channel opened with
/// [`SshService::open_exec`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecEvent {
    /// Bytes the remote command wrote to stdout.
    Data(Vec<u8>),
    /// The channel ended (server closed it, or the session ended).
    Closed {
        /// Exit status reported by the server, when available.
        exit_status: Option<u32>,
        /// The command was terminated by a signal (no exit status).
        signal: bool,
    },
}

/// A live remote `exec` command stream.
///
/// Dropping the stream (or calling [`ExecStream::cancel`]) closes the SSH
/// channel, which stops the remote process.
pub struct ExecStream {
    rx: mpsc::Receiver<ExecEvent>,
    cancel: Option<oneshot::Sender<()>>,
}

impl fmt::Debug for ExecStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecStream").finish_non_exhaustive()
    }
}

impl ExecStream {
    /// Awaits the next event; `None` after the stream was cancelled.
    pub async fn recv(&mut self) -> Option<ExecEvent> {
        self.rx.recv().await
    }

    /// Closes the channel and stops forwarding events.
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

/// Failure while opening or starting a remote `exec` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    /// No authenticated session is active.
    NotConnected,
    /// Opening the channel or starting the command timed out.
    Timeout,
    /// The server rejected the exec request or closed the channel before it
    /// was accepted.
    Rejected,
    /// Transport failure while opening the channel or sending the request.
    Transport(String),
}

impl ExecError {
    /// Stable snake_case name for logs.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::Timeout => "timeout",
            Self::Rejected => "rejected",
            Self::Transport(_) => "transport",
        }
    }
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected => f.write_str("会话未连接"),
            Self::Timeout => f.write_str("打开远程命令超时"),
            Self::Rejected => f.write_str("服务器不允许执行远程命令"),
            Self::Transport(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ExecError {}

/// Cloneable command handle for opening one-shot remote `exec` streams.
#[derive(Clone)]
pub struct SshExecHandle {
    command_tx: mpsc::UnboundedSender<Command>,
}

impl SshExecHandle {
    /// Requests a one-shot `exec` channel on the active connection.
    pub fn open_exec(
        &self,
        command: String,
        timeout: Duration,
    ) -> Option<oneshot::Receiver<Result<ExecStream, ExecError>>> {
        let (reply, receiver) = oneshot::channel();
        if self
            .command_tx
            .send(Command::OpenExec {
                command,
                timeout,
                reply,
            })
            .is_ok()
        {
            Some(receiver)
        } else {
            None
        }
    }
}

/// Commands accepted by [`SshService`].
pub enum Command {
    /// Start a connection attempt. Any active session is disconnected first
    /// (single-session).
    Connect(ConnectRequest),
    /// Answer the most recent `HostKeyPrompt`; ignored when no prompt is open.
    RespondHostKey(HostKeyDecision),
    /// Disconnect the active session, cancel an attempt in progress, or stop
    /// automatic reconnect.
    Disconnect,
    /// Skip the pending reconnect backoff and attempt immediately.
    RetryNow,
    /// Probe the active session after a system resume (or test hook); a
    /// failed/timed-out probe forces a reconnect.
    ProbeAfterWake,
    /// Open an extra SFTP channel on the active authenticated connection for
    /// file transfers (does not reconnect or affect the browsing session).
    OpenTransferSftp {
        timeout: Duration,
        reply: oneshot::Sender<Result<Arc<RawSftpSession>, TransferChannelError>>,
    },
    /// Open a one-shot remote `exec` command on the active authenticated
    /// connection and stream its stdout.
    OpenExec {
        command: String,
        timeout: Duration,
        reply: oneshot::Sender<Result<ExecStream, ExecError>>,
    },
    /// Open a remote console window on the active authenticated connection:
    /// a new PTY session channel in `path` bridged to the system console.
    OpenConsole {
        /// Request from the path bar.
        request: ConsoleRequest,
        /// Keeps the tab's console count raised from submission until the
        /// command is dropped or the console task ends.
        guard: ConsoleActivityGuard,
    },
}

/// The live SFTP session of the connected profile.
///
/// Extension point for M2 (remote browsing): use [`SshService::active_sftp`]
/// to obtain the `Arc<SftpSession>` (plus the home directory and identity) and
/// run `read_dir` / `metadata` / ... on it. The engine clears this slot when
/// the session ends; a clone obtained earlier fails with "session closed".
#[derive(Clone)]
pub struct ActiveSftp {
    /// Profile that owns the session.
    pub profile_id: ProfileId,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User name.
    pub username: String,
    /// Home directory (`realpath(".")`) the remote view opens at.
    pub home_dir: String,
    /// The live russh-sftp session.
    pub sftp: Arc<SftpSession>,
}

impl fmt::Debug for ActiveSftp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveSftp")
            .field("profile_id", &self.profile_id)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("home_dir", &self.home_dir)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

/// Static configuration of an [`SshService`] (all paths are injected).
#[derive(Clone)]
pub struct SshServiceConfig {
    /// Application-managed `known_hosts` file (never `~/.ssh/known_hosts`).
    pub known_hosts_path: PathBuf,
    /// Application log path for security events; `None` disables logging.
    pub log_path: Option<PathBuf>,
    /// Shared application logger (with the console buffer); takes precedence
    /// over `log_path` when set.
    pub log: Option<AppLog>,
    /// Timestamp source for log lines (injectable for tests).
    pub clock: Arc<dyn Clock>,
    /// Credential store used by [`ConnectCredential::Saved`].
    pub credentials: Option<Arc<dyn CredentialStore>>,
    /// Bound for DNS + TCP connect, and for each non-prompt stretch of the
    /// SSH handshake.
    pub connect_timeout: Duration,
    /// Bound for the authentication exchange.
    pub auth_timeout: Duration,
    /// Bound for opening the SFTP subsystem and `realpath(".")`.
    pub sftp_timeout: Duration,
    /// `russh::client::Config::keepalive_interval` (10 s).
    pub keepalive_interval: Option<Duration>,
    /// `russh::client::Config::keepalive_max` (2).
    pub keepalive_max: usize,
    /// `russh::client::Config::inactivity_timeout` (`None`).
    pub inactivity_timeout: Option<Duration>,
    /// Automatically reconnect after an unexpected session drop.
    pub auto_reconnect: bool,
    /// Backoff delays after failed reconnect attempts (indexed by
    /// `failures - 1`, clamped to the last value). Ignored when
    /// `auto_reconnect` is false.
    pub reconnect_backoff: Vec<Duration>,
}

impl SshServiceConfig {
    /// Configuration with the default SSH settings (15 s timeouts, keepalive 10 s × 2,
    /// no inactivity timeout, no credential store yet).
    pub fn new(known_hosts_path: impl Into<PathBuf>, log_path: Option<PathBuf>) -> Self {
        Self {
            known_hosts_path: known_hosts_path.into(),
            log_path,
            log: None,
            clock: system_clock(),
            credentials: None,
            connect_timeout: Duration::from_secs(15),
            auth_timeout: Duration::from_secs(15),
            sftp_timeout: Duration::from_secs(15),
            keepalive_interval: Some(Duration::from_secs(10)),
            keepalive_max: 2,
            inactivity_timeout: None,
            auto_reconnect: true,
            reconnect_backoff: vec![
                Duration::from_millis(500),
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(5),
                Duration::from_secs(10),
            ],
        }
    }

    /// Enables or disables automatic reconnect (tests / automation).
    pub fn with_auto_reconnect(mut self, enabled: bool) -> Self {
        self.auto_reconnect = enabled;
        self
    }

    /// Replaces the reconnect backoff delays (tests use short delays).
    pub fn with_reconnect_backoff(mut self, backoff: Vec<Duration>) -> Self {
        self.reconnect_backoff = backoff;
        self
    }

    /// Production defaults: `%APPDATA%\RemoteFileManager\known_hosts` and
    /// `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`.
    pub fn with_default_paths() -> Result<Self, crate::config::PathError> {
        let known_hosts = default_known_hosts_path()?;
        let log = default_log_path()?;
        Ok(Self::new(known_hosts, Some(log)))
    }

    /// Attaches the credential store used for `ConnectCredential::Saved`.
    pub fn with_credentials(mut self, credentials: Arc<dyn CredentialStore>) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Uses a shared logger (file + console buffer).
    pub fn with_log(mut self, log: AppLog) -> Self {
        self.log = Some(log);
        self
    }

    /// Sets the timestamp source for log lines.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Overrides the three timeouts (mainly for tests).
    pub fn with_timeouts(mut self, connect: Duration, auth: Duration, sftp: Duration) -> Self {
        self.connect_timeout = connect;
        self.auth_timeout = auth;
        self.sftp_timeout = sftp;
        self
    }
}

/// Error creating an [`SshService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshServiceError {
    /// The background tokio runtime could not be started.
    Runtime(String),
}

impl SshServiceError {
    /// Simplified Chinese message.
    pub fn user_message(&self) -> String {
        match self {
            SshServiceError::Runtime(detail) => {
                format!("无法启动 SSH 后台运行时：{detail}")
            }
        }
    }
}

impl fmt::Display for SshServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for SshServiceError {}

// ---------------------------------------------------------------------------
// SshService handle
// ---------------------------------------------------------------------------

/// Handle to the shared `rfm-ssh` runtime for sibling services that run work
/// on the same single background thread (M2: `sftp/` directory and file
/// operations on the control connection).
pub(crate) fn runtime_handle() -> Result<tokio::runtime::Handle, SshServiceError> {
    ssh_runtime().map(|runtime| runtime.handle().clone())
}

/// Shared process-wide tokio runtime for SSH work (a single dedicated
/// background thread, never the UI thread).
fn ssh_runtime() -> Result<&'static tokio::runtime::Runtime, SshServiceError> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("rfm-ssh")
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| SshServiceError::Runtime(error.clone()))
}

/// Handle to a background SSH engine (one instance per tab; each owns its
/// own worker task and active session).
///
/// Commands ([`SshService::connect`], [`SshService::respond_host_key`],
/// [`SshService::disconnect`]) are non-blocking sends on an unbounded
/// channel. Events are polled with [`SshService::try_recv_event`] from the UI
/// thread (or awaited with [`SshService::recv_event`] in tests).
pub struct SshService {
    // Field order matters: `command_tx` is dropped first, which makes the
    // worker task clean up the session and exit.
    command_tx: mpsc::UnboundedSender<Command>,
    event_rx: mpsc::UnboundedReceiver<Event>,
    active_sftp: Arc<Mutex<Option<ActiveSftp>>>,
    /// Number of remote console tasks currently running for this tab.
    active_consoles: Arc<AtomicUsize>,
}

impl SshService {
    /// Creates the service: starts (once per process) the dedicated tokio
    /// runtime and the worker task. Does not touch the network.
    pub fn new(config: SshServiceConfig) -> Result<Self, SshServiceError> {
        let runtime = ssh_runtime()?;
        let log = config.log.clone().or_else(|| {
            config
                .log_path
                .clone()
                .map(|path| AppLog::new(path, config.clock.clone()))
        });
        let worker_config = WorkerConfig {
            known_hosts_path: config.known_hosts_path,
            log,
            credentials: config.credentials,
            connect_timeout: config.connect_timeout,
            auth_timeout: config.auth_timeout,
            sftp_timeout: config.sftp_timeout,
            keepalive_interval: config.keepalive_interval,
            keepalive_max: config.keepalive_max,
            inactivity_timeout: config.inactivity_timeout,
            auto_reconnect: config.auto_reconnect,
            reconnect_backoff: config.reconnect_backoff,
        };
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let active_sftp = Arc::new(Mutex::new(None));
        let active_consoles = Arc::new(AtomicUsize::new(0));
        runtime.spawn(run_worker(
            command_rx,
            event_tx,
            worker_config,
            active_sftp.clone(),
        ));
        Ok(Self {
            command_tx,
            event_rx,
            active_sftp,
            active_consoles,
        })
    }

    /// Sends a raw command; returns `false` when the worker has exited.
    pub fn send(&self, command: Command) -> bool {
        self.command_tx.send(command).is_ok()
    }

    /// Starts a connection attempt (non-blocking).
    pub fn connect(&self, request: ConnectRequest) -> bool {
        self.send(Command::Connect(request))
    }

    /// Answers the open host key prompt (non-blocking); ignored if none is
    /// pending.
    pub fn respond_host_key(&self, decision: HostKeyDecision) -> bool {
        self.send(Command::RespondHostKey(decision))
    }

    /// Disconnects the active session, cancels an attempt in progress or
    /// stops automatic reconnect.
    pub fn disconnect(&self) -> bool {
        self.send(Command::Disconnect)
    }

    /// Queued, opening or live consoles. A disconnected notice has no live session.
    pub fn active_console_count(&self) -> usize {
        self.active_consoles.load(Ordering::SeqCst)
    }

    /// Skips the remaining reconnect backoff wait (ignored unless waiting).
    pub fn retry_now(&self) -> bool {
        self.send(Command::RetryNow)
    }

    /// Probes the active session after a system resume (also a test hook).
    pub fn probe_after_wake(&self) -> bool {
        self.send(Command::ProbeAfterWake)
    }

    /// Requests an extra SFTP channel on the active connection. The reply
    /// resolves to a `RawSftpSession` owned by the transfer service.
    pub fn open_transfer_sftp(
        &self,
        timeout: Duration,
    ) -> Option<oneshot::Receiver<Result<Arc<RawSftpSession>, TransferChannelError>>> {
        let (reply, receiver) = oneshot::channel();
        if self.send(Command::OpenTransferSftp { timeout, reply }) {
            Some(receiver)
        } else {
            None
        }
    }

    /// Opens a remote console window on the active connection (non-blocking;
    /// failures arrive as `Event::ConsoleFailed`).
    pub fn open_console(&self, request: ConsoleRequest) -> bool {
        let guard = ConsoleActivityGuard::acquire(&self.active_consoles);
        self.send(Command::OpenConsole { request, guard })
    }

    /// Requests a one-shot remote `exec` command on the active connection.
    pub fn open_exec(
        &self,
        command: String,
        timeout: Duration,
    ) -> Option<oneshot::Receiver<Result<ExecStream, ExecError>>> {
        self.exec_handle().open_exec(command, timeout)
    }

    /// Returns a cloneable handle for issuing `exec` requests from other
    /// background workers (e.g. the SFTP search engine).
    pub fn exec_handle(&self) -> SshExecHandle {
        SshExecHandle {
            command_tx: self.command_tx.clone(),
        }
    }

    /// Pops the next event without blocking (UI timer polling). Returns `None`
    /// when no event is queued.
    pub fn try_recv_event(&mut self) -> Option<Event> {
        self.event_rx.try_recv().ok()
    }

    /// Awaits the next event (tests / async consumers). Returns `None` when
    /// the service is gone.
    pub async fn recv_event(&mut self) -> Option<Event> {
        self.event_rx.recv().await
    }

    /// The live SFTP session, or `None` when not connected (M2 extension
    /// point). Cleared as soon as the session starts closing.
    pub fn active_sftp(&self) -> Option<ActiveSftp> {
        self.active_sftp
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct WorkerConfig {
    known_hosts_path: PathBuf,
    log: Option<AppLog>,
    credentials: Option<Arc<dyn CredentialStore>>,
    connect_timeout: Duration,
    auth_timeout: Duration,
    sftp_timeout: Duration,
    keepalive_interval: Option<Duration>,
    keepalive_max: usize,
    inactivity_timeout: Option<Duration>,
    auto_reconnect: bool,
    reconnect_backoff: Vec<Duration>,
}

#[derive(Clone)]
struct ConnectContext {
    profile_id: ProfileId,
    host: String,
    port: u16,
}

struct ConnectingAttempt {
    task: JoinHandle<Result<ConnectedParts, ConnectError>>,
    gate: Arc<HostKeyGate>,
    ctx: ConnectContext,
    /// `true` for an automatic reconnect attempt.
    is_reconnect: bool,
    /// 1-based reconnect attempt number (0 for a manual connect).
    attempt_no: u32,
}

struct ConnectedParts {
    handle: Handle<HostKeyHandler>,
    events: Arc<SessionEvents>,
    sftp: Arc<SftpSession>,
    info: ConnectedInfo,
}

struct ActiveSession {
    /// All terminals belong to this connection, never to a later reconnect.
    console_signal: watch::Sender<ConsoleSignal>,
    handle: Arc<Handle<HostKeyHandler>>,
    events: Arc<SessionEvents>,
    sftp: Arc<SftpSession>,
    info: ConnectedInfo,
}

/// In-flight automatic reconnect cycle owned by the worker.
struct ReconnectPlan {
    request: ConnectRequest,
    /// Number of the current/next reconnect attempt (1-based).
    attempt: u32,
    /// Failed reconnect attempts so far.
    failures: u32,
    last_disconnect: Option<DisconnectReason>,
    last_error: Option<ConnectError>,
    next_retry_at: Option<Instant>,
}

impl ReconnectPlan {
    fn new(request: ConnectRequest, reason: DisconnectReason) -> Self {
        Self {
            request,
            attempt: 1,
            failures: 0,
            last_disconnect: Some(reason),
            last_error: None,
            next_retry_at: None,
        }
    }

    fn snapshot(&self, phase: ReconnectPhase) -> ReconnectSnapshot {
        ReconnectSnapshot {
            profile_id: self.request.profile_id.clone(),
            host: self.request.host.clone(),
            port: self.request.port,
            attempt: self.attempt,
            failures: self.failures,
            phase,
            last_error: self.last_error.clone(),
            last_disconnect: self.last_disconnect.clone(),
        }
    }
}

/// Delay before the next reconnect attempt after `failures` failed attempts.
/// Index 0 (0.5 s) follows the first failure, index 1 (1 s) the second, etc.;
/// beyond the configured list the last delay (10 s in production) repeats.
pub(crate) fn reconnect_delay(backoff: &[Duration], failures: u32) -> Duration {
    if backoff.is_empty() {
        return Duration::from_secs(10);
    }
    let index = (failures.saturating_sub(1) as usize).min(backoff.len() - 1);
    backoff[index]
}

enum Wake {
    Command(Option<Command>),
    AttemptDone(Result<Result<ConnectedParts, ConnectError>, tokio::task::JoinError>),
    SessionEnded(DisconnectReason),
    ReconnectTimer,
    ProbeDone(bool),
    PowerResume(bool),
}

/// Records a raw SSH event for both `app.log` and the in-app log console.
pub(super) fn record_line(log: &Option<AppLog>, level: LogLevel, category: &str, message: &str) {
    if let Some(log) = log {
        let _ = log.record(level, category, message);
    }
}

/// Decrements a tab's running-console counter when its console task ends.
pub struct ConsoleActivityGuard(Arc<AtomicUsize>);

impl ConsoleActivityGuard {
    /// Counts one console as running until the guard is dropped.
    fn acquire(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(counter))
    }
}

impl Drop for ConsoleActivityGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Starts one reconnect attempt and emits the matching status events/logs.
fn start_reconnect_attempt(
    plan: &mut ReconnectPlan,
    event_tx: &mpsc::UnboundedSender<Event>,
    config: &WorkerConfig,
) -> ConnectingAttempt {
    plan.next_retry_at = None;
    let endpoint = format_endpoint(&plan.request.host, plan.request.port);
    let attempt_no = plan.attempt;
    record_line(
        &config.log,
        LogLevel::Info,
        "connect",
        &raw_event(
            "reconnect_attempt",
            &[("host", &endpoint), ("attempt", &attempt_no.to_string())],
        ),
    );
    let _ = event_tx.send(Event::StateChanged(ConnectionState::Reconnecting));
    let _ = event_tx.send(Event::Reconnect(plan.snapshot(ReconnectPhase::Attempting)));
    let gate = Arc::new(HostKeyGate::new());
    let ctx = ConnectContext {
        profile_id: plan.request.profile_id.clone(),
        host: plan.request.host.clone(),
        port: plan.request.port,
    };
    let task = tokio::spawn(connect_task(
        plan.request.clone(),
        gate.clone(),
        event_tx.clone(),
        config.clone(),
        false,
    ));
    ConnectingAttempt {
        task,
        gate,
        ctx,
        is_reconnect: true,
        attempt_no,
    }
}

/// Handles the end of an active session: enters automatic reconnect for
/// unexpected drops, or reports the old `Disconnected` sequence otherwise.
#[allow(clippy::too_many_arguments)]
fn finish_active_session(
    session: ActiveSession,
    reason: DisconnectReason,
    event_tx: &mpsc::UnboundedSender<Event>,
    config: &WorkerConfig,
    reconnect: &mut Option<ReconnectPlan>,
    connecting: &mut Option<ConnectingAttempt>,
    session_request: &mut Option<ConnectRequest>,
) {
    session.console_signal.send_replace(ConsoleSignal::Lost);
    let info = session.info;
    let level = match &reason {
        DisconnectReason::UserRequested | DisconnectReason::ReplacedByNewConnection => {
            LogLevel::Info
        }
        DisconnectReason::KeepaliveTimeout
        | DisconnectReason::Remote { .. }
        | DisconnectReason::Transport(_) => LogLevel::Warn,
    };
    record_line(
        &config.log,
        level,
        "connect",
        &raw_event(
            "disconnected",
            &[
                ("host", &format_endpoint(&info.host, info.port)),
                ("reason", reason.kind()),
            ],
        ),
    );
    drop(session.sftp);
    drop(session.handle);

    if config.auto_reconnect
        && reason.is_unexpected()
        && let Some(request) = session_request.clone()
    {
        record_line(
            &config.log,
            LogLevel::Info,
            "connect",
            &raw_event(
                "reconnect_started",
                &[
                    ("host", &format_endpoint(&request.host, request.port)),
                    ("reason", reason.kind()),
                ],
            ),
        );
        let mut plan = ReconnectPlan::new(request, reason);
        let attempt = start_reconnect_attempt(&mut plan, event_tx, config);
        *reconnect = Some(plan);
        *connecting = Some(attempt);
        return;
    }

    *session_request = None;
    let _ = event_tx.send(Event::Disconnected(DisconnectedInfo {
        profile_id: info.profile_id,
        host: info.host,
        port: info.port,
        reason,
    }));
    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
}

/// Applies a failed reconnect attempt: schedules the next backoff wait for
/// transient failures, or terminates the reconnect cycle for terminal errors.
#[allow(clippy::too_many_arguments)]
fn handle_reconnect_failure(
    error: ConnectError,
    attempt_no: u32,
    ctx: &ConnectContext,
    event_tx: &mpsc::UnboundedSender<Event>,
    config: &WorkerConfig,
    reconnect: &mut Option<ReconnectPlan>,
    session_request: &mut Option<ConnectRequest>,
) {
    let endpoint = format_endpoint(&ctx.host, ctx.port);
    record_line(
        &config.log,
        LogLevel::Warn,
        "connect",
        &raw_event(
            "reconnect_failed",
            &[
                ("host", &endpoint),
                ("attempt", &attempt_no.to_string()),
                ("stage", error.stage().name()),
                ("kind", error.kind()),
            ],
        ),
    );
    let Some(plan) = reconnect.as_mut() else {
        return;
    };
    plan.failures += 1;
    plan.last_error = Some(error.clone());
    if error.is_reconnect_retryable() {
        let failures = plan.failures;
        let delay = reconnect_delay(&config.reconnect_backoff, failures);
        let next = Instant::now() + delay;
        plan.attempt = failures + 1;
        plan.next_retry_at = Some(next);
        record_line(
            &config.log,
            LogLevel::Info,
            "connect",
            &raw_event(
                "reconnect_wait",
                &[
                    ("host", &endpoint),
                    ("attempt", &plan.attempt.to_string()),
                    ("failures", &failures.to_string()),
                    ("delay_ms", &(delay.as_millis() as u64).to_string()),
                ],
            ),
        );
        let _ = event_tx.send(Event::Reconnect(plan.snapshot(ReconnectPhase::Waiting {
            next_retry_at: next,
        })));
        return;
    }

    let _ = reconnect.take();
    *session_request = None;
    record_line(
        &config.log,
        LogLevel::Warn,
        "connect",
        &raw_event(
            "reconnect_stopped",
            &[
                ("host", &endpoint),
                ("reason", "terminal_error"),
                ("kind", error.kind()),
            ],
        ),
    );
    let _ = event_tx.send(Event::ConnectFailed(ConnectFailure::new(ctx, error)));
    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
}

async fn run_worker(
    mut command_rx: mpsc::UnboundedReceiver<Command>,
    event_tx: mpsc::UnboundedSender<Event>,
    config: WorkerConfig,
    active_sftp: Arc<Mutex<Option<ActiveSftp>>>,
) {
    let mut active: Option<ActiveSession> = None;
    let mut connecting: Option<ConnectingAttempt> = None;
    let mut reconnect: Option<ReconnectPlan> = None;
    let mut session_request: Option<ConnectRequest> = None;
    let mut probe: Option<JoinHandle<bool>> = None;
    let mut power_wake = super::power::subscribe();

    loop {
        let wake = if let Some(session) = active.as_ref() {
            tokio::select! {
                command = command_rx.recv() => Wake::Command(command),
                reason = wait_session_end(&session.handle, &session.events) => Wake::SessionEnded(reason),
                result = async {
                    match probe.as_mut() {
                        Some(handle) => handle.await.unwrap_or(false),
                        None => std::future::pending::<bool>().await,
                    }
                } => Wake::ProbeDone(result),
                changed = power_wake.changed() => Wake::PowerResume(changed.is_ok()),
            }
        } else if let Some(attempt) = connecting.as_mut() {
            tokio::select! {
                command = command_rx.recv() => Wake::Command(command),
                result = &mut attempt.task => Wake::AttemptDone(result),
            }
        } else if let Some(next) = reconnect.as_ref().and_then(|plan| plan.next_retry_at) {
            let timer = tokio::time::sleep_until(tokio::time::Instant::from_std(next));
            tokio::select! {
                command = command_rx.recv() => Wake::Command(command),
                _ = timer => Wake::ReconnectTimer,
            }
        } else {
            match command_rx.recv().await {
                Some(command) => Wake::Command(Some(command)),
                None => Wake::Command(None),
            }
        };

        match wake {
            Wake::Command(None) => {
                // SshService was dropped: close everything and exit.

                if let Some(handle) = probe.take() {
                    handle.abort();
                }
                if let Some(attempt) = connecting.take() {
                    attempt.gate.close();
                    attempt.task.abort();
                    let _ = attempt.task.await;
                }
                if let Some(session) = active.take() {
                    *lock(&active_sftp) = None;
                    close_session(session).await;
                }
                break;
            }
            Wake::Command(Some(Command::Connect(request))) => {
                // A manual connect cancels any pending reconnect/attempt.
                if let Some(attempt) = connecting.take() {
                    attempt.gate.close();
                    attempt.task.abort();
                    let _ = attempt.task.await;
                }
                if let Some(plan) = reconnect.take() {
                    record_line(
                        &config.log,
                        LogLevel::Info,
                        "connect",
                        &raw_event(
                            "reconnect_stopped",
                            &[
                                (
                                    "host",
                                    &format_endpoint(&plan.request.host, plan.request.port),
                                ),
                                ("reason", "replaced_by_new_connect"),
                            ],
                        ),
                    );
                }
                // US-107 AC1: at most one session at a time.
                if let Some(session) = active.take() {
                    if let Some(handle) = probe.take() {
                        handle.abort();
                    }
                    *lock(&active_sftp) = None;
                    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnecting));
                    let info = session.info.clone();
                    close_session(session).await;
                    record_line(
                        &config.log,
                        LogLevel::Info,
                        "connect",
                        &raw_event(
                            "disconnected",
                            &[
                                ("host", &format_endpoint(&info.host, info.port)),
                                ("reason", DisconnectReason::ReplacedByNewConnection.kind()),
                            ],
                        ),
                    );
                    let _ = event_tx.send(Event::Disconnected(DisconnectedInfo {
                        profile_id: info.profile_id,
                        host: info.host,
                        port: info.port,
                        reason: DisconnectReason::ReplacedByNewConnection,
                    }));
                }
                session_request = Some(request.clone());
                record_line(
                    &config.log,
                    LogLevel::Info,
                    "connect",
                    &raw_event(
                        "connecting",
                        &[("host", &format_endpoint(&request.host, request.port))],
                    ),
                );
                let _ = event_tx.send(Event::StateChanged(ConnectionState::Connecting));
                let gate = Arc::new(HostKeyGate::new());
                let ctx = ConnectContext {
                    profile_id: request.profile_id.clone(),
                    host: request.host.clone(),
                    port: request.port,
                };
                let task = tokio::spawn(connect_task(
                    request,
                    gate.clone(),
                    event_tx.clone(),
                    config.clone(),
                    true,
                ));
                connecting = Some(ConnectingAttempt {
                    task,
                    gate,
                    ctx,
                    is_reconnect: false,
                    attempt_no: 0,
                });
            }
            Wake::Command(Some(Command::RespondHostKey(decision))) => {
                if let Some(attempt) = connecting.as_ref() {
                    // Ignored when no prompt is open (e.g. a stale dialog).
                    let _ = attempt.gate.respond(decision);
                }
            }
            Wake::Command(Some(Command::OpenTransferSftp { timeout, reply })) => {
                if let Some(session) = active.as_ref() {
                    let result = open_raw_sftp(&session.handle, timeout).await;
                    match &result {
                        Ok(_) => record_line(
                            &config.log,
                            LogLevel::Info,
                            "transfer",
                            &raw_event("transfer_channel_opened", &[]),
                        ),
                        Err(error) => record_line(
                            &config.log,
                            LogLevel::Warn,
                            "transfer",
                            &raw_event("transfer_channel_failed", &[("kind", error.kind())]),
                        ),
                    }
                    let _ = reply.send(result);
                } else {
                    let _ = reply.send(Err(TransferChannelError::NotConnected));
                }
            }
            Wake::Command(Some(Command::OpenExec {
                command,
                timeout,
                reply,
            })) => {
                if let Some(session) = active.as_ref() {
                    record_line(
                        &config.log,
                        LogLevel::Info,
                        "exec",
                        &raw_event("exec_command", &[("command", &command)]),
                    );
                    let handle = Arc::clone(&session.handle);
                    let log = config.log.clone();
                    tokio::spawn(async move {
                        let result = open_exec_stream(&handle, command, timeout).await;
                        if let Err(error) = &result {
                            record_line(
                                &log,
                                LogLevel::Warn,
                                "exec",
                                &raw_event("exec_failed", &[("kind", error.kind())]),
                            );
                        }
                        let _ = reply.send(result);
                    });
                } else {
                    let _ = reply.send(Err(ExecError::NotConnected));
                }
            }
            Wake::Command(Some(Command::OpenConsole { request, guard })) => {
                if let Some(session) = active.as_ref() {
                    let signal_rx = session.console_signal.subscribe();
                    let handle = Arc::clone(&session.handle);
                    let info = session.info.clone();
                    let log = config.log.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        let _guard = guard;
                        console::run_console_task(handle, request, info, log, signal_rx, tx).await;
                    });
                } else {
                    drop(guard);
                    let _ = event_tx.send(Event::ConsoleFailed(ConsoleFailure {
                        title: request.title,
                        error: ConsoleOpenError::NotConnected,
                    }));
                }
            }
            Wake::Command(Some(Command::RetryNow)) | Wake::ReconnectTimer => {
                // Skip the remaining backoff wait for an active reconnect
                // cycle (the timer arm is just the backoff expiry).
                if connecting.is_none()
                    && let Some(plan) = reconnect.as_mut()
                {
                    plan.attempt = plan.failures + 1;
                    let attempt = start_reconnect_attempt(plan, &event_tx, &config);
                    connecting = Some(attempt);
                }
            }
            Wake::Command(Some(Command::ProbeAfterWake)) => {
                if let Some(session) = active.as_ref()
                    && probe.is_none()
                {
                    let sftp = session.sftp.clone();
                    let handle = tokio::spawn(async move {
                        matches!(
                            tokio::time::timeout(Duration::from_secs(3), sftp.canonicalize("."),)
                                .await,
                            Ok(Ok(_))
                        )
                    });
                    probe = Some(handle);
                }
            }
            Wake::Command(Some(Command::Disconnect)) => {
                if reconnect.is_some() {
                    // Explicit user disconnect during reconnect: stop waiting
                    // and report the session as cleanly closed.
                    if let Some(attempt) = connecting.take() {
                        attempt.gate.close();
                        attempt.task.abort();
                        let _ = attempt.task.await;
                    }
                    let plan = reconnect.take();
                    session_request = None;
                    if let Some(plan) = plan {
                        let endpoint = format_endpoint(&plan.request.host, plan.request.port);
                        record_line(
                            &config.log,
                            LogLevel::Info,
                            "connect",
                            &raw_event(
                                "reconnect_stopped",
                                &[("host", &endpoint), ("reason", "user_disconnect")],
                            ),
                        );
                        record_line(
                            &config.log,
                            LogLevel::Info,
                            "connect",
                            &raw_event(
                                "disconnected",
                                &[
                                    ("host", &endpoint),
                                    ("reason", DisconnectReason::UserRequested.kind()),
                                ],
                            ),
                        );
                        let _ = event_tx.send(Event::Disconnected(DisconnectedInfo {
                            profile_id: plan.request.profile_id.clone(),
                            host: plan.request.host.clone(),
                            port: plan.request.port,
                            reason: DisconnectReason::UserRequested,
                        }));
                        let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
                    }
                } else if let Some(attempt) = connecting.take() {
                    attempt.gate.close();
                    attempt.task.abort();
                    let _ = attempt.task.await;
                    session_request = None;
                    let _ = event_tx.send(Event::ConnectFailed(ConnectFailure::new(
                        &attempt.ctx,
                        ConnectError::Cancelled,
                    )));
                    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
                } else if let Some(session) = active.take() {
                    if let Some(handle) = probe.take() {
                        handle.abort();
                    }
                    *lock(&active_sftp) = None;
                    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnecting));
                    let info = session.info.clone();
                    close_session(session).await;
                    session_request = None;
                    record_line(
                        &config.log,
                        LogLevel::Info,
                        "connect",
                        &raw_event(
                            "disconnected",
                            &[
                                ("host", &format_endpoint(&info.host, info.port)),
                                ("reason", DisconnectReason::UserRequested.kind()),
                            ],
                        ),
                    );
                    let _ = event_tx.send(Event::Disconnected(DisconnectedInfo {
                        profile_id: info.profile_id,
                        host: info.host,
                        port: info.port,
                        reason: DisconnectReason::UserRequested,
                    }));
                    let _ = event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
                }
                // Already idle: nothing to do.
            }
            Wake::AttemptDone(result) => {
                let Some(attempt) = connecting.take() else {
                    continue;
                };
                attempt.gate.close();
                match result {
                    Ok(Ok(parts)) => {
                        if attempt.is_reconnect
                            && let Some(plan) = reconnect.take()
                        {
                            record_line(
                                &config.log,
                                LogLevel::Info,
                                "connect",
                                &raw_event(
                                    "reconnected",
                                    &[
                                        (
                                            "host",
                                            &format_endpoint(&plan.request.host, plan.request.port),
                                        ),
                                        ("attempt", &attempt.attempt_no.to_string()),
                                        ("failures", &plan.failures.to_string()),
                                    ],
                                ),
                            );
                        }
                        let info = parts.info.clone();
                        *lock(&active_sftp) = Some(ActiveSftp {
                            profile_id: info.profile_id.clone(),
                            host: info.host.clone(),
                            port: info.port,
                            username: info.username.clone(),
                            home_dir: info.home_dir.clone(),
                            sftp: parts.sftp.clone(),
                        });
                        record_line(
                            &config.log,
                            LogLevel::Info,
                            "connect",
                            &raw_event(
                                "connected",
                                &[("host", &format_endpoint(&info.host, info.port))],
                            ),
                        );
                        let _ = event_tx.send(Event::Connected(info));
                        let _ = event_tx.send(Event::StateChanged(ConnectionState::Connected));
                        active = Some(ActiveSession {
                            console_signal: watch::Sender::new(ConsoleSignal::Running),
                            handle: Arc::new(parts.handle),
                            events: parts.events,
                            sftp: parts.sftp,
                            info: parts.info,
                        });
                        probe = None;
                    }
                    Ok(Err(error)) => {
                        if attempt.is_reconnect && reconnect.is_some() {
                            handle_reconnect_failure(
                                error,
                                attempt.attempt_no,
                                &attempt.ctx,
                                &event_tx,
                                &config,
                                &mut reconnect,
                                &mut session_request,
                            );
                        } else {
                            record_line(
                                &config.log,
                                LogLevel::Error,
                                "connect",
                                &raw_event(
                                    "failed",
                                    &[
                                        (
                                            "host",
                                            &format_endpoint(&attempt.ctx.host, attempt.ctx.port),
                                        ),
                                        ("stage", error.stage().name()),
                                        ("kind", error.kind()),
                                    ],
                                ),
                            );
                            session_request = None;
                            let _ = event_tx.send(Event::ConnectFailed(ConnectFailure::new(
                                &attempt.ctx,
                                error,
                            )));
                            let _ =
                                event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
                        }
                    }
                    Err(join_error) => {
                        let error =
                            ConnectError::Transport(format!("连接任务异常结束：{join_error}"));
                        if attempt.is_reconnect && reconnect.is_some() {
                            handle_reconnect_failure(
                                error,
                                attempt.attempt_no,
                                &attempt.ctx,
                                &event_tx,
                                &config,
                                &mut reconnect,
                                &mut session_request,
                            );
                        } else {
                            // The connect task panicked or was cancelled unexpectedly.
                            record_line(
                                &config.log,
                                LogLevel::Error,
                                "connect",
                                &raw_event(
                                    "failed",
                                    &[
                                        (
                                            "host",
                                            &format_endpoint(&attempt.ctx.host, attempt.ctx.port),
                                        ),
                                        ("stage", "connecting"),
                                        ("kind", "task_join_error"),
                                    ],
                                ),
                            );
                            session_request = None;
                            let _ = event_tx.send(Event::ConnectFailed(ConnectFailure::new(
                                &attempt.ctx,
                                error,
                            )));
                            let _ =
                                event_tx.send(Event::StateChanged(ConnectionState::Disconnected));
                        }
                    }
                }
            }
            Wake::SessionEnded(reason) => {
                let Some(session) = active.take() else {
                    continue;
                };

                if let Some(handle) = probe.take() {
                    handle.abort();
                }
                *lock(&active_sftp) = None;
                finish_active_session(
                    session,
                    reason,
                    &event_tx,
                    &config,
                    &mut reconnect,
                    &mut connecting,
                    &mut session_request,
                );
            }
            Wake::PowerResume(ok) => {
                power_wake.borrow_and_update();
                if ok
                    && let Some(session) = active.as_ref()
                    && probe.is_none()
                {
                    let sftp = session.sftp.clone();
                    let handle = tokio::spawn(async move {
                        matches!(
                            tokio::time::timeout(Duration::from_secs(3), sftp.canonicalize("."),)
                                .await,
                            Ok(Ok(_))
                        )
                    });
                    probe = Some(handle);
                }
            }
            Wake::ProbeDone(ok) => {
                probe = None;
                record_line(
                    &config.log,
                    if ok { LogLevel::Info } else { LogLevel::Warn },
                    "connect",
                    &raw_event(
                        "wake_probe",
                        &[("result", if ok { "ok" } else { "failed" })],
                    ),
                );
                if !ok && let Some(session) = active.take() {
                    *lock(&active_sftp) = None;
                    finish_active_session(
                        session,
                        DisconnectReason::Transport("系统唤醒后连接已失效".to_string()),
                        &event_tx,
                        &config,
                        &mut reconnect,
                        &mut connecting,
                        &mut session_request,
                    );
                }
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Cleanly closes an SFTP session and SSH connection (bounded by short
/// timeouts so the worker can never hang on a dead peer).
async fn close_session(session: ActiveSession) {
    session.console_signal.send_replace(ConsoleSignal::Cancel);
    let ActiveSession { handle, sftp, .. } = session;
    let _ = tokio::time::timeout(Duration::from_secs(1), sftp.close()).await;
    drop(sftp);
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        handle.disconnect(Disconnect::ByApplication, "", "en"),
    )
    .await;
    drop(handle);
}

// ---------------------------------------------------------------------------
// Connect task
// ---------------------------------------------------------------------------

async fn connect_task(
    request: ConnectRequest,
    gate: Arc<HostKeyGate>,
    event_tx: mpsc::UnboundedSender<Event>,
    config: WorkerConfig,
    announce_authenticating: bool,
) -> Result<ConnectedParts, ConnectError> {
    connect_inner(request, gate, event_tx, config, announce_authenticating).await
}

enum PreparedAuth {
    Password(String),
    // Boxed/Arc'd because a `PrivateKey` is much larger than a password.
    PrivateKey(Arc<PrivateKey>),
}

async fn connect_inner(
    request: ConnectRequest,
    gate: Arc<HostKeyGate>,
    event_tx: mpsc::UnboundedSender<Event>,
    config: WorkerConfig,
    announce_authenticating: bool,
) -> Result<ConnectedParts, ConnectError> {
    let ConnectRequest {
        profile_id,
        host,
        port,
        username,
        auth,
        credential,
    } = request;

    // 1. Credentials + private key loading (blocking work on a blocking thread).
    let prepared = prepare_credential(&config, &profile_id, &auth, credential).await?;

    // 2. DNS resolution.
    let addrs = match tokio::time::timeout(
        config.connect_timeout,
        lookup_host((host.as_str(), port)),
    )
    .await
    {
        Err(_) => return Err(ConnectError::ConnectionTimedOut),
        Ok(Err(_)) => return Err(ConnectError::DnsResolutionFailed),
        Ok(Ok(iter)) => {
            let addrs: Vec<_> = iter.collect();
            if addrs.is_empty() {
                return Err(ConnectError::DnsResolutionFailed);
            }
            addrs
        }
    };

    // 3. TCP connect (all resolved addresses, bounded by the connect timeout).
    let socket =
        match tokio::time::timeout(config.connect_timeout, TcpStream::connect(&addrs[..])).await {
            Err(_) => return Err(ConnectError::ConnectionTimedOut),
            Ok(Err(error)) => return Err(map_io_error(&error)),
            Ok(Ok(socket)) => socket,
        };
    let _ = socket.set_nodelay(true);

    // 4. SSH handshake with host key verification (US-104 / US-105).
    let events = Arc::new(SessionEvents::new());
    let shared = Arc::new(ConnectShared::default());
    let handler = HostKeyHandler {
        profile_id: profile_id.clone(),
        host: host.clone(),
        port,
        known_hosts_path: config.known_hosts_path.clone(),
        gate: gate.clone(),
        event_tx: event_tx.clone(),
        log: config.log.clone(),
        shared: shared.clone(),
        events: events.clone(),
    };
    let mut russh_config = client::Config::default();
    russh_config.keepalive_interval = config.keepalive_interval;
    russh_config.keepalive_max = config.keepalive_max;
    russh_config.inactivity_timeout = config.inactivity_timeout;
    russh_config.nodelay = true;
    let russh_config = Arc::new(russh_config);

    let handshake = client::connect_stream(russh_config, socket, handler);
    tokio::pin!(handshake);
    let mut deadline = tokio::time::Instant::now() + config.connect_timeout;
    let handshake_result = loop {
        tokio::select! {
            result = &mut handshake => break result,
            _ = tokio::time::sleep_until(deadline) => {
                if gate.is_pending() {
                    // The user is reviewing the host key fingerprint: that time
                    // must not count as a connection timeout. Resume the timer
                    // once the prompt is answered.
                    gate.wait_until_idle().await;
                    deadline = tokio::time::Instant::now() + config.connect_timeout;
                } else {
                    return Err(ConnectError::ConnectionTimedOut);
                }
            }
        }
    };
    let mut handle = match handshake_result {
        Ok(handle) => handle,
        Err(error) => {
            if let Some(rejection) = shared.rejection() {
                return Err(rejection.into_connect_error());
            }
            return Err(map_russh_error(&error));
        }
    };

    // 5. Authentication (US-102 / US-103).
    if announce_authenticating {
        let _ = event_tx.send(Event::StateChanged(ConnectionState::Authenticating));
    }
    let auth_future = authenticate(&mut handle, &username, prepared);
    let outcome = match tokio::time::timeout(config.auth_timeout, auth_future).await {
        Err(_) => return Err(ConnectError::ConnectionTimedOut),
        Ok(Err(error)) => return Err(map_russh_error(&error)),
        Ok(Ok(outcome)) => outcome,
    };
    if !outcome.success {
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            handle.disconnect(Disconnect::ByApplication, "", "en"),
        )
        .await;
        return Err(match outcome.method {
            AuthMethodKind::Password => ConnectError::AuthFailedPassword,
            AuthMethodKind::PrivateKey => ConnectError::PublicKeyRejected,
        });
    }

    // 6. SFTP subsystem + home directory.
    let sftp = open_sftp(&handle, config.sftp_timeout)
        .await
        .map_err(ConnectError::SftpUnavailable)?;
    let home_dir = match tokio::time::timeout(config.sftp_timeout, sftp.canonicalize(".")).await {
        Err(_) => return Err(ConnectError::SftpUnavailable("解析主目录超时".to_string())),
        Ok(Err(error)) => {
            return Err(ConnectError::SftpUnavailable(format!(
                "解析主目录失败：{error}"
            )));
        }
        Ok(Ok(path)) => path.to_string(),
    };

    Ok(ConnectedParts {
        handle,
        events,
        sftp: Arc::new(sftp),
        info: ConnectedInfo {
            profile_id,
            host,
            port,
            username,
            home_dir,
        },
    })
}

async fn prepare_credential(
    config: &WorkerConfig,
    profile_id: &ProfileId,
    auth: &ConnectAuth,
    credential: ConnectCredential,
) -> Result<PreparedAuth, ConnectError> {
    match (auth, credential) {
        (ConnectAuth::Password, ConnectCredential::Password(password)) => {
            Ok(PreparedAuth::Password(password))
        }
        (ConnectAuth::Password, ConnectCredential::Saved) => {
            let password = load_saved(config, profile_id, CredentialKind::Password).await?;
            match password {
                Some(password) => Ok(PreparedAuth::Password(password)),
                None => Err(ConnectError::SavedCredentialMissing),
            }
        }
        (ConnectAuth::PrivateKey { key_path }, credential) => {
            let passphrase = match credential {
                ConnectCredential::PrivateKey { passphrase } => passphrase,
                ConnectCredential::Saved => {
                    load_saved(config, profile_id, CredentialKind::Passphrase).await?
                }
                ConnectCredential::Password(_) => return Err(ConnectError::CredentialMissing),
            };
            let path = PathBuf::from(key_path);
            let loaded = tokio::task::spawn_blocking(move || {
                auth::load_private_key(&path, passphrase.as_deref())
            })
            .await
            .map_err(|_| ConnectError::PrivateKeyUnreadable)?;
            loaded
                .map(|key| PreparedAuth::PrivateKey(Arc::new(key)))
                .map_err(map_key_error)
        }
        (ConnectAuth::Password, ConnectCredential::PrivateKey { .. }) => {
            Err(ConnectError::CredentialMissing)
        }
    }
}

/// Loads a saved secret on a blocking thread (the Windows Credential Manager
/// call can block); a missing store is reported as a credential store error.
async fn load_saved(
    config: &WorkerConfig,
    profile_id: &ProfileId,
    kind: CredentialKind,
) -> Result<Option<String>, ConnectError> {
    let Some(store) = config.credentials.clone() else {
        return Err(ConnectError::CredentialStore("未配置凭据存储".to_string()));
    };
    let id = profile_id.clone();
    let result = tokio::task::spawn_blocking(move || store.get(&id, kind)).await;
    match result {
        Ok(Ok(secret)) => Ok(secret),
        Ok(Err(error)) => Err(ConnectError::CredentialStore(
            error.user_message().to_string(),
        )),
        Err(_) => Err(ConnectError::CredentialStore(
            "读取凭据的后台任务失败".to_string(),
        )),
    }
}

struct AuthOutcome {
    method: AuthMethodKind,
    success: bool,
}

async fn authenticate(
    handle: &mut Handle<HostKeyHandler>,
    username: &str,
    prepared: PreparedAuth,
) -> Result<AuthOutcome, russh::Error> {
    match prepared {
        PreparedAuth::Password(password) => {
            let result = handle.authenticate_password(username, password).await?;
            Ok(AuthOutcome {
                method: AuthMethodKind::Password,
                success: result.success(),
            })
        }
        PreparedAuth::PrivateKey(key) => {
            // RSA: ask the server which hash it accepts (server-sig-algs, RFC 8308),
            // following the russh rules validated during spike S-5.
            let chosen_hash: Option<HashAlg> = match key.algorithm() {
                Algorithm::Rsa { .. } => handle.best_supported_rsa_hash().await?.flatten(),
                _ => None,
            };
            let key_with_hash = PrivateKeyWithHashAlg::new(key, chosen_hash);
            let result = handle
                .authenticate_publickey(username, key_with_hash)
                .await?;
            Ok(AuthOutcome {
                method: AuthMethodKind::PrivateKey,
                success: result.success(),
            })
        }
    }
}

async fn open_sftp(
    handle: &Handle<HostKeyHandler>,
    timeout: Duration,
) -> Result<SftpSession, String> {
    let open = async {
        let channel = handle
            .channel_open_session()
            .await
            .map_err(|error| format!("打开 SSH 会话通道失败：{error}"))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| format!("请求 SFTP 子系统失败：{error}"))?;
        SftpSession::new(channel.into_stream())
            .await
            .map_err(|error| format!("SFTP 协议初始化失败：{error}"))
    };
    tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| "打开 SFTP 子系统超时".to_string())?
}

async fn open_exec_stream(
    handle: &Handle<HostKeyHandler>,
    command: String,
    timeout: Duration,
) -> Result<ExecStream, ExecError> {
    let open = async {
        let mut channel = handle
            .channel_open_session()
            .await
            .map_err(|error| ExecError::Transport(format!("打开 SSH 会话通道失败：{error}")))?;
        channel
            .exec(true, command)
            .await
            .map_err(|error| ExecError::Transport(format!("发送 exec 请求失败：{error}")))?;
        let mut early: Vec<u8> = Vec::new();
        loop {
            match channel.wait().await {
                Some(russh::ChannelMsg::Success) => break,
                Some(russh::ChannelMsg::Failure) => {
                    let _ = channel.close().await;
                    return Err(ExecError::Rejected);
                }
                Some(russh::ChannelMsg::Data { data }) => early.extend_from_slice(&data),
                Some(russh::ChannelMsg::ExtendedData { .. }) => {}
                Some(russh::ChannelMsg::Close) | None => {
                    let _ = channel.close().await;
                    return Err(ExecError::Rejected);
                }
                Some(_) => {}
            }
        }
        let (mut read_half, write_half) = channel.split();
        let (tx, rx) = mpsc::channel(64);
        let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let tx = tx;
            let mut exit_status: Option<u32> = None;
            let mut signal = false;
            let mut pending: Option<Vec<u8>> = (!early.is_empty()).then_some(early);
            loop {
                let event = if let Some(data) = pending.take() {
                    ExecEvent::Data(data)
                } else {
                    tokio::select! {
                        biased;
                        _ = &mut cancel_rx => {
                            let _ = write_half.close().await;
                            return;
                        }
                        msg = read_half.wait() => match msg {
                            Some(russh::ChannelMsg::Data { data }) => {
                                ExecEvent::Data(data.to_vec())
                            }
                            Some(russh::ChannelMsg::ExtendedData { .. }) => continue,
                            Some(russh::ChannelMsg::ExitStatus { exit_status: code }) => {
                                exit_status = Some(code);
                                continue;
                            }
                            Some(russh::ChannelMsg::ExitSignal { .. }) => {
                                signal = true;
                                continue;
                            }
                            Some(russh::ChannelMsg::Close) | None => break,
                            Some(_) => continue,
                        }
                    }
                };
                tokio::select! {
                    biased;
                    _ = &mut cancel_rx => {
                        let _ = write_half.close().await;
                        return;
                    }
                    sent = tx.send(event) => {
                        if sent.is_err() {
                            let _ = write_half.close().await;
                            return;
                        }
                    }
                }
            }
            let _ = write_half.close().await;
            let _ = tx
                .send(ExecEvent::Closed {
                    exit_status,
                    signal,
                })
                .await;
        });
        Ok(ExecStream {
            rx,
            cancel: Some(cancel_tx),
        })
    };
    tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| ExecError::Timeout)?
}

async fn open_raw_sftp(
    handle: &Handle<HostKeyHandler>,
    timeout: Duration,
) -> Result<Arc<RawSftpSession>, TransferChannelError> {
    let open = async {
        let channel = handle.channel_open_session().await.map_err(|error| {
            TransferChannelError::Transport(format!("打开 SSH 会话通道失败：{error}"))
        })?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| {
                TransferChannelError::Transport(format!("请求 SFTP 子系统失败：{error}"))
            })?;
        let session = RawSftpSession::new(channel.into_stream());
        session.init().await.map_err(|error| {
            TransferChannelError::Transport(format!("SFTP 协议初始化失败：{error}"))
        })?;
        Ok(Arc::new(session))
    };
    tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| TransferChannelError::Timeout)?
}

fn map_key_error(error: KeyError) -> ConnectError {
    match error.kind {
        KeyErrorKind::NotFound => ConnectError::PrivateKeyNotFound,
        KeyErrorKind::Unreadable => ConnectError::PrivateKeyUnreadable,
        KeyErrorKind::Malformed => ConnectError::PrivateKeyUnsupported,
        KeyErrorKind::PassphraseRequired => ConnectError::PrivateKeyPassphraseRequired,
        KeyErrorKind::WrongPassphrase => ConnectError::PrivateKeyWrongPassphrase,
    }
}

fn map_io_error(error: &std::io::Error) -> ConnectError {
    match error.kind() {
        std::io::ErrorKind::ConnectionRefused => ConnectError::ConnectionRefused,
        std::io::ErrorKind::TimedOut => ConnectError::ConnectionTimedOut,
        std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable => {
            ConnectError::HostUnreachable
        }
        _ => ConnectError::Transport(error.to_string()),
    }
}

fn map_russh_error(error: &russh::Error) -> ConnectError {
    match error {
        russh::Error::ConnectionTimeout => ConnectError::ConnectionTimedOut,
        russh::Error::IO(io) => map_io_error(io),
        russh::Error::HUP | russh::Error::Disconnect => {
            ConnectError::Transport("服务器关闭了连接".to_string())
        }
        other => ConnectError::Transport(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Host key gate, shared rejection state and handler
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct GateState {
    pending: bool,
    decision: Option<HostKeyDecision>,
    closed: bool,
}

/// Synchronises `Handler::check_server_key` (awaiting the user's decision)
/// with the worker command loop (`RespondHostKey` / `Disconnect`).
///
/// Backed by a `watch` channel so wake-ups cannot be lost and there is no
/// await while holding a lock.
struct HostKeyGate {
    tx: watch::Sender<GateState>,
}

impl HostKeyGate {
    fn new() -> Self {
        let (tx, _rx) = watch::channel(GateState::default());
        Self { tx }
    }

    /// Marks a prompt as open before the prompt event is sent, so an answer
    /// sent immediately by the UI is never dropped.
    fn begin_prompt(&self) {
        self.tx.send_modify(|state| {
            if !state.closed {
                state.pending = true;
                state.decision = None;
            }
        });
    }

    /// Delivers the user's answer; `false` when no prompt is open.
    fn respond(&self, decision: HostKeyDecision) -> bool {
        let mut accepted = false;
        self.tx.send_modify(|state| {
            if state.pending && !state.closed && state.decision.is_none() {
                state.decision = Some(decision);
                accepted = true;
            }
        });
        accepted
    }

    /// Aborts any open prompt (Disconnect / replacement / task end).
    fn close(&self) {
        self.tx.send_modify(|state| state.closed = true);
    }

    fn is_pending(&self) -> bool {
        self.tx.borrow().pending
    }

    /// Waits for the user's answer. Returns `Cancel` when the gate is closed.
    async fn wait_decision(&self) -> HostKeyDecision {
        let mut rx = self.tx.subscribe();
        loop {
            let state = *rx.borrow_and_update();
            if state.closed {
                self.tx.send_modify(|state| state.pending = false);
                return HostKeyDecision::Cancel;
            }
            if let Some(decision) = state.decision {
                self.tx.send_modify(|state| {
                    state.pending = false;
                    state.decision = None;
                });
                return decision;
            }
            if rx.changed().await.is_err() {
                return HostKeyDecision::Cancel;
            }
        }
    }

    /// Resolves once no prompt is open any more (answered or closed).
    async fn wait_until_idle(&self) {
        let mut rx = self.tx.subscribe();
        loop {
            if !rx.borrow_and_update().pending {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }
}

#[derive(Debug, Clone)]
enum HostKeyRejection {
    Cancelled,
    ChangedRejected {
        saved_algorithm: String,
        saved_fingerprint: String,
        current_algorithm: String,
        current_fingerprint: String,
    },
    Store(String),
}

impl HostKeyRejection {
    fn into_connect_error(self) -> ConnectError {
        match self {
            HostKeyRejection::Cancelled => ConnectError::HostKeyCancelled,
            HostKeyRejection::ChangedRejected {
                saved_algorithm,
                saved_fingerprint,
                current_algorithm,
                current_fingerprint,
            } => ConnectError::HostKeyChangedRejected {
                saved_algorithm,
                saved_fingerprint,
                current_algorithm,
                current_fingerprint,
            },
            HostKeyRejection::Store(detail) => ConnectError::HostKeyStore(detail),
        }
    }
}

#[derive(Default)]
struct ConnectShared {
    rejection: Mutex<Option<HostKeyRejection>>,
}

impl ConnectShared {
    fn set_rejection(&self, rejection: HostKeyRejection) {
        let mut slot = lock(&self.rejection);
        if slot.is_none() {
            *slot = Some(rejection);
        }
    }

    fn rejection(&self) -> Option<HostKeyRejection> {
        lock(&self.rejection).clone()
    }
}

/// Disconnect notification shared between the russh handler and the worker.
struct SessionEvents {
    tx: watch::Sender<Option<DisconnectReason>>,
}

impl SessionEvents {
    fn new() -> Self {
        let (tx, _rx) = watch::channel(None);
        Self { tx }
    }

    fn set_disconnected(&self, reason: DisconnectReason) {
        self.tx.send_if_modified(|slot| {
            if slot.is_none() {
                *slot = Some(reason);
                true
            } else {
                false
            }
        });
    }

    fn disconnected(&self) -> Option<DisconnectReason> {
        self.tx.borrow().clone()
    }

    fn subscribe(&self) -> watch::Receiver<Option<DisconnectReason>> {
        self.tx.subscribe()
    }
}

/// Resolves with the reason the session ended. Waits for the handler's
/// `disconnected` callback; also polls `Handle::is_closed` as a safety net.
async fn wait_session_end(
    handle: &Handle<HostKeyHandler>,
    events: &SessionEvents,
) -> DisconnectReason {
    let mut rx = events.subscribe();
    let already = rx.borrow_and_update().clone();
    if let Some(reason) = already {
        return reason;
    }
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            changed = rx.wait_for(|slot| slot.is_some()) => {
                if let Ok(slot) = changed
                    && let Some(reason) = (*slot).clone()
                {
                    return reason;
                }
                return events
                    .disconnected()
                    .unwrap_or_else(|| DisconnectReason::Transport("连接已关闭".to_string()));
            }
            _ = tick.tick() => {
                if handle.is_closed() {
                    return events
                        .disconnected()
                        .unwrap_or_else(|| DisconnectReason::Transport("连接已关闭".to_string()));
                }
            }
        }
    }
}

/// russh client handler: host key verification with a user prompt, plus
/// disconnect notification.
pub(super) struct HostKeyHandler {
    profile_id: ProfileId,
    host: String,
    port: u16,
    known_hosts_path: PathBuf,
    gate: Arc<HostKeyGate>,
    event_tx: mpsc::UnboundedSender<Event>,
    log: Option<AppLog>,
    shared: Arc<ConnectShared>,
    events: Arc<SessionEvents>,
}

impl HostKeyHandler {
    fn log_event(&self, event: &str, detail: &str) {
        let level = match event {
            "matched" => LogLevel::Debug,
            "changed_prompt" | "changed_accepted" | "changed_rejected" => LogLevel::Warn,
            "store_error" | "lookup_error" => LogLevel::Error,
            _ => LogLevel::Info,
        };
        record_line(
            &self.log,
            level,
            "hostkey",
            &format!("event={event} {detail}"),
        );
    }

    fn send_prompt(&self, algorithm: &str, fingerprint: &str, kind: HostKeyPromptKind) {
        // Mark the gate first so an immediate answer is accepted.
        self.gate.begin_prompt();
        let _ = self
            .event_tx
            .send(Event::StateChanged(ConnectionState::WaitingHostKey));
        let _ = self.event_tx.send(Event::HostKeyPrompt(HostKeyPrompt {
            profile_id: self.profile_id.clone(),
            host: self.host.clone(),
            port: self.port,
            algorithm: algorithm.to_string(),
            fingerprint: fingerprint.to_string(),
            kind,
        }));
    }
}

impl client::Handler for HostKeyHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key: PublicKey = server_public_key.public_key();
        let current_fingerprint = known_hosts::fingerprint_sha256(&key);
        let current_algorithm = known_hosts::algorithm_name(&key);
        let endpoint = format_endpoint(&self.host, self.port);

        match known_hosts::lookup(&self.known_hosts_path, &self.host, self.port, &key) {
            Ok(KnownHostStatus::Match) => {
                self.log_event(
                    "matched",
                    &format!(
                        "host={endpoint} algorithm={current_algorithm} fingerprint={current_fingerprint}"
                    ),
                );
                Ok(true)
            }
            Ok(KnownHostStatus::Unknown) => {
                // US-104 AC1: no password / private-key signature is sent while
                // the prompt is open; russh has not finished key exchange yet.
                self.send_prompt(
                    &current_algorithm,
                    &current_fingerprint,
                    HostKeyPromptKind::Unknown,
                );
                self.log_event(
                    "unknown_prompt",
                    &format!(
                        "host={endpoint} algorithm={current_algorithm} fingerprint={current_fingerprint}"
                    ),
                );
                let decision = self.gate.wait_decision().await;
                match decision {
                    HostKeyDecision::TrustAndSave => {
                        match known_hosts::learn(
                            &self.known_hosts_path,
                            &self.host,
                            self.port,
                            &key,
                        ) {
                            Ok(()) => {
                                self.log_event(
                                    "trusted_saved",
                                    &format!(
                                        "host={endpoint} algorithm={current_algorithm} fingerprint={current_fingerprint}"
                                    ),
                                );
                                Ok(true)
                            }
                            Err(detail) => {
                                self.log_event(
                                    "store_error",
                                    &format!("host={endpoint} action=learn error={detail}"),
                                );
                                self.shared.set_rejection(HostKeyRejection::Store(detail));
                                Ok(false)
                            }
                        }
                    }
                    // Strict: only TrustAndSave continues for an unknown host.
                    // UpdateAndContinue and Cancel abort without saving.
                    _ => {
                        self.log_event(
                            "unknown_cancelled",
                            &format!("host={endpoint} fingerprint={current_fingerprint}"),
                        );
                        self.shared.set_rejection(HostKeyRejection::Cancelled);
                        Ok(false)
                    }
                }
            }
            Ok(KnownHostStatus::Changed {
                line,
                saved_algorithm,
                saved_fingerprint,
            }) => {
                // US-105 AC1/AC3: warn before any credential is sent; log the
                // change event (host, algorithms and fingerprints only).
                self.send_prompt(
                    &current_algorithm,
                    &current_fingerprint,
                    HostKeyPromptKind::Changed {
                        saved_fingerprint: saved_fingerprint.clone(),
                        saved_algorithm: saved_algorithm.clone(),
                        current_fingerprint: current_fingerprint.clone(),
                        current_algorithm: current_algorithm.clone(),
                    },
                );
                self.log_event(
                    "changed_prompt",
                    &format!(
                        "host={endpoint} line={line} saved_algorithm={saved_algorithm} saved_fingerprint={saved_fingerprint} current_algorithm={current_algorithm} current_fingerprint={current_fingerprint}"
                    ),
                );
                let decision = self.gate.wait_decision().await;
                match decision {
                    HostKeyDecision::UpdateAndContinue => {
                        match known_hosts::replace(
                            &self.known_hosts_path,
                            &self.host,
                            self.port,
                            &key,
                        ) {
                            Ok(()) => {
                                self.log_event(
                                    "changed_accepted",
                                    &format!(
                                        "host={endpoint} saved_fingerprint={saved_fingerprint} current_fingerprint={current_fingerprint}"
                                    ),
                                );
                                Ok(true)
                            }
                            Err(detail) => {
                                self.log_event(
                                    "store_error",
                                    &format!("host={endpoint} action=replace error={detail}"),
                                );
                                self.shared.set_rejection(HostKeyRejection::Store(detail));
                                Ok(false)
                            }
                        }
                    }
                    // Strict: TrustAndSave / Cancel never overwrite a changed
                    // record. The original known_hosts entry stays intact.
                    _ => {
                        self.log_event(
                            "changed_rejected",
                            &format!(
                                "host={endpoint} saved_fingerprint={saved_fingerprint} current_fingerprint={current_fingerprint}"
                            ),
                        );
                        self.shared
                            .set_rejection(HostKeyRejection::ChangedRejected {
                                saved_algorithm,
                                saved_fingerprint,
                                current_algorithm,
                                current_fingerprint,
                            });
                        Ok(false)
                    }
                }
            }
            Err(detail) => {
                self.log_event("lookup_error", &format!("host={endpoint} error={detail}"));
                self.shared.set_rejection(HostKeyRejection::Store(detail));
                Ok(false)
            }
        }
    }

    async fn disconnected(
        &mut self,
        reason: RusshDisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        let info = match reason {
            RusshDisconnectReason::ReceivedDisconnect(info) => DisconnectReason::Remote {
                reason: format!("{:?}", info.reason_code),
                message: info.message,
            },
            RusshDisconnectReason::Error(russh::Error::KeepaliveTimeout) => {
                DisconnectReason::KeepaliveTimeout
            }
            RusshDisconnectReason::Error(error) => DisconnectReason::Transport(error.to_string()),
        };
        self.events.set_disconnected(info);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ProfileDraft, ValidatedProfile};

    #[test]
    fn console_activity_guard_tracks_running_tasks() {
        let counter = Arc::new(AtomicUsize::new(0));
        let first = ConsoleActivityGuard::acquire(&counter);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        let second = ConsoleActivityGuard::acquire(&counter);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        drop(first);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        drop(second);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    fn console_test_request() -> ConsoleRequest {
        ConsoleRequest {
            title: "RFM test console".to_string(),
            path: "/srv".to_string(),
        }
    }

    fn manual_service() -> (
        SshService,
        mpsc::UnboundedReceiver<Command>,
        mpsc::UnboundedSender<Event>,
    ) {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let service = SshService {
            command_tx,
            event_rx,
            active_sftp: Arc::new(Mutex::new(None)),
            active_consoles: Arc::new(AtomicUsize::new(0)),
        };
        (service, command_rx, event_tx)
    }

    #[test]
    fn open_console_counts_before_worker_runs_and_drops_with_queued_command() {
        let (service, mut command_rx, _event_tx) = manual_service();
        assert_eq!(service.active_console_count(), 0);

        assert!(service.open_console(console_test_request()));
        assert_eq!(
            service.active_console_count(),
            1,
            "the console is counted as soon as the request is queued"
        );

        let command = command_rx.try_recv().expect("queued OpenConsole");
        assert!(matches!(&command, Command::OpenConsole { .. }));
        assert_eq!(service.active_console_count(), 1);
        drop(command);
        assert_eq!(service.active_console_count(), 0);

        assert!(service.open_console(console_test_request()));
        assert_eq!(service.active_console_count(), 1);
        drop(command_rx);
        assert_eq!(
            service.active_console_count(),
            0,
            "dropping the queue drops the queued guard"
        );
    }

    #[test]
    fn open_console_releases_guard_when_queue_is_rejected() {
        let (service, command_rx, _event_tx) = manual_service();
        drop(command_rx);

        assert!(!service.open_console(console_test_request()));
        assert_eq!(service.active_console_count(), 0);
    }

    #[tokio::test]
    async fn open_console_releases_guard_when_worker_has_no_connection() {
        let mut service = SshService::new(SshServiceConfig::new("unused-known-hosts", None))
            .expect("start local worker");
        assert!(service.open_console(console_test_request()));
        let event = tokio::time::timeout(Duration::from_secs(5), service.recv_event())
            .await
            .expect("console failure event")
            .expect("event stream open");
        match event {
            Event::ConsoleFailed(failure) => {
                assert_eq!(failure.title, "RFM test console");
                assert_eq!(failure.error, ConsoleOpenError::NotConnected);
            }
            other => panic!("unexpected event: {other:?}"),
        }
        assert_eq!(service.active_console_count(), 0);
    }

    fn profile() -> Profile {
        Profile {
            id: ProfileId::from("profile-1"),
            name: Some("lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 2222,
            username: "user".to_string(),
            auth: AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string(),
            },
            remember_password: false,
            remember_passphrase: true,
            last_used_at: None,
        }
    }

    #[test]
    fn state_and_stage_labels_are_chinese() {
        assert_eq!(ConnectionState::Disconnected.label(), "已断开");
        assert_eq!(ConnectionState::Connecting.label(), "连接中");
        assert_eq!(ConnectionState::WaitingHostKey.label(), "等待确认主机指纹");
        assert_eq!(ConnectionState::Authenticating.label(), "正在认证");
        assert_eq!(ConnectionState::Connected.label(), "已连接");
        assert_eq!(ConnectionState::Disconnecting.label(), "正在断开");
        assert!(ConnectionState::Connected.is_connected());
        assert!(!ConnectionState::Connecting.is_connected());

        for stage in [
            ConnectStage::Preparing,
            ConnectStage::Connecting,
            ConnectStage::HostKey,
            ConnectStage::Authenticating,
            ConnectStage::OpeningSftp,
        ] {
            assert!(!stage.label().is_empty());
        }
    }

    #[test]
    fn every_error_has_a_chinese_message_a_stage_and_a_kind() {
        let errors = vec![
            (
                ConnectError::AuthFailedPassword,
                ConnectStage::Authenticating,
                "认证失败",
            ),
            (
                ConnectError::PublicKeyRejected,
                ConnectStage::Authenticating,
                "私钥",
            ),
            (
                ConnectError::ConnectionTimedOut,
                ConnectStage::Connecting,
                "超时",
            ),
            (
                ConnectError::ConnectionRefused,
                ConnectStage::Connecting,
                "拒绝",
            ),
            (
                ConnectError::HostUnreachable,
                ConnectStage::Connecting,
                "主机",
            ),
            (
                ConnectError::DnsResolutionFailed,
                ConnectStage::Connecting,
                "主机名",
            ),
            (
                ConnectError::PrivateKeyNotFound,
                ConnectStage::Preparing,
                "找不到私钥文件",
            ),
            (
                ConnectError::PrivateKeyUnreadable,
                ConnectStage::Preparing,
                "读取私钥",
            ),
            (
                ConnectError::PrivateKeyUnsupported,
                ConnectStage::Preparing,
                "不支持的私钥格式",
            ),
            (
                ConnectError::PrivateKeyPassphraseRequired,
                ConnectStage::Preparing,
                "请输入口令",
            ),
            (
                ConnectError::PrivateKeyWrongPassphrase,
                ConnectStage::Preparing,
                "口令错误",
            ),
            (
                ConnectError::SavedCredentialMissing,
                ConnectStage::Preparing,
                "已保存的凭据",
            ),
            (
                ConnectError::CredentialStore("x".into()),
                ConnectStage::Preparing,
                "凭据管理器",
            ),
            (
                ConnectError::CredentialMissing,
                ConnectStage::Preparing,
                "缺少连接凭据",
            ),
            (
                ConnectError::HostKeyCancelled,
                ConnectStage::HostKey,
                "取消",
            ),
            (
                ConnectError::HostKeyChangedRejected {
                    saved_algorithm: "ssh-ed25519".into(),
                    saved_fingerprint: "SHA256:a".into(),
                    current_algorithm: "ssh-ed25519".into(),
                    current_fingerprint: "SHA256:b".into(),
                },
                ConnectStage::HostKey,
                "主机密钥",
            ),
            (
                ConnectError::HostKeyStore("x".into()),
                ConnectStage::HostKey,
                "known_hosts",
            ),
            (
                ConnectError::SftpUnavailable("x".into()),
                ConnectStage::OpeningSftp,
                "SFTP",
            ),
            (ConnectError::Cancelled, ConnectStage::Connecting, "取消"),
            (
                ConnectError::Transport("x".into()),
                ConnectStage::Connecting,
                "SSH",
            ),
        ];
        for (error, stage, needle) in errors {
            let message = error.user_message();
            assert!(message.contains(needle), "{error:?} -> {message}");
            assert_eq!(error.stage(), stage, "{error:?}");
            assert!(!error.kind().is_empty());
            assert_eq!(error.to_string(), message);
        }
        assert_eq!(
            ConnectError::AuthFailedPassword.user_message(),
            "认证失败，请检查用户名或密码"
        );
    }

    #[test]
    fn disconnect_reasons_have_labels_and_messages() {
        assert_eq!(DisconnectReason::UserRequested.kind(), "user_requested");
        assert_eq!(
            DisconnectReason::ReplacedByNewConnection.kind(),
            "replaced_by_new_connection"
        );
        assert_eq!(
            DisconnectReason::KeepaliveTimeout.kind(),
            "keepalive_timeout"
        );
        assert_eq!(
            DisconnectReason::Remote {
                reason: "ByApplication".into(),
                message: String::new()
            }
            .kind(),
            "remote_disconnect"
        );
        assert!(
            DisconnectReason::UserRequested
                .user_message()
                .contains("已断开")
        );
        assert!(
            DisconnectReason::KeepaliveTimeout
                .user_message()
                .contains("无响应")
        );
        assert!(
            DisconnectReason::Remote {
                reason: "ByApplication".into(),
                message: "server stopping".into()
            }
            .user_message()
            .contains("server stopping")
        );
        assert_eq!(
            DisconnectReason::Transport("boom".into()).user_message(),
            "连接已断开：boom"
        );
    }

    #[test]
    fn connect_request_from_profile_maps_fields() {
        let profile = profile();
        let request = ConnectRequest::from_profile(&profile, ConnectCredential::Saved);
        assert_eq!(request.profile_id, profile.id);
        assert_eq!(request.host, "192.0.2.10");
        assert_eq!(request.port, 2222);
        assert_eq!(request.username, "user");
        assert_eq!(
            request.auth,
            ConnectAuth::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string()
            }
        );
        assert_eq!(request.credential, ConnectCredential::Saved);
        assert_eq!(profile.endpoint(), "192.0.2.10:2222");

        let mut password_profile = profile.clone();
        password_profile.auth = AuthMethod::Password;
        let request = ConnectRequest::from_profile(
            &password_profile,
            ConnectCredential::Password("pw".to_string()),
        );
        assert_eq!(request.auth, ConnectAuth::Password);
        assert_eq!(
            request.credential,
            ConnectCredential::Password("pw".to_string())
        );
    }

    #[test]
    fn debug_output_redacts_credentials() {
        let request = ConnectRequest::from_profile(
            &profile(),
            ConnectCredential::PrivateKey {
                passphrase: Some("super-secret-passphrase".to_string()),
            },
        );
        let debug = format!("{request:?}");
        assert!(!debug.contains("super-secret-passphrase"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(debug.contains("192.0.2.10"), "{debug}");

        let debug = format!("{:?}", ConnectCredential::Password("hunter2".to_string()));
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("redacted"), "{debug}");

        let debug = format!(
            "{:?}",
            ConnectCredential::PrivateKey {
                passphrase: Some(String::new())
            }
        );
        assert!(debug.contains("none"), "{debug}");
        assert_eq!(format!("{:?}", ConnectCredential::Saved), "Saved");
    }

    #[test]
    fn config_defaults_follow_t013() {
        let config = SshServiceConfig::new("known_hosts_path", None);
        assert_eq!(config.keepalive_interval, Some(Duration::from_secs(10)));
        assert_eq!(config.keepalive_max, 2);
        assert_eq!(config.inactivity_timeout, None);
        assert_eq!(config.connect_timeout, Duration::from_secs(15));
        assert_eq!(config.auth_timeout, Duration::from_secs(15));
        assert_eq!(config.sftp_timeout, Duration::from_secs(15));
        assert!(config.credentials.is_none());
        assert!(config.log_path.is_none());

        let defaults = SshServiceConfig::with_default_paths().unwrap();
        assert_eq!(
            defaults.known_hosts_path.file_name().unwrap(),
            "known_hosts"
        );
        assert_eq!(defaults.log_path.unwrap().file_name().unwrap(), "app.log");

        let config = SshServiceConfig::new("kh", None).with_timeouts(
            Duration::from_millis(1),
            Duration::from_millis(2),
            Duration::from_millis(3),
        );
        assert_eq!(config.connect_timeout, Duration::from_millis(1));
        assert_eq!(config.auth_timeout, Duration::from_millis(2));
        assert_eq!(config.sftp_timeout, Duration::from_millis(3));
    }

    #[test]
    fn io_errors_map_to_stable_categories() {
        use std::io::{Error, ErrorKind};
        assert_eq!(
            map_io_error(&Error::new(ErrorKind::ConnectionRefused, "refused")),
            ConnectError::ConnectionRefused
        );
        assert_eq!(
            map_io_error(&Error::new(ErrorKind::TimedOut, "timeout")),
            ConnectError::ConnectionTimedOut
        );
        assert_eq!(
            map_io_error(&Error::new(ErrorKind::HostUnreachable, "unreachable")),
            ConnectError::HostUnreachable
        );
        assert_eq!(
            map_io_error(&Error::new(ErrorKind::NetworkUnreachable, "unreachable")),
            ConnectError::HostUnreachable
        );
        assert!(matches!(
            map_io_error(&Error::other("weird")),
            ConnectError::Transport(_)
        ));
        assert_eq!(
            map_russh_error(&russh::Error::ConnectionTimeout),
            ConnectError::ConnectionTimedOut
        );
        assert!(matches!(
            map_russh_error(&russh::Error::HUP),
            ConnectError::Transport(_)
        ));
    }

    #[test]
    fn key_errors_map_to_connect_errors() {
        let err = |kind| KeyError {
            kind,
            message: String::new(),
        };
        assert_eq!(
            map_key_error(err(KeyErrorKind::NotFound)),
            ConnectError::PrivateKeyNotFound
        );
        assert_eq!(
            map_key_error(err(KeyErrorKind::Unreadable)),
            ConnectError::PrivateKeyUnreadable
        );
        assert_eq!(
            map_key_error(err(KeyErrorKind::Malformed)),
            ConnectError::PrivateKeyUnsupported
        );
        assert_eq!(
            map_key_error(err(KeyErrorKind::PassphraseRequired)),
            ConnectError::PrivateKeyPassphraseRequired
        );
        assert_eq!(
            map_key_error(err(KeyErrorKind::WrongPassphrase)),
            ConnectError::PrivateKeyWrongPassphrase
        );
    }

    #[test]
    fn host_key_rejection_maps_to_connect_errors() {
        assert_eq!(
            HostKeyRejection::Cancelled.into_connect_error(),
            ConnectError::HostKeyCancelled
        );
        assert!(matches!(
            HostKeyRejection::Store("x".into()).into_connect_error(),
            ConnectError::HostKeyStore(_)
        ));
        let rejection = HostKeyRejection::ChangedRejected {
            saved_algorithm: "ssh-ed25519".into(),
            saved_fingerprint: "SHA256:old".into(),
            current_algorithm: "ssh-ed25519".into(),
            current_fingerprint: "SHA256:new".into(),
        };
        assert_eq!(
            rejection.into_connect_error(),
            ConnectError::HostKeyChangedRejected {
                saved_algorithm: "ssh-ed25519".into(),
                saved_fingerprint: "SHA256:old".into(),
                current_algorithm: "ssh-ed25519".into(),
                current_fingerprint: "SHA256:new".into(),
            }
        );
    }

    #[test]
    fn draft_validation_feeds_profiles_used_by_the_engine() {
        let draft = ProfileDraft {
            name: String::new(),
            host: "192.0.2.10".to_string(),
            port: "22".to_string(),
            username: "user".to_string(),
            auth_method: AuthMethodKind::Password,
            key_path: String::new(),
            remember_password: true,
            remember_passphrase: false,
        };
        let ValidatedProfile {
            name,
            host,
            port,
            username,
            auth,
            remember_password,
            remember_passphrase,
        } = draft.validate().unwrap();
        assert_eq!(name, None);
        assert_eq!(
            (host.as_str(), port, username.as_str()),
            ("192.0.2.10", 22, "user")
        );
        assert_eq!(auth, AuthMethod::Password);
        assert!(remember_password);
        assert!(!remember_passphrase);
    }

    #[tokio::test]
    async fn host_key_gate_handles_decisions_and_close() {
        let gate = Arc::new(HostKeyGate::new());
        assert!(!gate.is_pending());
        assert!(
            !gate.respond(HostKeyDecision::TrustAndSave),
            "no prompt open"
        );

        // A closed gate resolves any waiting prompt with Cancel.
        let closed_gate = HostKeyGate::new();
        closed_gate.close();
        assert_eq!(
            closed_gate.wait_decision().await,
            HostKeyDecision::Cancel,
            "closed gate"
        );
        closed_gate.begin_prompt();
        assert!(
            !closed_gate.is_pending(),
            "closed gate never opens a prompt again"
        );

        // A decision sent before wait_decision is still delivered.
        gate.begin_prompt();
        assert!(gate.is_pending());
        assert!(gate.respond(HostKeyDecision::TrustAndSave));
        assert!(
            !gate.respond(HostKeyDecision::Cancel),
            "second answer ignored"
        );
        assert_eq!(gate.wait_decision().await, HostKeyDecision::TrustAndSave);
        assert!(!gate.is_pending());
        assert!(!gate.respond(HostKeyDecision::Cancel), "prompt is closed");

        // wait_until_idle wakes when the decision is taken.
        gate.begin_prompt();
        let waiter_gate = gate.clone();
        let waiter = tokio::spawn(async move {
            waiter_gate.wait_until_idle().await;
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(gate.respond(HostKeyDecision::UpdateAndContinue));
        assert_eq!(
            gate.wait_decision().await,
            HostKeyDecision::UpdateAndContinue
        );
        waiter.await.unwrap();
        assert!(!gate.is_pending());

        // close() unblocks waiters with Cancel.
        gate.begin_prompt();
        let pending_gate = gate.clone();
        let pending = tokio::spawn(async move { pending_gate.wait_decision().await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        gate.close();
        assert_eq!(pending.await.unwrap(), HostKeyDecision::Cancel);
        assert!(!gate.is_pending());
    }
}
