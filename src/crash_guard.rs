//! Crash guard process and crash report construction (M4-4/M4-5).
//!
//! The main process spawns `RFM.exe --crash-guard <pid> [原始参数...]`
//! (`CREATE_NO_WINDOW`, stdio nulled) after its services open. The guard does
//! not load GPUI while waiting: it blocks on the Win32 process handle and
//! exits silently when the main process exits with code 0. Any non-zero exit
//! code (panic hook's 101, or a hard-crash NTSTATUS) is turned into a
//! [`CrashReport`] and shown by the full-window error page (design 14).
//!
//! No new dependencies: `kernel32` process APIs are declared directly.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::config::{Clock as _, SystemClock};
use crate::logging::{CrashMetadata, read_crash_metadata, remove_crash_metadata};

/// Parsed `--crash-guard <pid> [原始参数...]` invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardInvocation {
    /// PID of the main process to watch.
    pub target_pid: u32,
    /// Original main-process arguments (without `--crash-guard <pid>`), used
    /// to restart the app from the error page.
    pub forwarded_args: Vec<OsString>,
    /// Optional `--exit-after-ms` forwarded from the main process; also makes
    /// the guard's error page quit automatically for automation/screenshots.
    pub exit_after_ms: Option<u64>,
}

/// Parses the internal `--crash-guard` mode from the raw process arguments
/// (already without the executable name). Returns `Ok(None)` for normal
/// launches.
pub fn parse_guard_args(
    args: impl IntoIterator<Item = OsString>,
) -> Result<Option<GuardInvocation>, String> {
    let args: Vec<OsString> = args.into_iter().collect();
    let Some(first) = args.first() else {
        return Ok(None);
    };
    let first_text = first.to_string_lossy();
    let (pid_text, rest_index) = if first_text == "--crash-guard" {
        let pid = args.get(1).ok_or("--crash-guard requires a process id")?;
        (pid.to_string_lossy().into_owned(), 2)
    } else if let Some(value) = first_text.strip_prefix("--crash-guard=") {
        (value.to_string(), 1)
    } else {
        return Ok(None);
    };
    let target_pid: u32 = pid_text
        .parse()
        .map_err(|_| format!("invalid --crash-guard process id: {pid_text}"))?;
    if target_pid == 0 {
        return Err("invalid --crash-guard process id: 0".to_string());
    }
    let forwarded_args = args[rest_index..].to_vec();
    let exit_after_ms = parse_exit_after_ms(&forwarded_args);
    Ok(Some(GuardInvocation {
        target_pid,
        forwarded_args,
        exit_after_ms,
    }))
}

fn parse_exit_after_ms(args: &[OsString]) -> Option<u64> {
    let mut result = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if let Some(value) = text.strip_prefix("--exit-after-ms=") {
            result = value.parse::<u64>().ok().or(result);
        } else if text == "--exit-after-ms"
            && let Some(value) = iter.next()
        {
            result = value.to_string_lossy().parse::<u64>().ok().or(result);
        }
    }
    result
}

/// Extracts `--data-dir` / `--data-dir=` from forwarded arguments (last one
/// wins, matching the main CLI parser). Used by the guard to resolve the log
/// path without loading the rest of the application.
pub fn forwarded_data_dir(args: &[OsString]) -> Option<PathBuf> {
    let mut result = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if let Some(value) = text.strip_prefix("--data-dir=") {
            if !value.trim().is_empty() {
                result = Some(PathBuf::from(value));
            }
        } else if text == "--data-dir"
            && let Some(value) = iter.next()
        {
            let value = value.to_string_lossy();
            if !value.trim().is_empty() {
                result = Some(PathBuf::from(value.into_owned()));
            }
        }
    }
    result
}

/// Spawns the hidden guard process watching the current process. Failures are
/// returned to the caller (the app logs them and keeps running).
pub fn spawn_guard(original_args: &[OsString]) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = Command::new(exe);
    command
        .arg("--crash-guard")
        .arg(std::process::id().to_string())
        .args(original_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map(|_| ())
}

/// Spawns the guard and logs a failure as a warning without affecting the
/// main flow.
pub fn spawn_guard_logged(log: &crate::logging::AppLog, original_args: &[OsString]) {
    if let Err(error) = spawn_guard(original_args) {
        let detail = error.to_string();
        let _ = log.log(
            crate::logging::LogLevel::Warn,
            "app",
            &crate::logging::raw_event("crash_guard_spawn_failed", &[("error", &detail)]),
        );
    }
}

