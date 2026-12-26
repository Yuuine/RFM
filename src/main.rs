//! RFM (Remote File Manager) — application entry point (M1b connection loop).
//!
//! Bootstraps the RFM Light theme (Spike S-3 cold-start path), opens the
//! profile store and the SSH engine on the resolved data paths and shows the
//! single main window (`app::AppShell`): home list, connection dialog,
//! host-key prompts, toasts and the remote-view shell.
//!
//! CLI (automation / testing only, not shown in the UI):
//!   RFM [--exit-after-ms <MS>]
//!   RFM [--data-dir <DIR>] [--memory-credentials]
//!       [--automation-scenario <NAME>]
//!   RFM --version | --help

mod app;
mod assets;
// M1b uses the stores from the UI; a few helpers stay public for later
// milestones/tests, so the shared modules keep their dead-code allowance.
#[allow(dead_code)]
mod config;
mod crash_guard;
#[allow(dead_code)]
mod credentials;
mod launch;
#[allow(dead_code)]
mod logging;
#[allow(dead_code)]
mod sftp;
#[allow(dead_code)]
mod ssh;
mod theme;
#[allow(dead_code)]
mod transfer;
mod ui;

use std::ffi::OsString;
use std::path::PathBuf;

use gpui_kit::*;

use app::{AppServices, AppShell};
use config::ConfigProblem;
use launch::{AppPaths, AutomationScenario};
use theme::APP_NAME;
use ui::recovery::{RecoveryLaunch, RecoveryView, recovery_window_options};

const USAGE: &str = "\
usage: RFM [OPTIONS]

Options:
  --exit-after-ms <MS>        Quit automatically MS milliseconds after startup
                              (automation smoke tests and screenshots)
  --data-dir <DIR>            Automation/testing only: read and write
                              profiles.json, known_hosts and logs under DIR
                              (also RFM_DATA_DIR)
  --memory-credentials        Automation/testing only: keep saved passwords and
                              passphrases in memory instead of the Windows
                              Credential Manager
  --automation-scenario <NAME>
                              Automation/screenshots only: drive the UI into a
                              built-in demo state without a server (one of:
                              dialog-password, dialog-privatekey, dialog-errors,
                              hostkey-unknown, hostkey-changed, connected,
                              toasts, remote-*, new-menu, settings, log-console,
                              tabs, transfer-panel, transfer-conflict, reconnecting,
                              reconnect-failed, startup-recovery, crash-error)
  -V, --version               Print the version and exit
  -h, --help                  Print this help and exit";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CliOptions {
    /// Automation only: quit this many milliseconds after the window opens.
    exit_after_ms: Option<u64>,
    /// Automation only: redirect every data file under this directory.
    data_dir: Option<PathBuf>,
    /// Automation only: use the in-memory credential store.
    memory_credentials: bool,
    /// Automation only: pre-drive the UI into a built-in demo state.
    scenario: Option<AutomationScenario>,
}

enum Command {
    Run(CliOptions),
    ShowVersion,
    ShowHelp,
}

/// Parses the command line without touching the process environment, so the
/// argument handling is covered by unit tests.
fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut options = CliOptions::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--exit-after-ms=") {
            options.exit_after_ms = Some(parse_ms(value)?);
            continue;
        }
        if let Some(value) = arg.strip_prefix("--data-dir=") {
            options.data_dir = Some(parse_data_dir(value)?);
            continue;
        }
        if let Some(value) = arg.strip_prefix("--automation-scenario=") {
            options.scenario = Some(parse_scenario(value)?);
            continue;
        }
        match arg.as_str() {
            "--exit-after-ms" => {
                let value = args
                    .next()
                    .ok_or("--exit-after-ms requires a value (milliseconds)")?;
                options.exit_after_ms = Some(parse_ms(&value)?);
            }
            "--data-dir" => {
                let value = args.next().ok_or("--data-dir requires a directory path")?;
                options.data_dir = Some(parse_data_dir(&value)?);
            }
            "--memory-credentials" => options.memory_credentials = true,
            "--automation-scenario" => {
                let value = args
                    .next()
                    .ok_or("--automation-scenario requires a scenario name")?;
                options.scenario = Some(parse_scenario(&value)?);
            }
            "-V" | "--version" => return Ok(Command::ShowVersion),
            "-h" | "--help" => return Ok(Command::ShowHelp),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Command::Run(options))
}

fn parse_ms(value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid --exit-after-ms value: {value}"))
}

fn parse_data_dir(value: &str) -> Result<PathBuf, String> {
    if value.trim().is_empty() {
        return Err("--data-dir requires a non-empty directory path".to_string());
    }
    Ok(PathBuf::from(value))
}

