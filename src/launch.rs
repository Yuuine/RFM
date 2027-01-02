//! Launch-time configuration: data paths and automation-only options (M1b).
//!
//! Production paths:
//!
//! ```text
//! %APPDATA%\RemoteFileManager\profiles.json, known_hosts
//! %LOCALAPPDATA%\RemoteFileManager\logs\app.log
//! ```
//!
//! Automation and tests can redirect everything to one directory with
//! `--data-dir <DIR>` (CLI) or the `RFM_DATA_DIR` environment variable, and can
//! replace the Windows Credential Manager with an in-memory store
//! (`--memory-credentials`) so e2e runs never touch the user's real profiles
//! or saved secrets. None of these options is reachable from the UI.

use std::path::{Path, PathBuf};

use crate::config::{
    ConfigProblem, LOG_FILE_NAME, PROFILES_FILE_NAME, PathError, ProfileStore, SETTINGS_FILE_NAME,
    SettingsStore, default_known_hosts_path, default_log_path, default_profiles_path,
    default_settings_path,
};

/// Environment variable equivalent to `--data-dir <DIR>` (automation only).
pub const DATA_DIR_ENV: &str = "RFM_DATA_DIR";
/// `known_hosts` file name inside the data directory (IA §3.8).
pub const KNOWN_HOSTS_FILE_NAME: &str = "known_hosts";

/// Resolved application data paths (all injected into the store and engine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// Roaming data directory (`profiles.json`, `known_hosts`).
    pub data_dir: PathBuf,
    /// Connection profiles file.
    pub profiles_path: PathBuf,
    /// User interface preferences file.
    pub settings_path: PathBuf,
    /// Application-managed OpenSSH-compatible `known_hosts`.
    pub known_hosts_path: PathBuf,
    /// Application log file.
    pub log_path: PathBuf,
}

impl AppPaths {
    /// Resolves the paths: an override directory (from `--data-dir` /
    /// `RFM_DATA_DIR`) holds every file, otherwise the production layout from
    /// `crate::config::paths` is used.
    pub fn resolve(data_dir_override: Option<&Path>) -> Result<Self, PathError> {
        match data_dir_override {
            Some(dir) => Ok(Self::under(dir)),
            None => {
                let profiles_path = default_profiles_path()?;
                let data_dir = profiles_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                Ok(Self {
                    data_dir,
                    profiles_path,
                    settings_path: default_settings_path()?,
                    known_hosts_path: default_known_hosts_path()?,
                    log_path: default_log_path()?,
                })
            }
        }
    }

    /// Layout under an explicit data directory: `<dir>/profiles.json`,
    /// `<dir>/known_hosts`, `<dir>/logs/app.log`.
    pub fn under(dir: &Path) -> Self {
        Self {
            data_dir: dir.to_path_buf(),
            profiles_path: dir.join(PROFILES_FILE_NAME),
            settings_path: dir.join(SETTINGS_FILE_NAME),
            known_hosts_path: dir.join(KNOWN_HOSTS_FILE_NAME),
            log_path: dir.join("logs").join(LOG_FILE_NAME),
        }
    }
}

/// Read-only startup check for `profiles.json` and `settings.json` (M4-3).
///
/// Returns every unreadable, corrupt or unsupported file (profiles first,
/// then settings) with the backup path preview. Missing files are normal and
/// never reported; nothing is modified here.
pub fn startup_config_problems(paths: &AppPaths, unix_secs: u64) -> Vec<ConfigProblem> {
    let mut problems = Vec::new();
    if let Some(problem) = ProfileStore::inspect(&paths.profiles_path, unix_secs) {
        problems.push(problem);
    }
    if let Some(problem) = SettingsStore::inspect(&paths.settings_path, unix_secs) {
        problems.push(problem);
    }
    problems
}

