//! Minimal append-only application log (M1a).
//!
//! Location: `%LOCALAPPDATA%\RemoteFileManager\logs\app.log` (IA §3.8,
//! US-605). M1a only needs it for security events such as host key changes
//! (US-105 AC3) and connection lifecycle lines; rotation and the crash
//! fallback page are M4.
//!
//! Rules:
//! * a line is `<RFC3339 UTC> [<category>] <message>`;
//! * callers never pass passwords, passphrases, private key material or other
//!   credentials here — the engine only logs host/port, algorithms and
//!   fingerprints;
//! * logging failures are returned to the caller (which ignores them); they
//!   never crash or block the UI.

use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::config::Clock;

/// Logger writing safe event lines to a single file.
///
/// Cheap to clone: clones share the same path and an in-process mutex that
/// keeps lines from interleaving.
#[derive(Clone)]
pub struct AppLog {
    path: PathBuf,
    clock: Arc<dyn Clock>,
    lock: Arc<Mutex<()>>,
}

impl fmt::Debug for AppLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppLog").field("path", &self.path).finish()
    }
}

/// Error writing a log line.
#[derive(Debug)]
pub struct LogError {
    message: String,
}

impl LogError {
    /// Simplified Chinese message.
    pub fn user_message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LogError {}

impl AppLog {
    /// Creates a logger for `path`. The file and its parent directory are
    /// created lazily on the first [`AppLog::event`] call.
    pub fn new(path: impl Into<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        Self {
            path: path.into(),
            clock,
            lock: Arc::new(Mutex::new(())),
        }
    }

    /// Path of the log file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one event line: `<timestamp> [<category>] <message>`.
    ///
    /// `category` and `message` must not contain credentials. Line breaks are
    /// replaced with spaces so one event always occupies exactly one line.
    pub fn event(&self, category: &str, message: &str) -> Result<(), LogError> {
        let line = format!(
            "{} [{}] {}\n",
            self.clock.now_rfc3339(),
            sanitize(category),
            sanitize(message)
        );
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| LogError {
                message: format!("无法创建日志目录：{e}"),
            })?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| LogError {
                message: format!("无法打开日志文件：{e}"),
            })?;
        file.write_all(line.as_bytes()).map_err(|e| LogError {
            message: format!("无法写入日志文件：{e}"),
        })
    }
}

fn sanitize(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Clock, format_rfc3339};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    const FIXED_SECS: u64 = 1_700_000_000; // 2023-11-14T22:13:20Z

    struct FixedClock(u64);

    impl Clock for FixedClock {
        fn now_unix_secs(&self) -> u64 {
            self.0
        }
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("rfm-logging-test-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_timestamped_lines_and_creates_parent_directories() {
        let dir = temp_dir("lines");
        let path = dir.join("logs").join("app.log");
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        assert_eq!(log.path(), path.as_path());

        log.event("hostkey", "event=changed_prompt host=192.0.2.10:22")
            .unwrap();
        log.event("connect", "event=connected host=192.0.2.10:22")
            .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(
            lines[0],
            "2023-11-14T22:13:20Z [hostkey] event=changed_prompt host=192.0.2.10:22"
        );
        assert_eq!(
            lines[1],
            "2023-11-14T22:13:20Z [connect] event=connected host=192.0.2.10:22"
        );
        assert_eq!(format_rfc3339(FIXED_SECS), "2023-11-14T22:13:20Z");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn line_breaks_in_messages_are_flattened() {
        let dir = temp_dir("newlines");
        let path = dir.join("app.log");
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        log.event("hostkey", "first line\r\nsecond line\nthird")
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("first line  second line third"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clones_append_to_the_same_file() {
        let dir = temp_dir("clone");
        let path = dir.join("app.log");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS));
        let a = AppLog::new(&path, clock.clone());
        let b = a.clone();
        a.event("a", "one").unwrap();
        b.event("b", "two").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(text.contains("[a] one"));
        assert!(text.contains("[b] two"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_failure_returns_an_error_instead_of_panicking() {
        let dir = temp_dir("fail");
        // A directory in place of the log file makes opening it for append fail.
        let path = dir.join("app.log");
        std::fs::create_dir_all(&path).unwrap();
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        let err = log.event("hostkey", "event=test").unwrap_err();
        assert!(err.user_message().contains("日志"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
