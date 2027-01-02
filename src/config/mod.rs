//! Connection profile storage (M1a).
//!
//! Layout under `%APPDATA%\RemoteFileManager\` (US-101 AC3, IA §3.8):
//!
//! ```text
//! %APPDATA%\RemoteFileManager\
//! ├─ profiles.json   # profiles (name, host, port, username, auth, key path,
//! │                  # remember flags, last_used_at); NEVER passwords,
//! │                  # passphrases or private key material
//! └─ known_hosts     # OpenSSH-compatible host keys (see `ssh::known_hosts`)
//! ```
//!
//! Everything is injectable for tests: [`ProfileStore::open`] takes the file
//! path, a [`CredentialStore`](crate::credentials::CredentialStore) and a
//! [`Clock`]; paths are computed by the `paths` submodule and never read the
//! user's `~/.ssh`.

mod paths;
mod profile;
mod settings;
mod store;

#[allow(unused_imports)] // re-exported for the UI layer (M1b); unused until then
pub use paths::{
    APP_DIR_NAME, DEV_APP_DIR_NAME, LOG_FILE_NAME, PROFILES_BACKUP_FILE_NAME, PROFILES_FILE_NAME,
    PathError, SETTINGS_BACKUP_FILE_NAME, SETTINGS_FILE_NAME, app_dir_name, default_data_dir,
    default_known_hosts_path, default_local_data_dir, default_log_path, default_profiles_path,
    default_settings_path, logs_dir, resolve_data_dir, resolve_local_data_dir,
};
#[allow(unused_imports)] // re-exported for the UI layer (M1b); unused until then
pub use profile::{
    AuthMethod, AuthMethodKind, DEFAULT_SSH_PORT, PROFILES_FORMAT_VERSION, Profile, ProfileDraft,
    ProfileField, ProfileId, ValidatedProfile, ValidationErrors, format_endpoint,
};
#[allow(unused_imports)] // re-exported for the UI layer (M2); unused until then
pub use settings::{
    ColumnWidths, DEFAULT_DETAILS_WIDTH, DEFAULT_DRAWER_HEIGHT, DEFAULT_FONT_LEVEL, DrawerPage,
    ListDensity, MAX_DETAILS_WIDTH, MAX_DRAWER_HEIGHT, MAX_FONT_LEVEL, MAX_SAVED_HISTORY,
    MAX_SAVED_TABS, MAX_WINDOW_SIZE, MIN_DETAILS_WIDTH, MIN_DRAWER_HEIGHT, MIN_FONT_LEVEL,
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, PermissionFormat, PinnedRemotePath,
    SETTINGS_FORMAT_VERSION, SavedTab, SavedTabs, Settings, SettingsError, SettingsStore,
    SortColumn, SortPreference, UpdateSchedule, WhatsNewEntry, WindowGeometry, clamp_font_level,
};
pub(crate) use settings::{apply_pinned_order, sanitize_details_width};
#[allow(unused_imports)] // re-exported for the UI layer (M1b); unused until then
pub use store::{
    ConfigProblem, DeleteOutcome, ProfileStore, SecretInput, StoreError, StoreNotice, write_atomic,
};

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Source of timestamps for profile storage and the application log.
///
/// Production code uses [`SystemClock`]; tests inject a fixed clock so
/// `last_used_at` values and log timestamps are deterministic.
pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch (UTC).
    fn now_unix_secs(&self) -> u64;

    /// RFC 3339 UTC timestamp, e.g. `2026-12-24T12:34:56Z`.
    fn now_rfc3339(&self) -> String {
        format_rfc3339(self.now_unix_secs())
    }
}

/// Wall-clock `Clock` backed by `SystemTime`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

/// Convenience constructor for the production clock.
pub fn system_clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

/// Formats seconds since the Unix epoch as an RFC 3339 UTC timestamp
/// (`YYYY-MM-DDTHH:MM:SSZ`). Pure function so it can be unit tested without
/// touching the system clock.
pub fn format_rfc3339(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = unix_secs % 86_400;
    let (hour, minute, second) = (
        secs_of_day / 3_600,
        (secs_of_day % 3_600) / 60,
        secs_of_day % 60,
    );
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Converts days since 1970-01-01 to a proleptic Gregorian (year, month, day).
/// Howard Hinnant's `civil_from_days` algorithm; valid for all `i64` days.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_formats_as_rfc3339_utc() {
        assert_eq!(format_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_rfc3339(86_399), "1970-01-01T23:59:59Z");
        assert_eq!(format_rfc3339(86_400), "1970-01-02T00:00:00Z");
    }

    #[test]
    fn known_timestamps_format_correctly() {
        assert_eq!(format_rfc3339(1_700_000_000), "2023-11-14T22:13:20Z");
        // Leap day.
        assert_eq!(format_rfc3339(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(format_rfc3339(1_735_689_599), "2024-12-31T23:59:59Z");
        assert_eq!(format_rfc3339(1_735_689_600), "2025-01-01T00:00:00Z");
    }

    #[test]
    fn system_clock_formats_an_rfc3339_timestamp() {
        let now = SystemClock.now_rfc3339();
        assert_eq!(now.len(), 20, "{now}");
        assert!(now.ends_with('Z'), "{now}");
        assert_eq!(&now[4..5], "-");
        assert_eq!(&now[10..11], "T");
    }
}