/// Reads the automation-only data directory override from the environment.
pub fn env_data_dir() -> Option<PathBuf> {
    std::env::var_os(DATA_DIR_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Automation-only UI scenarios (`--automation-scenario <NAME>`).
///
/// They feed the same UI state / event handlers that real connections use,
/// without a network peer, so screenshots and visual checks can cover states
/// that need an SSH server (host-key prompts, connected shell, toast styles).
/// Normal launches never set a scenario and the UI never exposes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationScenario {
    /// Open the new-connection dialog pre-filled with password auth.
    DialogPassword,
    /// Open the new-connection dialog pre-filled with private-key auth.
    DialogPrivateKey,
    /// Open the new-connection dialog and trigger field validation errors.
    DialogErrors,
    /// Show the first-contact host key confirmation dialog.
    HostKeyUnknown,
    /// Show the changed host key warning dialog.
    HostKeyChanged,
    /// Show the connected remote-view shell.
    Connected,
    /// Show one toast of each kind (success / info / warning / error).
    Toasts,
    /// Connected remote view with an empty directory.
    RemoteEmpty,
    /// Connected remote view showing a permission-denied error state.
    RemoteError,
    /// Connected remote view with a filter that matches nothing.
    RemoteFilterEmpty,
    /// Connected remote view with the delete-confirmation modal open.
    RemoteDeleteConfirm,
    /// Connected remote view with a row context menu open.
    RemoteFileMenu,
    /// Connected remote view with the blank-area context menu open.
    RemoteBlankMenu,
    /// Connected remote view with a current-directory search query typed.
    RemoteFilter,
    /// Connected remote view showing recursive search results with matches.
    RemoteSearch,
    /// Connected remote view with the clipboard-paste confirmation open.
    PasteConfirm,
    /// Connected remote view with the toolbar's `新建 ▾` dropdown open.
    NewMenu,
    /// Connected remote view with the global settings dialog open.
    Settings,
    /// Settings → 外观 with the monospace font picker modal open.
    FontPicker,
    /// Settings → 关于与更新 showing an available in-app update.
    UpdateAvailable,
    /// What's-new highlights page for the current release.
    WhatsNew,
    /// What's-new page with no release notes (compact empty state).
    WhatsNewEmpty,
    /// Connected remote view with inline rename active on a row.
    RemoteRename,
    /// Connected remote view with the log console drawer open.
    LogConsole,
    /// Three tabs: a home tab, an active connected tab and a connecting tab.
    Tabs,
    /// Connected remote tab with the close-tab confirmation open (running
    /// remote consoles).
    ConsoleCloseConfirm,
    /// Connected remote tab with the path-bar console command completion bar
    /// open (`cm` typed).
    ConsoleSuggest,
    /// Connected remote view with the shared drawer transfer page open.
    TransferPanel,
    /// Connected remote view with a long breadcrumb path, symlink rows, the
    /// details panel open and an active transfer job in the sidebar.
    RemoteFixtures,
    /// Connected remote view with the conflict dialog (design 07) open.
    TransferConflict,
    /// Connected remote view with automatic reconnect in its first attempt.
    Reconnecting,
    /// Connected remote view reconnecting after repeated failures.
    ReconnectFailed,
    /// Standalone startup recovery window (design 15) with a demo problem.
    StartupRecovery,
    /// Main window rendering the crash error page (design 14) without crashing.
    CrashError,
}

impl AutomationScenario {
    /// Every accepted scenario name, in help-text order.
    pub const NAMES: [&'static str; 34] = [
        "dialog-password",
        "dialog-privatekey",
        "dialog-errors",
        "hostkey-unknown",
        "hostkey-changed",
        "connected",
        "toasts",
        "remote-empty",
        "remote-error",
        "remote-filter",
        "remote-filter-empty",
        "remote-delete-confirm",
        "remote-file-menu",
        "remote-blank-menu",
        "remote-search",
        "paste-confirm",
        "new-menu",
        "settings",
        "font-picker",
        "update-available",
        "whats-new",
        "whats-new-empty",
        "remote-rename",
        "log-console",
        "tabs",
        "console-close-confirm",
        "console-suggest",
        "transfer-panel",
        "remote-fixtures",
        "transfer-conflict",
        "reconnecting",
        "reconnect-failed",
        "startup-recovery",
        "crash-error",
    ];

    /// Parses a scenario name from the command line.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "dialog-password" => Some(Self::DialogPassword),
            "dialog-privatekey" => Some(Self::DialogPrivateKey),
            "dialog-errors" => Some(Self::DialogErrors),
            "hostkey-unknown" => Some(Self::HostKeyUnknown),
            "hostkey-changed" => Some(Self::HostKeyChanged),
            "connected" => Some(Self::Connected),
            "toasts" => Some(Self::Toasts),
            "remote-empty" => Some(Self::RemoteEmpty),
            "remote-error" => Some(Self::RemoteError),
            "remote-filter" => Some(Self::RemoteFilter),
            "remote-filter-empty" => Some(Self::RemoteFilterEmpty),
            "remote-delete-confirm" => Some(Self::RemoteDeleteConfirm),
            "remote-file-menu" => Some(Self::RemoteFileMenu),
            "remote-blank-menu" => Some(Self::RemoteBlankMenu),
            "remote-search" => Some(Self::RemoteSearch),
            "paste-confirm" => Some(Self::PasteConfirm),
            "new-menu" => Some(Self::NewMenu),
            "settings" => Some(Self::Settings),
            "font-picker" => Some(Self::FontPicker),
            "update-available" => Some(Self::UpdateAvailable),
            "whats-new" => Some(Self::WhatsNew),
            "whats-new-empty" => Some(Self::WhatsNewEmpty),
            "remote-rename" => Some(Self::RemoteRename),
            "log-console" => Some(Self::LogConsole),
            "tabs" => Some(Self::Tabs),
            "console-close-confirm" => Some(Self::ConsoleCloseConfirm),
            "console-suggest" => Some(Self::ConsoleSuggest),
            "transfer-panel" => Some(Self::TransferPanel),
            "remote-fixtures" => Some(Self::RemoteFixtures),
            "transfer-conflict" => Some(Self::TransferConflict),
            "reconnecting" => Some(Self::Reconnecting),
            "reconnect-failed" => Some(Self::ReconnectFailed),
            "startup-recovery" => Some(Self::StartupRecovery),
            "crash-error" => Some(Self::CrashError),
            _ => None,
        }
    }

    /// Canonical scenario name (test oracle: NAMES and key() agree).
    #[cfg(test)]
    pub fn key(self) -> &'static str {
        match self {
            Self::DialogPassword => "dialog-password",
            Self::DialogPrivateKey => "dialog-privatekey",
            Self::DialogErrors => "dialog-errors",
            Self::HostKeyUnknown => "hostkey-unknown",
            Self::HostKeyChanged => "hostkey-changed",
            Self::Connected => "connected",
            Self::Toasts => "toasts",
            Self::RemoteEmpty => "remote-empty",
            Self::RemoteError => "remote-error",
            Self::RemoteFilter => "remote-filter",
            Self::RemoteFilterEmpty => "remote-filter-empty",
            Self::RemoteDeleteConfirm => "remote-delete-confirm",
            Self::RemoteFileMenu => "remote-file-menu",
            Self::RemoteBlankMenu => "remote-blank-menu",
            Self::RemoteSearch => "remote-search",
            Self::PasteConfirm => "paste-confirm",
            Self::NewMenu => "new-menu",
            Self::Settings => "settings",
            Self::FontPicker => "font-picker",
            Self::UpdateAvailable => "update-available",
            Self::WhatsNew => "whats-new",
            Self::WhatsNewEmpty => "whats-new-empty",
            Self::RemoteRename => "remote-rename",
            Self::LogConsole => "log-console",
            Self::Tabs => "tabs",
            Self::ConsoleCloseConfirm => "console-close-confirm",
            Self::ConsoleSuggest => "console-suggest",
            Self::TransferPanel => "transfer-panel",
            Self::RemoteFixtures => "remote-fixtures",
            Self::TransferConflict => "transfer-conflict",
            Self::Reconnecting => "reconnecting",
            Self::ReconnectFailed => "reconnect-failed",
            Self::StartupRecovery => "startup-recovery",
            Self::CrashError => "crash-error",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_data_dir_holds_every_file() {
        let dir = Path::new(r"C:\rfm-test-data");
        let paths = AppPaths::resolve(Some(dir)).unwrap();
        assert_eq!(paths.data_dir, dir);
        assert_eq!(paths.profiles_path, dir.join("profiles.json"));
        assert_eq!(paths.settings_path, dir.join("settings.json"));
        assert_eq!(paths.known_hosts_path, dir.join("known_hosts"));
        assert_eq!(paths.log_path, dir.join("logs").join("app.log"));
        assert_eq!(AppPaths::under(dir), paths);
    }

    #[test]
    fn default_layout_uses_the_production_directories() {
        let paths = AppPaths::resolve(None).unwrap();
        assert_eq!(paths.profiles_path, default_profiles_path().unwrap());
        assert_eq!(paths.settings_path, default_settings_path().unwrap());
        assert_eq!(paths.known_hosts_path, default_known_hosts_path().unwrap());
        assert_eq!(paths.log_path, default_log_path().unwrap());
        assert_eq!(
            paths.profiles_path.parent(),
            Some(paths.data_dir.as_path()),
            "profiles.json and known_hosts share the data directory"
        );
        assert_eq!(
            paths.known_hosts_path.parent(),
            Some(paths.data_dir.as_path())
        );
        assert_eq!(paths.settings_path.parent(), Some(paths.data_dir.as_path()));
    }

    #[test]
    fn automation_scenarios_roundtrip_through_their_names() {
        for name in AutomationScenario::NAMES {
            let scenario = AutomationScenario::parse(name).expect(name);
            assert_eq!(scenario.key(), name);
        }
        assert_eq!(AutomationScenario::NAMES.len(), 34);
        assert!(AutomationScenario::parse("nope").is_none());
        assert!(AutomationScenario::parse("").is_none());
    }

    #[test]
    fn startup_config_problems_lists_corrupt_files_and_skips_missing_or_valid_ones() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("rfm-launch-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::under(&dir);
        assert!(startup_config_problems(&paths, 1_700_000_000).is_empty());

        fs::write(&paths.profiles_path, b"{bad").unwrap();
        let problems = startup_config_problems(&paths, 1_700_000_000);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].path, paths.profiles_path);
        assert_eq!(problems[0].backup_path, dir.join("profiles.json.bak"));

        fs::write(&paths.settings_path, b"also bad").unwrap();
        let problems = startup_config_problems(&paths, 1_700_000_000);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0].path, paths.profiles_path);
        assert_eq!(problems[1].path, paths.settings_path);
        assert_eq!(problems[1].backup_path, dir.join("settings.json.bak"));

        // Validation never modifies the files.
        assert_eq!(fs::read(&paths.profiles_path).unwrap(), b"{bad");
        assert_eq!(fs::read(&paths.settings_path).unwrap(), b"also bad");
        assert!(!dir.join("profiles.json.bak").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
