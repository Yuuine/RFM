//! Application data directory layout (IA §3.8, US-101 AC3, US-605 AC4).
//!
//! Production paths come from `APPDATA` / `LOCALAPPDATA` with a `USERPROFILE`
//! fallback; every path can also be passed in explicitly (tests, or a future
//! portable mode). Nothing here touches the user's `~/.ssh` directory.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// Release directory name under `%APPDATA%` / `%LOCALAPPDATA%`.
pub const APP_DIR_NAME: &str = "RemoteFileManager";
/// Debug-build directory name, kept separate from the installed app so
/// development runs never share profiles/settings/logs with the release app.
pub const DEV_APP_DIR_NAME: &str = "RemoteFileManager-dev";

/// Directory name for the current build: `RemoteFileManager-dev` in debug
/// builds and `RemoteFileManager` in release builds.
pub fn app_dir_name() -> &'static str {
    if cfg!(debug_assertions) {
        DEV_APP_DIR_NAME
    } else {
        APP_DIR_NAME
    }
}
/// Connection profiles (no passwords or passphrases).
pub const PROFILES_FILE_NAME: &str = "profiles.json";
/// Backup created when `profiles.json` cannot be read or parsed.
pub const PROFILES_BACKUP_FILE_NAME: &str = "profiles.json.bak";
/// User interface preferences (sorting, hidden files, column widths, …).
pub const SETTINGS_FILE_NAME: &str = "settings.json";
/// Backup created when `settings.json` cannot be read or parsed.
pub const SETTINGS_BACKUP_FILE_NAME: &str = "settings.json.bak";
/// Application log file name (inside `<local app data>\RemoteFileManager\logs`).
pub const LOG_FILE_NAME: &str = "app.log";

/// Why a default path could not be determined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// Neither `APPDATA` nor `USERPROFILE` is set.
    DataDirectoryUnavailable,
    /// Neither `LOCALAPPDATA` nor `USERPROFILE` is set.
    LocalDataDirectoryUnavailable,
}

impl PathError {
    /// User-facing (Simplified Chinese) message.
    pub fn user_message(&self) -> &'static str {
        match self {
            PathError::DataDirectoryUnavailable => "无法确定应用数据目录（APPDATA 未设置）",
            PathError::LocalDataDirectoryUnavailable => {
                "无法确定应用本地数据目录（LOCALAPPDATA 未设置）"
            }
        }
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.user_message())
    }
}

impl std::error::Error for PathError {}

fn resolve_data_dir_with_name(
    appdata: Option<&Path>,
    user_profile: Option<&Path>,
    dir_name: &str,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = appdata.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(dir.join(dir_name));
    }
    if let Some(profile) = user_profile.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(profile.join("AppData").join("Roaming").join(dir_name));
    }
    Err(PathError::DataDirectoryUnavailable)
}

/// Resolves `%APPDATA%\RemoteFileManager` from explicit environment values
/// (release directory name; [`default_data_dir`] applies the build suffix).
pub fn resolve_data_dir(
    appdata: Option<&Path>,
    user_profile: Option<&Path>,
) -> Result<PathBuf, PathError> {
    resolve_data_dir_with_name(appdata, user_profile, APP_DIR_NAME)
}

fn resolve_local_data_dir_with_name(
    local_appdata: Option<&Path>,
    user_profile: Option<&Path>,
    dir_name: &str,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = local_appdata.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(dir.join(dir_name));
    }
    if let Some(profile) = user_profile.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(profile.join("AppData").join("Local").join(dir_name));
    }
    Err(PathError::LocalDataDirectoryUnavailable)
}

/// Resolves `%LOCALAPPDATA%\RemoteFileManager` from explicit environment
/// values (release directory name; [`default_local_data_dir`] applies the
/// build suffix).
pub fn resolve_local_data_dir(
    local_appdata: Option<&Path>,
    user_profile: Option<&Path>,
) -> Result<PathBuf, PathError> {
    resolve_local_data_dir_with_name(local_appdata, user_profile, APP_DIR_NAME)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value: &OsString| !value.is_empty())
        .map(PathBuf::from)
}

fn env_appdata() -> Option<PathBuf> {
    env_path("APPDATA")
}

fn env_local_appdata() -> Option<PathBuf> {
    env_path("LOCALAPPDATA")
}

fn env_user_profile() -> Option<PathBuf> {
    env_path("USERPROFILE")
}

/// Default data directory: `%APPDATA%\RemoteFileManager` in release builds,
/// `%APPDATA%\RemoteFileManager-dev` in debug builds (fallback under the
/// user profile when `APPDATA` is unset).
pub fn default_data_dir() -> Result<PathBuf, PathError> {
    let appdata = env_appdata();
    let profile = env_user_profile();
    resolve_data_dir_with_name(appdata.as_deref(), profile.as_deref(), app_dir_name())
}

/// Default local data directory: `%LOCALAPPDATA%\RemoteFileManager` in
/// release builds, `%LOCALAPPDATA%\RemoteFileManager-dev` in debug builds.
pub fn default_local_data_dir() -> Result<PathBuf, PathError> {
    let local = env_local_appdata();
    let profile = env_user_profile();
    resolve_local_data_dir_with_name(local.as_deref(), profile.as_deref(), app_dir_name())
}

