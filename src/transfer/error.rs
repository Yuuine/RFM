//! Stable transfer error classification (kind + stage + Chinese user message).
//!
//! Logs keep only the stable `kind` / `stage` names and an optional safe
//! detail; the Simplified Chinese `user_message()` is for the panel / Toast /
//! conflict dialog only.

use std::fmt;
use std::io;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;

/// How the scheduler should react to a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCategory {
    /// Deterministic failure: report it directly, never auto-retry.
    Permanent,
    /// Transient failure: auto-retry up to two times (1 s, 3 s) from the current offset.
    Transient,
    /// The SSH/SFTP channel is gone: park the task in `WaitingReconnect`.
    ConnectionLost,
}

/// Stable error kind (`name()` is written to logs as `kind=...`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferErrorKind {
    NotConnected,
    ConnectionLost,
    PermissionDenied,
    NotFound,
    AlreadyExists,
    DiskFull,
    InvalidPath,
    InvalidName,
    Unsupported,
    Timeout,
    Temporary,
    Io,
    Other,
}

impl TransferErrorKind {
    /// Stable snake_case name for logs.
    pub fn name(self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::ConnectionLost => "connection_lost",
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::AlreadyExists => "already_exists",
            Self::DiskFull => "disk_full",
            Self::InvalidPath => "invalid_path",
            Self::InvalidName => "invalid_name",
            Self::Unsupported => "unsupported",
            Self::Timeout => "timeout",
            Self::Temporary => "temporary",
            Self::Io => "io",
            Self::Other => "other",
        }
    }

    /// Simplified Chinese message shown in the UI.
    pub fn user_message(self) -> &'static str {
        match self {
            Self::NotConnected | Self::ConnectionLost => "连接已断开",
            Self::PermissionDenied => "权限不足",
            Self::NotFound => "文件或目录不存在",
            Self::AlreadyExists => "已存在同名项目",
            Self::DiskFull => "磁盘空间不足",
            Self::InvalidPath => "路径无效",
            Self::InvalidName => "名称无效",
            Self::Unsupported => "服务器不支持此操作",
            Self::Timeout => "传输超时",
            Self::Temporary => "临时错误",
            Self::Io => "本地读写失败",
            Self::Other => "传输失败",
        }
    }
}

/// Stage in which a transfer failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferStage {
    Prepare,
    Open,
    Read,
    Write,
    Rename,
    Close,
    RemoveTemp,
}

impl TransferStage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Open => "open",
            Self::Read => "read",
            Self::Write => "write",
            Self::Rename => "rename",
            Self::Close => "close",
            Self::RemoveTemp => "remove_temp",
        }
    }
}

/// Classified transfer failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferError {
    kind: TransferErrorKind,
    stage: TransferStage,
    detail: Option<String>,
}

impl TransferError {
    pub fn new(kind: TransferErrorKind, stage: TransferStage) -> Self {
        Self {
            kind,
            stage,
            detail: None,
        }
    }

    pub fn with_detail(
        kind: TransferErrorKind,
        stage: TransferStage,
        detail: impl Into<String>,
    ) -> Self {
        let detail = detail.into();
        Self {
            kind,
            stage,
            detail: (!detail.is_empty()).then_some(detail),
        }
    }

    pub fn kind(&self) -> TransferErrorKind {
        self.kind
    }

    pub fn kind_name(&self) -> &'static str {
        self.kind.name()
    }

    pub fn stage(&self) -> TransferStage {
        self.stage
    }

    pub fn stage_name(&self) -> &'static str {
        self.stage.name()
    }

    /// Chinese message for the UI.
    pub fn user_message(&self) -> String {
        self.kind.user_message().to_string()
    }

    /// Safe raw detail kept for logs only.
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn category(&self) -> ErrorCategory {
        match self.kind {
            TransferErrorKind::NotConnected | TransferErrorKind::ConnectionLost => {
                ErrorCategory::ConnectionLost
            }
            TransferErrorKind::Timeout
            | TransferErrorKind::Temporary
            | TransferErrorKind::Other => ErrorCategory::Transient,
            TransferErrorKind::PermissionDenied
            | TransferErrorKind::NotFound
            | TransferErrorKind::AlreadyExists
            | TransferErrorKind::DiskFull
            | TransferErrorKind::InvalidPath
            | TransferErrorKind::InvalidName
            | TransferErrorKind::Unsupported
            | TransferErrorKind::Io => ErrorCategory::Permanent,
        }
    }

    /// Maps a russh-sftp client error to a stable transfer error.
    pub fn from_sftp(error: &SftpError, stage: TransferStage) -> Self {
        let kind = match error {
            SftpError::Status(status) => match status.status_code {
                StatusCode::NoSuchFile => TransferErrorKind::NotFound,
                StatusCode::PermissionDenied => TransferErrorKind::PermissionDenied,
                StatusCode::NoConnection | StatusCode::ConnectionLost => {
                    TransferErrorKind::ConnectionLost
                }
                StatusCode::OpUnsupported => TransferErrorKind::Unsupported,
                StatusCode::Failure => TransferErrorKind::Temporary,
                _ => TransferErrorKind::Other,
            },
            SftpError::Timeout => TransferErrorKind::Timeout,
            SftpError::Limited(_) => TransferErrorKind::Temporary,
            SftpError::IO(message) => {
                let lower = message.to_ascii_lowercase();
                if lower.contains("connection")
                    || lower.contains("closed")
                    || lower.contains("reset")
                    || lower.contains("broken pipe")
                    || lower.contains("unexpected eof")
                    || lower.contains("channel")
                {
                    TransferErrorKind::ConnectionLost
                } else {
                    TransferErrorKind::Io
                }
            }
            SftpError::UnexpectedPacket => TransferErrorKind::ConnectionLost,
            SftpError::UnexpectedBehavior(message) => {
                let lower = message.to_ascii_lowercase();
                if lower.contains("closed") || lower.contains("channel") || lower.contains("io") {
                    TransferErrorKind::ConnectionLost
                } else {
                    TransferErrorKind::Other
                }
            }
        };
        Self::with_detail(kind, stage, error.to_string())
    }

    /// Maps a local file-system error (`for_remote` = false) to a stable error.
    pub fn from_local_io(error: &io::Error, stage: TransferStage) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::PermissionDenied => TransferErrorKind::PermissionDenied,
            io::ErrorKind::NotFound => TransferErrorKind::NotFound,
            io::ErrorKind::AlreadyExists => TransferErrorKind::AlreadyExists,
            io::ErrorKind::TimedOut => TransferErrorKind::Timeout,
            _ => match error.raw_os_error() {
                Some(28) | Some(112) => TransferErrorKind::DiskFull,
                _ => TransferErrorKind::Io,
            },
        };
        Self::with_detail(kind, stage, error.to_string())
    }

    pub fn not_connected(stage: TransferStage) -> Self {
        Self::new(TransferErrorKind::NotConnected, stage)
    }
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for TransferError {}
