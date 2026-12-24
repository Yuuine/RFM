//! Stable classification of remote filesystem errors.
//!
//! Every error carries a machine-readable kind (for logs), a Simplified
//! Chinese message for the UI (never raw server text or stacks), and an
//! optional safe detail kept for the log file only.

use std::fmt;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;

/// Stable error kind; `name()` is what appears in the log as `kind=...`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsErrorKind {
    /// No live session (not connected, or disconnected while the request ran).
    NotConnected,
    /// Server rejected the operation for lack of permission.
    PermissionDenied,
    /// Source or directory does not exist.
    NotFound,
    /// Target name already exists.
    AlreadyExists,
    /// Trying to remove a non-empty directory (only when not deleting recursively).
    DirectoryNotEmpty,
    /// Target exists but is not a directory.
    NotDirectory,
    /// Request timed out.
    Timeout,
    /// Connection lost during the request.
    ConnectionLost,
    /// Server does not implement the operation.
    Unsupported,
    /// Entry name rejected locally (empty, contains `/`, `.` or `..`).
    InvalidName,
    /// Path rejected locally (e.g. attempting to modify/delete the root).
    InvalidPath,
    /// Anything else (detail kept for logs).
    Other,
}

impl FsErrorKind {
    /// Stable snake_case name used in log lines.
    pub fn name(self) -> &'static str {
        match self {
            FsErrorKind::NotConnected => "not_connected",
            FsErrorKind::PermissionDenied => "permission_denied",
            FsErrorKind::NotFound => "not_found",
            FsErrorKind::AlreadyExists => "already_exists",
            FsErrorKind::DirectoryNotEmpty => "directory_not_empty",
            FsErrorKind::NotDirectory => "not_directory",
            FsErrorKind::Timeout => "timeout",
            FsErrorKind::ConnectionLost => "connection_lost",
            FsErrorKind::Unsupported => "unsupported",
            FsErrorKind::InvalidName => "invalid_name",
            FsErrorKind::InvalidPath => "invalid_path",
            FsErrorKind::Other => "other",
        }
    }

    /// Simplified Chinese user-facing message.
    pub fn user_message(self) -> &'static str {
        match self {
            FsErrorKind::NotConnected | FsErrorKind::ConnectionLost => "连接已断开",
            FsErrorKind::PermissionDenied => "权限不足",
            FsErrorKind::NotFound => "文件或目录不存在",
            FsErrorKind::AlreadyExists => "已存在同名项目",
            FsErrorKind::DirectoryNotEmpty => "目录非空",
            FsErrorKind::NotDirectory => "不是文件夹",
            FsErrorKind::Timeout => "操作超时",
            FsErrorKind::Unsupported => "服务器不支持此操作",
            FsErrorKind::InvalidName => "名称无效：不能为空、不能包含 /，也不能是 . 或 ..",
            FsErrorKind::InvalidPath => "路径无效",
            FsErrorKind::Other => "操作失败",
        }
    }
}

/// A classified remote filesystem failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsError {
    kind: FsErrorKind,
    detail: Option<String>,
}

impl FsError {
    /// Creates an error without extra detail.
    pub fn new(kind: FsErrorKind) -> Self {
        Self { kind, detail: None }
    }

    /// Creates an error with a safe detail string (kept for logs only).
    pub fn with_detail(kind: FsErrorKind, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        Self {
            kind,
            detail: if detail.is_empty() {
                None
            } else {
                Some(detail)
            },
        }
    }

    /// Stable kind.
    pub fn kind(&self) -> FsErrorKind {
        self.kind
    }

    /// Stable snake_case kind name for logs.
    pub fn kind_name(&self) -> &'static str {
        self.kind.name()
    }

    /// Simplified Chinese message for the UI.
    pub fn user_message(&self) -> String {
        self.kind.user_message().to_string()
    }

    /// Safe raw detail (never shown verbatim to the user; logs only).
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Maps a `russh-sftp` client error into a stable kind.
    pub fn from_sftp(error: SftpError) -> Self {
        match &error {
            SftpError::Status(status) => {
                let kind = match status.status_code {
                    StatusCode::Ok => FsErrorKind::Other,
                    StatusCode::Eof => FsErrorKind::NotFound,
                    StatusCode::NoSuchFile => FsErrorKind::NotFound,
                    StatusCode::PermissionDenied => FsErrorKind::PermissionDenied,
                    StatusCode::NoConnection | StatusCode::ConnectionLost => {
                        FsErrorKind::ConnectionLost
                    }
                    StatusCode::OpUnsupported => FsErrorKind::Unsupported,
                    StatusCode::Failure => classify_failure_text(&status.error_message),
                    _ => FsErrorKind::Other,
                };
                Self::with_detail(kind, error.to_string())
            }
            SftpError::Timeout => Self::new(FsErrorKind::Timeout),
            SftpError::IO(_) => Self::with_detail(FsErrorKind::ConnectionLost, error.to_string()),
            SftpError::Limited(_)
            | SftpError::UnexpectedPacket
            | SftpError::UnexpectedBehavior(_) => {
                Self::with_detail(FsErrorKind::Other, error.to_string())
            }
        }
    }
}