/// Waits for `pid` to exit and returns its exit code, or `None` when the
/// process cannot be opened/queried (the guard then exits silently).
#[cfg(windows)]
pub fn wait_for_process(pid: u32) -> Option<u32> {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x0000_1000;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const WAIT_OBJECT_0: u32 = 0;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(
            desired_access: u32,
            inherit_handle: i32,
            process_id: u32,
        ) -> *mut core::ffi::c_void;
        fn WaitForSingleObject(handle: *mut core::ffi::c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(handle: *mut core::ffi::c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    }

    // SAFETY: plain Win32 calls with a handle obtained from OpenProcess; the
    // handle is closed on every path before returning.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let wait = WaitForSingleObject(handle, INFINITE);
        let mut code: u32 = 0;
        let ok = wait == WAIT_OBJECT_0 && GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok.then_some(code)
    }
}

/// Non-Windows stub: the product targets Windows; without a process handle
/// the guard exits silently instead of showing a false error.
#[cfg(not(windows))]
pub fn wait_for_process(_pid: u32) -> Option<u32> {
    None
}

/// `true` when an exit code means the main process did not exit normally.
pub fn is_crash_exit_code(code: u32) -> bool {
    code != 0
}

/// Formats an exit code for the error page: decimal for small values (e.g.
/// `101`), `0x…` for NTSTATUS-style hard-crash codes.
pub fn format_exit_code(code: u32) -> String {
    if code > 0xFFFF || code & 0x8000_0000 != 0 {
        format!("0x{code:08X}")
    } else {
        code.to_string()
    }
}

/// Everything the crash error page (design 14) needs. Never carries
/// credentials or configuration contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashReport {
    /// Error type line, e.g. `意外错误（UNEXPECTED_ERROR）`.
    pub error_type: String,
    /// Occurrence time as Unix seconds (UTC).
    pub occurred_at: u64,
    /// Application log file path.
    pub log_path: PathBuf,
    /// Arguments used by 「重新启动」 (original main arguments).
    pub restart_args: Vec<OsString>,
    /// Automation-only: auto-quit the error page after this many ms.
    pub exit_after_ms: Option<u64>,
}

/// Builds the report for a non-zero exit of `target_pid`. A matching panic
/// metadata file wins; otherwise (hard crash) the report shows the exit code
/// and current time. Metadata is removed afterwards either way.
pub fn report_for_exit(
    target_pid: u32,
    exit_code: u32,
    log_path: &Path,
    restart_args: Vec<OsString>,
    exit_after_ms: Option<u64>,
) -> CrashReport {
    if let Some(metadata) = matching_panic_metadata(target_pid, log_path) {
        remove_crash_metadata(log_path);
        let report_log = if metadata.log_path.is_empty() {
            log_path.to_path_buf()
        } else {
            PathBuf::from(metadata.log_path)
        };
        return CrashReport {
            error_type: "意外错误（UNEXPECTED_ERROR）".to_string(),
            occurred_at: metadata.occurred_at,
            log_path: report_log,
            restart_args,
            exit_after_ms,
        };
    }
    remove_crash_metadata(log_path);
    CrashReport {
        error_type: format!("进程异常退出（退出码 {}）", format_exit_code(exit_code)),
        occurred_at: SystemClock.now_unix_secs(),
        log_path: log_path.to_path_buf(),
        restart_args,
        exit_after_ms,
    }
}

fn matching_panic_metadata(target_pid: u32, log_path: &Path) -> Option<CrashMetadata> {
    let metadata = read_crash_metadata(log_path)?;
    (metadata.parent_pid == target_pid && metadata.kind == "panic").then_some(metadata)
}

/// Report used by `--automation-scenario crash-error` (renders the same error
/// page in the main window without crashing).
pub fn demo_crash_report(log_path: &Path) -> CrashReport {
    CrashReport {
        error_type: "意外错误（UNEXPECTED_ERROR）".to_string(),
        occurred_at: SystemClock.now_unix_secs(),
        log_path: log_path.to_path_buf(),
        restart_args: Vec::new(),
        exit_after_ms: None,
    }
}

/// Opens the log directory in Explorer (creating it first if needed).
pub fn open_log_directory(log_path: &Path) {
    let dir = log_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(windows)]
    {
        let _ = Command::new("explorer").arg(&dir).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(&dir).spawn();
    }
}