/// `%APPDATA%\RemoteFileManager\profiles.json`.
pub fn default_profiles_path() -> Result<PathBuf, PathError> {
    default_data_dir().map(|dir| dir.join(PROFILES_FILE_NAME))
}

/// `%APPDATA%\RemoteFileManager\known_hosts`.
pub fn default_known_hosts_path() -> Result<PathBuf, PathError> {
    default_data_dir().map(|dir| dir.join("known_hosts"))
}

/// `%APPDATA%\RemoteFileManager\settings.json`.
pub fn default_settings_path() -> Result<PathBuf, PathError> {
    default_data_dir().map(|dir| dir.join(SETTINGS_FILE_NAME))
}

/// `%LOCALAPPDATA%\RemoteFileManager\logs`.
pub fn logs_dir() -> Result<PathBuf, PathError> {
    default_local_data_dir().map(|dir| dir.join("logs"))
}

/// `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`.
pub fn default_log_path() -> Result<PathBuf, PathError> {
    logs_dir().map(|dir| dir.join(LOG_FILE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_prefers_appdata() {
        let dir = resolve_data_dir(
            Some(Path::new(r"C:\Users\demo\AppData\Roaming")),
            Some(Path::new(r"C:\Users\demo")),
        )
        .unwrap();
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\demo\AppData\Roaming").join("RemoteFileManager")
        );
    }

    #[test]
    fn data_dir_falls_back_to_user_profile() {
        let dir = resolve_data_dir(None, Some(Path::new(r"C:\Users\demo"))).unwrap();
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\demo")
                .join("AppData")
                .join("Roaming")
                .join("RemoteFileManager")
        );
        let empty =
            resolve_data_dir(Some(Path::new("")), Some(Path::new(r"C:\Users\demo"))).unwrap();
        assert_eq!(dir, empty);
    }

    #[test]
    fn data_dir_reports_missing_environment() {
        assert_eq!(
            resolve_data_dir(None, None).unwrap_err(),
            PathError::DataDirectoryUnavailable
        );
        assert_eq!(
            resolve_data_dir(Some(Path::new("")), Some(Path::new(""))).unwrap_err(),
            PathError::DataDirectoryUnavailable
        );
        assert!(
            PathError::DataDirectoryUnavailable
                .user_message()
                .contains("APPDATA")
        );
    }

    #[test]
    fn local_data_dir_prefers_local_appdata_then_falls_back() {
        let dir = resolve_local_data_dir(
            Some(Path::new(r"C:\Users\demo\AppData\Local")),
            Some(Path::new(r"C:\Users\demo")),
        )
        .unwrap();
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\demo\AppData\Local").join("RemoteFileManager")
        );

        let fallback = resolve_local_data_dir(None, Some(Path::new(r"C:\Users\demo"))).unwrap();
        assert_eq!(
            fallback,
            PathBuf::from(r"C:\Users\demo")
                .join("AppData")
                .join("Local")
                .join("RemoteFileManager")
        );
        assert_eq!(
            resolve_local_data_dir(None, None).unwrap_err(),
            PathError::LocalDataDirectoryUnavailable
        );
    }

    #[test]
    fn default_paths_have_the_documented_layout() {
        // The test environment is Windows, so APPDATA/LOCALAPPDATA are set.
        let profiles = default_profiles_path().unwrap();
        assert_eq!(profiles.file_name().unwrap(), "profiles.json");
        assert_eq!(
            profiles.parent().unwrap().file_name().unwrap(),
            app_dir_name()
        );

        let known_hosts = default_known_hosts_path().unwrap();
        assert_eq!(known_hosts.file_name().unwrap(), "known_hosts");
        assert_eq!(
            known_hosts.parent().unwrap(),
            profiles.parent().unwrap(),
            "known_hosts and profiles.json share the data directory"
        );

        let settings = default_settings_path().unwrap();
        assert_eq!(settings.file_name().unwrap(), "settings.json");
        assert_eq!(
            settings.parent().unwrap(),
            profiles.parent().unwrap(),
            "settings.json and profiles.json share the data directory"
        );

        let log = default_log_path().unwrap();
        assert_eq!(log.file_name().unwrap(), "app.log");
        assert_eq!(log.parent().unwrap().file_name().unwrap(), "logs");
        assert_eq!(logs_dir().unwrap(), log.parent().unwrap());
        assert_eq!(
            log.parent().unwrap().parent().unwrap().file_name().unwrap(),
            app_dir_name()
        );
    }
    #[test]
    fn build_directory_name_isolates_debug_from_release() {
        assert_eq!(APP_DIR_NAME, "RemoteFileManager");
        assert_eq!(DEV_APP_DIR_NAME, "RemoteFileManager-dev");
        let expected = if cfg!(debug_assertions) {
            DEV_APP_DIR_NAME
        } else {
            APP_DIR_NAME
        };
        assert_eq!(app_dir_name(), expected);
    }
}