/// SFTP v3 only has a generic `SSH_FX_FAILURE`; OpenSSH puts the POSIX
/// reason in the error message text, so classify what we can safely match.
fn classify_failure_text(message: &str) -> FsErrorKind {
    let lower = message.to_ascii_lowercase();
    if lower.contains("no such file") || lower.contains("not exist") {
        FsErrorKind::NotFound
    } else if lower.contains("permission denied") {
        FsErrorKind::PermissionDenied
    } else if lower.contains("file exists") || lower.contains("already exist") {
        FsErrorKind::AlreadyExists
    } else if lower.contains("directory not empty") {
        FsErrorKind::DirectoryNotEmpty
    } else if lower.contains("not a directory") {
        FsErrorKind::NotDirectory
    } else {
        FsErrorKind::Other
    }
}

impl From<SftpError> for FsError {
    fn from(error: SftpError) -> Self {
        Self::from_sftp(error)
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind.user_message())
    }
}

impl std::error::Error for FsError {}

#[cfg(test)]
mod tests {
    use super::*;
    use russh_sftp::protocol::Status;

    fn status(code: StatusCode, message: &str) -> SftpError {
        SftpError::Status(Status {
            id: 1,
            status_code: code,
            error_message: message.to_string(),
            language_tag: "en-US".to_string(),
        })
    }

    #[test]
    fn status_codes_map_to_stable_kinds() {
        let cases = [
            (
                StatusCode::NoSuchFile,
                FsErrorKind::NotFound,
                "文件或目录不存在",
            ),
            (
                StatusCode::PermissionDenied,
                FsErrorKind::PermissionDenied,
                "权限不足",
            ),
            (
                StatusCode::NoConnection,
                FsErrorKind::ConnectionLost,
                "连接已断开",
            ),
            (
                StatusCode::ConnectionLost,
                FsErrorKind::ConnectionLost,
                "连接已断开",
            ),
            (
                StatusCode::OpUnsupported,
                FsErrorKind::Unsupported,
                "服务器不支持此操作",
            ),
            (StatusCode::BadMessage, FsErrorKind::Other, "操作失败"),
        ];
        for (code, kind, message) in cases {
            let error = FsError::from_sftp(status(code, "server text"));
            assert_eq!(error.kind(), kind, "{code:?}");
            assert_eq!(error.kind_name(), kind.name());
            assert_eq!(error.user_message(), message);
            assert!(!error.user_message().contains("server text"));
        }
    }

    #[test]
    fn failure_text_is_classified_when_possible() {
        let cases = [
            ("No such file", FsErrorKind::NotFound),
            ("Permission denied", FsErrorKind::PermissionDenied),
            ("File exists", FsErrorKind::AlreadyExists),
            ("Directory not empty", FsErrorKind::DirectoryNotEmpty),
            ("Not a directory", FsErrorKind::NotDirectory),
            ("something odd", FsErrorKind::Other),
        ];
        for (text, kind) in cases {
            let error = FsError::from_sftp(status(StatusCode::Failure, text));
            assert_eq!(error.kind(), kind, "{text}");
            assert!(
                error.detail().unwrap_or("").contains(text),
                "detail should keep the safe server text: {error:?}"
            );
        }
    }

    #[test]
    fn timeout_and_io_errors_are_classified() {
        assert_eq!(
            FsError::from_sftp(SftpError::Timeout).kind(),
            FsErrorKind::Timeout
        );
        assert_eq!(
            FsError::from_sftp(SftpError::IO("broken pipe".into())).kind(),
            FsErrorKind::ConnectionLost
        );
    }

    #[test]
    fn details_never_leak_into_user_messages() {
        let error = FsError::with_detail(FsErrorKind::Other, "secret detail");
        assert_eq!(error.user_message(), "操作失败");
        assert_eq!(error.detail(), Some("secret detail"));
    }
}