fn parse_scenario(value: &str) -> Result<AutomationScenario, String> {
    AutomationScenario::parse(value).ok_or_else(|| {
        format!(
            "invalid --automation-scenario value: {value} (expected one of: {})",
            AutomationScenario::NAMES.join(", ")
        )
    })
}

/// The only user-visible version string: product name plus the Cargo package
/// version. `env!("CARGO_PKG_VERSION")` reads `version` from Cargo.toml, the
/// single source of truth; never hard-code a version elsewhere.
fn version_line() -> String {
    format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"))
}

fn main() {
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match crash_guard::parse_guard_args(raw_args.clone()) {
        Ok(Some(invocation)) => {
            run_crash_guard(invocation);
            return;
        }
        Ok(None) => {}
        Err(message) => {
            eprintln!("error: {message}");
            std::process::exit(2);
        }
    }
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Command::ShowVersion) => {
            println!("{}", version_line());
            return;
        }
        Ok(Command::ShowHelp) => {
            println!("{USAGE}");
            return;
        }
        Ok(Command::Run(options)) => options,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };

    // Data paths: production layout from `crate::config::paths`, or the
    // automation override (`--data-dir` beats `RFM_DATA_DIR`).
    let data_dir_override = options.data_dir.clone().or_else(launch::env_data_dir);
    let paths = match AppPaths::resolve(data_dir_override.as_deref()) {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    let exit_after_ms = options.exit_after_ms;
    let memory_credentials = options.memory_credentials;
    let scenario = options.scenario;

    // Read-only startup validation (M4-3): corrupt/unreadable config files are
    // never modified here; the recovery window asks the user first.
    let unix_secs = config::system_clock().now_unix_secs();
    let problems: Vec<ConfigProblem> = match scenario {
        Some(AutomationScenario::StartupRecovery) => {
            // Demo problem for screenshots (design 15 path style); no real
            // files are inspected or touched.
            vec![ConfigProblem::preview(
                PathBuf::from(r"%APPDATA%\RemoteFileManager\profiles.json"),
                unix_secs,
            )]
        }
        Some(AutomationScenario::CrashError) => Vec::new(),
        _ => launch::startup_config_problems(&paths, unix_secs),
    };

    // Profile store + credential store + SSH engine (no network yet). When
    // the recovery window is shown these are opened only after confirmation.
    let services = if problems.is_empty() {
        match AppServices::open(&paths, memory_credentials) {
            Ok(services) => Some(services),
            Err(message) => {
                eprintln!("error: {message}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };

    if let Some(services) = &services {
        crash_guard::spawn_guard_logged(services.log(), &raw_args);
    }
    let window_geometry = services
        .as_ref()
        .and_then(|services| services.window_geometry());

    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            init_gpui(cx);
            if let Some(services) = services {
                let window_options = app::window_options_with_geometry(cx, window_geometry);
                gpui_kit::open_window(window_options, cx, move |window, cx| {
                    cx.new(|cx| AppShell::new(window, cx, services, exit_after_ms, scenario, false))
                })
                .detach_and_log_err(cx);
            } else {
                let window_options = recovery_window_options(cx, problems.len());
                gpui_kit::open_window(window_options, cx, move |window, cx| {
                    cx.new(|cx| {
                        RecoveryView::new(
                            window,
                            cx,
                            RecoveryLaunch {
                                problems,
                                paths,
                                memory_credentials,
                                exit_after_ms,
                                scenario,
                                forwarded_args: raw_args,
                            },
                        )
                    })
                })
                .detach_and_log_err(cx);
            }
        });
}

/// Hidden `--crash-guard <pid>` mode: wait for the main process without
/// loading GPUI; exit silently on a normal exit (code 0) or when the process
/// cannot be opened; show the full-window error page on a crash.
fn run_crash_guard(invocation: crash_guard::GuardInvocation) {
    let Some(exit_code) = crash_guard::wait_for_process(invocation.target_pid) else {
        return;
    };
    if !crash_guard::is_crash_exit_code(exit_code) {
        return;
    }
    let override_dir =
        crash_guard::forwarded_data_dir(&invocation.forwarded_args).or_else(launch::env_data_dir);
    let log_path = AppPaths::resolve(override_dir.as_deref())
        .map(|paths| paths.log_path)
        .unwrap_or_else(|_| {
            config::default_log_path().unwrap_or_else(|_| PathBuf::from("app.log"))
        });
    let report = crash_guard::report_for_exit(
        invocation.target_pid,
        exit_code,
        &log_path,
        invocation.forwarded_args,
        invocation.exit_after_ms,
    );
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            init_gpui(cx);
            let window_options = app::window_options(cx);
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                cx.new(|cx| ui::crash::CrashView::new(window, cx, report))
            })
            .detach_and_log_err(cx);
        });
}

