//! Application logging: raw event lines, levels, file sink and in-memory
//! console buffer.
//!
//! * File: `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`; one line per
//!   event, `<RFC3339 UTC> [LEVEL] [module] message`.
//! * Console buffer: the most recent [`LOG_BUFFER_CAPACITY`] entries for the
//!   in-app log console (status bar -> 日志), fed by [`AppLog::record`].
//! * Message format: raw structured events (`event=<name> key=value ...`, see
//!   [`raw_event`]) for app events; third-party `russh` / `russh_sftp` logs
//!   are bridged through the `log` crate into the file only.
//! * `RFM_LOG=debug` enables `DEBUG` entries for both the app and the bridged
//!   raw library logs; otherwise only `INFO`+ app events and `WARN`/`ERROR`
//!   library logs are kept.
//!
//! Rules: callers never pass passwords, passphrases, private key material,
//! file contents or tokens; line breaks are replaced by spaces; logging
//! failures never panic or block the UI.

use std::collections::VecDeque;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::config::{Clock, format_rfc3339};

/// Maximum number of entries kept in the in-memory console buffer.
pub const LOG_BUFFER_CAPACITY: usize = 500;

/// Severity of a log entry (ordered by increasing verbosity).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    /// Uppercase marker written to the log file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }

    /// Level label shown in the log console (same uppercase marker as the file).
    pub const fn label(self) -> &'static str {
        self.as_str()
    }
}

/// One entry held in the in-memory log console buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    /// Monotonic sequence number (starts at 1).
    pub seq: u64,
    /// Unix timestamp in seconds (UTC); formatted in local time by the UI.
    pub time_secs: u64,
    /// Severity.
    pub level: LogLevel,
    /// Subsystem or source, e.g. `ssh`, `fs`, `app`.
    pub module: String,
    /// Raw event line (`event=... key=value`) or bridged library text.
    pub message: String,
}

#[derive(Default)]
struct LogBufferInner {
    next_seq: u64,
    entries: VecDeque<LogEntry>,
}

/// Shared, bounded in-memory ring buffer feeding the in-app log console.
#[derive(Default)]
pub struct LogBuffer {
    inner: Mutex<LogBufferInner>,
}

impl LogBuffer {
    /// Creates an empty buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an entry, dropping the oldest one when full. Returns its seq.
    pub fn push(&self, time_secs: u64, level: LogLevel, module: &str, message: &str) -> u64 {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.next_seq += 1;
        let seq = inner.next_seq;
        inner.entries.push_back(LogEntry {
            seq,
            time_secs,
            level,
            module: sanitize(module),
            message: sanitize(message),
        });
        while inner.entries.len() > LOG_BUFFER_CAPACITY {
            inner.entries.pop_front();
        }
        seq
    }

    /// Sequence number of the newest entry (0 when empty or after restart).
    pub fn latest_seq(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .next_seq
    }

    /// Returns entries with `seq > after_seq`, oldest first.
    pub fn entries_since(&self, after_seq: u64) -> Vec<LogEntry> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .entries
            .iter()
            .filter(|entry| entry.seq > after_seq)
            .cloned()
            .collect()
    }

    /// Number of entries currently retained.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Logger writing safe event lines to a file plus an optional shared console
/// buffer.
///
/// Cheap to clone: clones share the same path, in-process file mutex and
/// console buffer so lines never interleave.
#[derive(Clone)]
pub struct AppLog {
    path: PathBuf,
    clock: Arc<dyn Clock>,
    lock: Arc<Mutex<()>>,
    buffer: Arc<LogBuffer>,
    debug_enabled: bool,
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
    /// Creates a logger for `path`, enabling `DEBUG` entries only when
    /// `RFM_LOG=debug` is set. The file and its parent directory are created
    /// lazily on the first write.
    pub fn new(path: impl Into<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        Self::with_debug(path, clock, debug_enabled_from_env())
    }

    /// Creates a logger with an explicit `DEBUG` switch (tests / callers that
    /// already resolved the environment).
    pub fn with_debug(
        path: impl Into<PathBuf>,
        clock: Arc<dyn Clock>,
        debug_enabled: bool,
    ) -> Self {
        Self {
            path: path.into(),
            clock,
            lock: Arc::new(Mutex::new(())),
            buffer: Arc::new(LogBuffer::new()),
            debug_enabled,
        }
    }

    /// Whether `DEBUG` entries are currently recorded.
    pub fn debug_enabled(&self) -> bool {
        self.debug_enabled
    }