/// Starts a new main process with the original arguments (without
/// `--crash-guard <pid>`) for 「重新启动」.
pub fn restart_main_process(args: &[OsString]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("重新启动失败：{error}"))?;
    Command::new(exe)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("重新启动失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::write_crash_metadata;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "rfm-crash-guard-test-{}-{tag}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn parse_guard_args_recognises_guard_mode_and_forwarded_arguments() {
        assert_eq!(parse_guard_args(os(&[])).unwrap(), None);
        assert_eq!(
            parse_guard_args(os(&["--data-dir", r"C:\rfm"])).unwrap(),
            None
        );

        let invocation = parse_guard_args(os(&[
            "--crash-guard",
            "4321",
            "--data-dir",
            r"C:\rfm",
            "--exit-after-ms=2500",
            "--automation-scenario",
            "crash-error",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(invocation.target_pid, 4321);
        assert_eq!(
            invocation.forwarded_args,
            os(&[
                "--data-dir",
                r"C:\rfm",
                "--exit-after-ms=2500",
                "--automation-scenario",
                "crash-error",
            ])
        );
        assert_eq!(invocation.exit_after_ms, Some(2500));

        let equals = parse_guard_args(os(&["--crash-guard=7", "--exit-after-ms", "900"]))
            .unwrap()
            .unwrap();
        assert_eq!(equals.target_pid, 7);
        assert_eq!(equals.exit_after_ms, Some(900));
        assert_eq!(equals.forwarded_args, os(&["--exit-after-ms", "900"]));

        assert!(parse_guard_args(os(&["--crash-guard"])).is_err());
        assert!(parse_guard_args(os(&["--crash-guard", "nope"])).is_err());
        assert!(parse_guard_args(os(&["--crash-guard", "0"])).is_err());
        assert_eq!(
            parse_guard_args(os(&["--crash-guard", "5", "--exit-after-ms", "soon"]))
                .unwrap()
                .unwrap()
                .exit_after_ms,
            None
        );
    }

    #[test]
    fn forwarded_data_dir_matches_the_main_cli() {
        let args = os(&["--data-dir", r"C:\first", r"--data-dir=C:\second"]);
        assert_eq!(forwarded_data_dir(&args), Some(PathBuf::from(r"C:\second")));
        assert_eq!(
            forwarded_data_dir(&os(&[r"--data-dir=C:\only"])),
            Some(PathBuf::from(r"C:\only"))
        );
        assert_eq!(forwarded_data_dir(&os(&["--memory-credentials"])), None);
        assert_eq!(forwarded_data_dir(&os(&["--data-dir"])), None);
    }

    #[test]
    fn exit_codes_classify_and_format() {
        assert!(!is_crash_exit_code(0));
        assert!(is_crash_exit_code(101));
        assert!(is_crash_exit_code(0xC000_0005));
        assert_eq!(format_exit_code(101), "101");
        assert_eq!(format_exit_code(0xC000_0005), "0xC0000005");
        assert_eq!(format_exit_code(0x8000_0001), "0x80000001");
    }

    #[test]
    fn report_uses_matching_panic_metadata_and_cleans_it_up() {
        let dir = temp_dir("panic-report");
        let log_path = dir.join("logs").join("app.log");
        write_crash_metadata(&log_path, 111, "panic", 1_700_000_000).unwrap();
        let report = report_for_exit(
            111,
            101,
            &log_path,
            os(&["--data-dir", r"C:\rfm"]),
            Some(500),
        );
        assert_eq!(report.error_type, "意外错误（UNEXPECTED_ERROR）");
        assert_eq!(report.occurred_at, 1_700_000_000);
        assert_eq!(report.log_path, log_path);
        assert_eq!(report.restart_args, os(&["--data-dir", r"C:\rfm"]));
        assert_eq!(report.exit_after_ms, Some(500));
        assert!(
            !crate::logging::crash_metadata_path(&log_path).exists(),
            "metadata is consumed"
        );
    }

    #[test]
    fn report_falls_back_to_exit_code_for_unmatched_or_missing_metadata() {
        let dir = temp_dir("hard-report");
        let log_path = dir.join("logs").join("app.log");

        // No metadata at all (hard crash).
        let before = SystemClock.now_unix_secs();
        let report = report_for_exit(222, 0xC000_0005, &log_path, Vec::new(), None);
        assert_eq!(report.error_type, "进程异常退出（退出码 0xC0000005）");
        assert!(report.occurred_at >= before);
        assert_eq!(report.log_path, log_path);
        assert_eq!(report.exit_after_ms, None);

        // Metadata from another pid is stale and removed.
        write_crash_metadata(&log_path, 333, "panic", 1_700_000_000).unwrap();
        let report = report_for_exit(222, 101, &log_path, Vec::new(), None);
        assert_eq!(report.error_type, "进程异常退出（退出码 101）");
        assert!(!crate::logging::crash_metadata_path(&log_path).exists());
    }

    #[test]
    fn demo_report_has_the_panic_error_type_and_no_auto_exit() {
        let log_path = PathBuf::from(r"C:\logs\app.log");
        let report = demo_crash_report(&log_path);
        assert_eq!(report.error_type, "意外错误（UNEXPECTED_ERROR）");
        assert_eq!(report.log_path, log_path);
        assert_eq!(report.exit_after_ms, None);
        assert!(report.restart_args.is_empty());
    }
}