/// Cold-start UI bootstrap shared by the main and recovery windows: probe
/// fonts before `gpui_kit::init`, pre-seed the global Theme with explicit
/// families (skips the library's ~0.3 s missing-font probe), then apply the
/// embedded RFM Light palette.
fn init_gpui(cx: &mut App) {
    let fonts = theme::probe_fonts(cx);
    theme::preseed_theme(cx, &fonts);
    gpui_kit::init(cx);
    let theme_info = theme::apply_rfm_theme(cx, &fonts);
    if !theme_info.loaded {
        let error = theme_info.error.as_deref().unwrap_or("unknown error");
        eprintln!(
            "warning: RFM Light theme was not loaded ({error}); using the default light theme"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{APP_NAME, AutomationScenario, CliOptions, Command, parse_args, version_line};
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    fn run_options(list: &[&str]) -> CliOptions {
        match parse_args(args(list)) {
            Ok(Command::Run(options)) => options,
            Ok(_) => panic!("expected Command::Run for {list:?}"),
            Err(error) => panic!("unexpected error for {list:?}: {error}"),
        }
    }

    #[test]
    fn no_arguments_runs_the_app_without_the_smoke_timer() {
        assert_eq!(run_options(&[]), CliOptions::default());
    }

    #[test]
    fn exit_after_ms_accepts_separate_and_equals_forms() {
        assert_eq!(
            run_options(&["--exit-after-ms", "2500"]).exit_after_ms,
            Some(2500)
        );
        assert_eq!(
            run_options(&["--exit-after-ms=2500"]).exit_after_ms,
            Some(2500)
        );
        assert_eq!(
            run_options(&["--exit-after-ms", "0"]).exit_after_ms,
            Some(0)
        );
    }

    #[test]
    fn version_and_help_are_recognised() {
        assert!(matches!(
            parse_args(args(&["--version"])),
            Ok(Command::ShowVersion)
        ));
        assert!(matches!(
            parse_args(args(&["-V"])),
            Ok(Command::ShowVersion)
        ));
        assert!(matches!(
            parse_args(args(&["--help"])),
            Ok(Command::ShowHelp)
        ));
        assert!(matches!(parse_args(args(&["-h"])), Ok(Command::ShowHelp)));
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        assert!(parse_args(args(&["--exit-after-ms"])).is_err());
        assert!(parse_args(args(&["--exit-after-ms", "soon"])).is_err());
        assert!(parse_args(args(&["--exit-after-ms=-1"])).is_err());
        assert!(parse_args(args(&["--exit-after-ms="])).is_err());
        assert!(parse_args(args(&["remote-host"])).is_err());
    }

    #[test]
    fn data_dir_accepts_separate_and_equals_forms() {
        assert_eq!(
            run_options(&["--data-dir", r"C:\temp\rfm"]).data_dir,
            Some(PathBuf::from(r"C:\temp\rfm"))
        );
        assert_eq!(
            run_options(&["--data-dir=/tmp/rfm"]).data_dir,
            Some(PathBuf::from("/tmp/rfm"))
        );
        assert!(parse_args(args(&["--data-dir", ""])).is_err());
        assert!(parse_args(args(&["--data-dir"])).is_err());
    }

    #[test]
    fn memory_credentials_is_a_flag() {
        assert!(run_options(&["--memory-credentials"]).memory_credentials);
        assert!(!run_options(&[]).memory_credentials);
    }

    #[test]
    fn automation_scenarios_accept_every_documented_name() {
        for name in AutomationScenario::NAMES {
            assert_eq!(
                run_options(&["--automation-scenario", name]).scenario,
                Some(AutomationScenario::parse(name).expect("documented scenario parses"))
            );
            assert_eq!(
                run_options(&[&format!("--automation-scenario={name}")]).scenario,
                Some(AutomationScenario::parse(name).expect("documented scenario parses"))
            );
        }
        let error = match parse_args(args(&["--automation-scenario", "nope"])) {
            Err(error) => error,
            other => panic!("expected an error, got {}", other.is_ok()),
        };
        assert!(error.contains("dialog-password"), "{error}");
        assert!(parse_args(args(&["--automation-scenario"])).is_err());
    }

    #[test]
    fn version_line_uses_the_cargo_package_version() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(version_line(), format!("{APP_NAME} {version}"));
        // The product version starts at 0 (MVP); bump it in Cargo.toml only.
        assert!(
            version.starts_with("0."),
            "version {version} should stay on 0.x"
        );
    }
}