    /// Path of the log file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Shared console buffer fed by [`AppLog::record`].
    pub fn buffer(&self) -> Arc<LogBuffer> {
        self.buffer.clone()
    }

    /// Writes one line to the log file only:
    /// `<RFC3339 UTC> [LEVEL] [module] message`.
    pub fn log(&self, level: LogLevel, module: &str, message: &str) -> Result<(), LogError> {
        if level == LogLevel::Debug && !self.debug_enabled {
            return Ok(());
        }
        self.write_file(level, module, message, self.clock.now_unix_secs())
    }

    /// Writes an app event to the log file and appends it to the in-memory
    /// console buffer. A file write failure is returned but the console entry
    /// is still recorded.
    pub fn record(&self, level: LogLevel, module: &str, message: &str) -> Result<(), LogError> {
        if level == LogLevel::Debug && !self.debug_enabled {
            return Ok(());
        }
        let time_secs = self.clock.now_unix_secs();
        self.buffer.push(time_secs, level, module, message);
        self.write_file(level, module, message, time_secs)
    }

    fn write_file(
        &self,
        level: LogLevel,
        module: &str,
        message: &str,
        time_secs: u64,
    ) -> Result<(), LogError> {
        let line = format!(
            "{} [{}] [{}] {}\n",
            format_rfc3339(time_secs),
            level.as_str(),
            sanitize(module),
            sanitize(message),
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

/// Returns `true` when `RFM_LOG` requests debug logging (`RFM_LOG=debug`).
pub fn debug_enabled_from_env() -> bool {
    std::env::var("RFM_LOG")
        .map(|value| value.trim().eq_ignore_ascii_case("debug"))
        .unwrap_or(false)
}

/// Formats a raw structured event line: `event=<name> key=value ...`.
///
/// Values containing whitespace, `=`, quotes or backslashes are double-quoted
/// with `\\` / `\"` escapes so the line stays greppable. This is the single
/// message format for app events; callers pass event names and fields, not
/// prose.
pub fn raw_event(name: &str, fields: &[(&str, &str)]) -> String {
    let mut line = format!("event={}", quote_raw_value(name));
    for (key, value) in fields {
        line.push(' ');
        line.push_str(key);
        line.push('=');
        line.push_str(&quote_raw_value(value));
    }
    line
}

fn quote_raw_value(value: &str) -> String {
    let needs_quotes = value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '=' | '\\'));
    if !needs_quotes {
        return value.to_string();
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for c in value.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\r' | '\n' => quoted.push(' '),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Bridges raw `russh` / `russh_sftp` logs from the `log` crate into the log
/// file only (never the console buffer). Default level is `WARN`/`ERROR`;
/// `RFM_LOG=debug` adds `INFO`/`DEBUG` (never `TRACE`).
pub fn install_raw_log_bridge(log: AppLog) {
    let max_level = raw_level_filter(log.debug_enabled());
    let bridge = RawLogBridge { log, max_level };
    if log::set_boxed_logger(Box::new(bridge)).is_ok() {
        log::set_max_level(max_level);
    }
}

fn raw_level_filter(debug_enabled: bool) -> log::LevelFilter {
    if debug_enabled {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Warn
    }
}

struct RawLogBridge {
    log: AppLog,
    max_level: log::LevelFilter,
}

impl RawLogBridge {
    fn accepts(&self, metadata: &log::Metadata<'_>) -> bool {
        is_raw_log_target(metadata.target()) && raw_level_enabled(metadata.level(), self.max_level)
    }
}

impl log::Log for RawLogBridge {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        self.accepts(metadata)
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.accepts(record.metadata()) {
            return;
        }
        let level = match record.level() {
            log::Level::Error => LogLevel::Error,
            log::Level::Warn => LogLevel::Warn,
            log::Level::Info => LogLevel::Info,
            log::Level::Debug | log::Level::Trace => LogLevel::Debug,
        };
        let _ = self
            .log
            .log(level, record.target(), &record.args().to_string());
    }

    fn flush(&self) {}
}

fn is_raw_log_target(target: &str) -> bool {
    target == "russh"
        || target.starts_with("russh::")
        || target == "russh_sftp"
        || target.starts_with("russh_sftp::")
}

fn raw_level_enabled(level: log::Level, max_level: log::LevelFilter) -> bool {
    match max_level {
        log::LevelFilter::Off => false,
        log::LevelFilter::Error => level <= log::Level::Error,
        log::LevelFilter::Warn => level <= log::Level::Warn,
        log::LevelFilter::Info => level <= log::Level::Info,
        log::LevelFilter::Debug => level <= log::Level::Debug,
        log::LevelFilter::Trace => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Clock, format_rfc3339};
    use log::Log as _;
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
    fn writes_timestamped_levelled_lines_and_creates_parent_directories() {
        let dir = temp_dir("lines");
        let path = dir.join("logs").join("app.log");
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        assert_eq!(log.path(), path.as_path());

        log.log(
            LogLevel::Info,
            "hostkey",
            "event=changed_prompt host=192.0.2.10:22",
        )
        .unwrap();
        log.log(
            LogLevel::Error,
            "connect",
            "event=failed host=192.0.2.10:22",
        )
        .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(
            lines[0],
            "2023-11-14T22:13:20Z [INFO] [hostkey] event=changed_prompt host=192.0.2.10:22"
        );
        assert_eq!(
            lines[1],
            "2023-11-14T22:13:20Z [ERROR] [connect] event=failed host=192.0.2.10:22"
        );
        assert_eq!(format_rfc3339(FIXED_SECS), "2023-11-14T22:13:20Z");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn record_feeds_the_console_buffer_and_file() {
        let dir = temp_dir("record");
        let path = dir.join("app.log");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS));
        let log = AppLog::with_debug(&path, clock.clone(), false);
        let buffer = log.buffer();

        // DEBUG is dropped unless RFM_LOG=debug (and never feeds the buffer).
        log.log(LogLevel::Debug, "ssh", "event=debug_detail")
            .unwrap();
        log.record(LogLevel::Debug, "ssh", "event=debug_record")
            .unwrap();
        assert!(buffer.is_empty());
        assert!(!path.exists());

        let connecting = raw_event("connecting", &[("host", "192.0.2.10:22")]);
        log.record(LogLevel::Info, "ssh", &connecting).unwrap();
        log.record(
            LogLevel::Warn,
            "app",
            "event=config_recovered\nfile=settings.json",
        )
        .unwrap();
        log.record(LogLevel::Error, "fs", "event=op_failed path=/x kind=other")
            .unwrap();

        let entries = buffer.entries_since(0);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].seq, 1);
        assert_eq!(entries[1].seq, 2);
        assert_eq!(entries[2].seq, 3);
        assert_eq!(buffer.latest_seq(), 3);
        assert_eq!(entries[0].level, LogLevel::Info);
        assert_eq!(entries[0].message, connecting);
        assert_eq!(entries[2].level, LogLevel::Error);
        assert_eq!(entries[2].message, "event=op_failed path=/x kind=other");
        assert_eq!(
            entries[1].message,
            "event=config_recovered file=settings.json"
        );
        assert_eq!(buffer.entries_since(2).len(), 1);
        assert_eq!(buffer.entries_since(3).len(), 0);

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("debug_detail"), "{text}");
        assert!(!text.contains("debug_record"), "{text}");
        assert!(text.contains(&connecting), "{text}");

        let debug_log = AppLog::with_debug(dir.join("debug.log"), clock, true);
        debug_log
            .log(LogLevel::Debug, "ssh", "event=debug_detail")
            .unwrap();
        let debug_text = std::fs::read_to_string(dir.join("debug.log")).unwrap();
        assert!(
            debug_text.contains("[DEBUG] [ssh] event=debug_detail"),
            "{debug_text}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn raw_event_quotes_values_when_needed() {
        assert_eq!(
            raw_event("renamed", &[("from", "/a"), ("to", "/b")]),
            "event=renamed from=/a to=/b"
        );
        assert_eq!(
            raw_event("renamed", &[("from", "/home/user/my folder"), ("to", "/b")]),
            "event=renamed from=\"/home/user/my folder\" to=/b"
        );
        assert_eq!(
            raw_event("x", &[("empty", ""), ("quote", "a\"b\\c")]),
            "event=x empty=\"\" quote=\"a\\\"b\\\\c\""
        );
    }

    #[test]
    fn raw_log_bridge_writes_file_only_and_honours_levels() {
        let dir = temp_dir("bridge");
        let path = dir.join("app.log");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS));
        let log = AppLog::with_debug(&path, clock.clone(), false);
        let bridge = RawLogBridge {
            log: log.clone(),
            max_level: raw_level_filter(false),
        };
        macro_rules! record {
            ($level:expr, $target:expr, $text:expr) => {
                log::Record::builder()
                    .args(format_args!("{}", $text))
                    .level($level)
                    .target($target)
                    .build()
            };
        }

        // Default: WARN/ERROR from russh / russh_sftp only.
        bridge.log(&record!(
            log::Level::Error,
            "russh::client::encrypted",
            "userauth_failure"
        ));
        bridge.log(&record!(
            log::Level::Warn,
            "russh_sftp::client",
            "stream ended"
        ));
        bridge.log(&record!(log::Level::Info, "russh::client", "info hidden"));
        bridge.log(&record!(log::Level::Debug, "russh::client", "debug hidden"));
        bridge.log(&record!(log::Level::Warn, "other_crate", "not ours"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("[ERROR] [russh::client::encrypted] userauth_failure"),
            "{text}"
        );
        assert!(
            text.contains("[WARN] [russh_sftp::client] stream ended"),
            "{text}"
        );
        assert!(!text.contains("info hidden"), "{text}");
        assert!(!text.contains("debug hidden"), "{text}");
        assert!(!text.contains("not ours"), "{text}");
        assert!(
            log.buffer().is_empty(),
            "raw library logs never enter the console"
        );

        let debug_bridge = RawLogBridge {
            log: AppLog::with_debug(dir.join("debug.log"), clock, true),
            max_level: raw_level_filter(true),
        };
        debug_bridge.log(&record!(log::Level::Debug, "russh::client", "debug shown"));
        let debug_text = std::fs::read_to_string(dir.join("debug.log")).unwrap();
        assert!(
            debug_text.contains("[DEBUG] [russh::client] debug shown"),
            "{debug_text}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn buffer_is_bounded_and_drops_oldest_entries() {
        let buffer = LogBuffer::new();
        for i in 0..LOG_BUFFER_CAPACITY {
            buffer.push(1, LogLevel::Info, "app", &format!("entry {i}"));
        }
        assert_eq!(buffer.len(), LOG_BUFFER_CAPACITY);
        let newest = buffer.push(2, LogLevel::Error, "app", "overflow");
        assert_eq!(buffer.len(), LOG_BUFFER_CAPACITY);
        assert_eq!(newest, (LOG_BUFFER_CAPACITY + 1) as u64);
        let entries = buffer.entries_since(0);
        assert_eq!(entries.len(), LOG_BUFFER_CAPACITY);
        assert_eq!(entries[0].seq, 2, "oldest entry dropped");
        assert_eq!(entries.last().unwrap().seq, newest);
        assert_eq!(entries.last().unwrap().message, "overflow");
    }

    #[test]
    fn levels_are_ordered_and_labelled() {
        assert!(LogLevel::Error < LogLevel::Warn);
        assert!(LogLevel::Warn < LogLevel::Info);
        assert!(LogLevel::Info < LogLevel::Debug);
        assert_eq!(LogLevel::Error.label(), "ERROR");
        assert_eq!(LogLevel::Warn.label(), "WARN");
        assert_eq!(LogLevel::Info.label(), "INFO");
        assert_eq!(LogLevel::Debug.label(), "DEBUG");
    }

    #[test]
    fn line_breaks_in_messages_are_flattened() {
        let dir = temp_dir("newlines");
        let path = dir.join("app.log");
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        log.log(
            LogLevel::Warn,
            "hostkey",
            "first line\r\nsecond line\nthird",
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("first line  second line third"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clones_append_to_the_same_file_and_buffer() {
        let dir = temp_dir("clone");
        let path = dir.join("app.log");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS));
        let a = AppLog::new(&path, clock.clone());
        let b = a.clone();
        a.record(LogLevel::Info, "a", "one").unwrap();
        b.record(LogLevel::Info, "b", "two").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(text.contains("[a] one"));
        assert!(text.contains("[b] two"));
        assert_eq!(a.buffer().entries_since(0).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_failure_returns_an_error_instead_of_panicking() {
        let dir = temp_dir("fail");
        // A directory in place of the log file makes opening it for append fail.
        let path = dir.join("app.log");
        std::fs::create_dir_all(&path).unwrap();
        let log = AppLog::new(&path, Arc::new(FixedClock(FIXED_SECS)));
        let err = log
            .log(LogLevel::Error, "hostkey", "event=test")
            .unwrap_err();
        assert!(err.user_message().contains("日志"), "{err}");
        // Console/buffer recording still works even when the file fails.
        let _ = log.record(LogLevel::Error, "app", "console still gets this");
        assert_eq!(log.buffer().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
