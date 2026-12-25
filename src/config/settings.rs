//! User interface preferences (`%APPDATA%\RemoteFileManager\settings.json`).
//!
//! Stores remote-view preferences that must survive a restart: the sorting
//! column/direction, whether hidden (dot) files are listed, column widths and
//! the last directory chosen in the download dialog. Writes are atomic
//! (`<file>.tmp` + rename). An unreadable or corrupt file is never
//! overwritten: it is moved aside to `settings.json.bak` (a timestamped name
//! when that backup already exists) and defaults are used, with a
//! [`StoreNotice`] for the UI.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use crate::config::Clock;
use crate::config::paths as path_util;
use crate::config::store::{StoreNotice, write_atomic};

/// Current `settings.json` format version.
pub const SETTINGS_FORMAT_VERSION: u32 = 1;

/// Smallest allowed column width (px).
pub const MIN_COLUMN_WIDTH: f32 = 48.0;
/// Largest allowed column width (px).
pub const MAX_COLUMN_WIDTH: f32 = 1200.0;

/// Default height of the shared bottom drawer content (excluding the status bar).
pub const DEFAULT_DRAWER_HEIGHT: f32 = 280.0;
/// Smallest persisted/Live height of the shared bottom drawer.
pub const MIN_DRAWER_HEIGHT: f32 = 140.0;
/// Largest persisted height of the shared bottom drawer (clamped again to the
/// live viewport before use).
pub const MAX_DRAWER_HEIGHT: f32 = 1200.0;

/// Active page of the shared bottom drawer (transfer panel / log console).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawerPage {
    /// Transfer panel page.
    #[default]
    Transfer,
    /// Log console page.
    Log,
}

impl DrawerPage {
    pub fn key(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Log => "log",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Transfer => "传输",
            Self::Log => "日志",
        }
    }

    /// Parses a persisted page key, falling back to `transfer` for unknown values.
    pub fn parse(value: &str) -> Self {
        match value {
            "log" => Self::Log,
            _ => Self::Transfer,
        }
    }
}

fn deserialize_drawer_page<'de, D>(deserializer: D) -> Result<DrawerPage, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value.as_deref().map(DrawerPage::parse).unwrap_or_default())
}

pub(crate) fn sanitize_drawer_height(height: f32) -> f32 {
    if !height.is_finite() || height <= 0.0 {
        DEFAULT_DRAWER_HEIGHT
    } else {
        height.clamp(MIN_DRAWER_HEIGHT, MAX_DRAWER_HEIGHT)
    }
}

/// Column used to sort the remote file list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortColumn {
    /// Entry name.
    #[default]
    Name,
    /// File size.
    Size,
    /// Modification time.
    Modified,
    /// Permission bits.
    Permission,
}

impl SortColumn {
    /// Chinese column label (also used by the list header).
    pub fn label(self) -> &'static str {
        match self {
            SortColumn::Name => "名称",
            SortColumn::Size => "大小",
            SortColumn::Modified => "修改时间",
            SortColumn::Permission => "权限",
        }
    }

    /// Stable identifier used in logs and tests.
    pub fn key(self) -> &'static str {
        match self {
            SortColumn::Name => "name",
            SortColumn::Size => "size",
            SortColumn::Modified => "modified",
            SortColumn::Permission => "permission",
        }
    }
}

/// Sorting column and direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SortPreference {
    /// Active sorting column.
    pub column: SortColumn,
    /// `true` = ascending, `false` = descending.
    pub ascending: bool,
}

impl Default for SortPreference {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            ascending: true,
        }
    }
}

/// Widths of the remote-list columns in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnWidths {
    /// Name column.
    pub name: f32,
    /// Size column.
    pub size: f32,
    /// Modified time column.
    pub modified: f32,
    /// Permission column.
    pub permission: f32,
    /// Type column.
    pub kind: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            name: 400.0,
            size: 92.0,
            modified: 136.0,
            permission: 108.0,
            kind: 88.0,
        }
    }
}

impl ColumnWidths {
    /// Replaces non-finite or out-of-range widths with defaults and clamps
    /// the rest to the supported range.
    pub fn sanitized(self) -> Self {
        fn fix(value: f32, default: f32) -> f32 {
            if !value.is_finite() || value <= 0.0 {
                default
            } else {
                value.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
            }
        }
        let d = Self::default();
        Self {
            name: fix(self.name, d.name),
            size: fix(self.size, d.size),
            modified: fix(self.modified, d.modified),
            permission: fix(self.permission, d.permission),
            kind: fix(self.kind, d.kind),
        }
    }
}

/// Persisted preferences document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Document format version.
    pub version: u32,
    /// Show dot files in remote listings (default: shown).
    pub show_hidden: bool,
    /// Sorting preference of the remote list.
    pub sort: SortPreference,
    /// Column widths of the remote list.
    pub column_widths: ColumnWidths,
    /// Directory last picked in the download dialog.
    pub last_download_dir: Option<String>,
    /// Whether the shared bottom drawer is open.
    pub bottom_drawer_open: bool,
    /// Shared bottom drawer content height (including its tab bar, excluding
    /// the status bar), in px.
    pub bottom_drawer_height: f32,
    /// Active page of the shared bottom drawer (`transfer` / `log`).
    #[serde(default, deserialize_with = "deserialize_drawer_page")]
    pub bottom_drawer_page: DrawerPage,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_FORMAT_VERSION,
            show_hidden: true,
            sort: SortPreference::default(),
            column_widths: ColumnWidths::default(),
            last_download_dir: None,
            bottom_drawer_open: false,
            bottom_drawer_height: DEFAULT_DRAWER_HEIGHT,
            bottom_drawer_page: DrawerPage::Transfer,
        }
    }
}

/// Error from a settings operation.
#[derive(Debug)]
pub enum SettingsError {
    /// JSON serialization failed (should not happen for valid settings).
    Serialize(String),
    /// The file could not be written.
    Io {
        /// What was being attempted, in Chinese.
        context: &'static str,
        /// Underlying I/O error.
        source: std::io::Error,
    },
}

impl SettingsError {
    /// Simplified Chinese message for the UI.
    pub fn user_message(&self) -> String {
        match self {
            SettingsError::Serialize(detail) => format!("序列化设置失败：{detail}"),
            SettingsError::Io { context, source } => format!("{context}失败：{source}"),
        }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SettingsError::Io { source, .. } => Some(source),
            SettingsError::Serialize(_) => None,
        }
    }
}

/// Persistent settings store (`settings.json`).
pub struct SettingsStore {
    path: PathBuf,
    settings: Settings,
    clock: Arc<dyn Clock>,
}

impl SettingsStore {
    /// Opens the settings file. A missing file yields defaults without a
    /// notice; an unreadable, corrupt or unsupported file is backed up and
    /// defaults are returned together with a notice.
    pub fn open(path: impl Into<PathBuf>, clock: Arc<dyn Clock>) -> (Self, Option<StoreNotice>) {
        let path = path.into();
        let defaults = || Self {
            path: path.clone(),
            settings: Settings::default(),
            clock: clock.clone(),
        };

        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (defaults(), None);
            }
            Err(error) => {
                let notice = backup_with_message(
                    &path,
                    &clock,
                    &format!("设置文件无法读取（{error}），已备份为 {{}} 并恢复默认设置。"),
                );
                return (defaults(), Some(notice));
            }
        };

        match serde_json::from_slice::<Settings>(&bytes) {
            Ok(settings) if settings.version == SETTINGS_FORMAT_VERSION => {
                let mut settings = settings;
                settings.column_widths = settings.column_widths.sanitized();
                settings.last_download_dir = settings
                    .last_download_dir
                    .take()
                    .filter(|dir| !dir.trim().is_empty());
                settings.bottom_drawer_height =
                    sanitize_drawer_height(settings.bottom_drawer_height);
                let store = Self {
                    path,
                    settings,
                    clock,
                };
                (store, None)
            }
            Ok(settings) => {
                let notice = backup_with_message(
                    &path,
                    &clock,
                    &format!(
                        "设置版本不受支持（{}，当前支持 {}），已备份为 {{}} 并恢复默认设置。",
                        settings.version, SETTINGS_FORMAT_VERSION
                    ),
                );
                (defaults(), Some(notice))
            }
            Err(error) => {
                let notice = backup_with_message(
                    &path,
                    &clock,
                    &format!("设置文件已损坏，无法解析（{error}），已备份为 {{}} 并恢复默认设置。"),
                );
                (defaults(), Some(notice))
            }
        }
    }

    /// Path of the `settings.json` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Current settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Applies `change`, persists atomically and updates the in-memory copy.
    /// On failure the previous settings stay in effect.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), SettingsError> {
        let mut next = self.settings.clone();
        change(&mut next);
        next.version = SETTINGS_FORMAT_VERSION;
        next.column_widths = next.column_widths.sanitized();
        next.last_download_dir = next
            .last_download_dir
            .take()
            .filter(|dir| !dir.trim().is_empty());
        next.bottom_drawer_height = sanitize_drawer_height(next.bottom_drawer_height);
        let bytes = serde_json::to_vec_pretty(&next)
            .map_err(|error| SettingsError::Serialize(error.to_string()))?;
        write_atomic(&self.path, &bytes).map_err(|source| SettingsError::Io {
            context: "保存设置",
            source,
        })?;
        self.settings = next;
        Ok(())
    }

    /// Updates only the settings file last-modified clock helper for tests.
    #[cfg(test)]
    fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }
}

/// Chooses a free backup path for `settings.json`: `settings.json.bak`, then
/// `settings.json.<unix-secs>.bak`, then `settings.json.<unix-secs>-<n>.bak`.
fn backup_path_for(path: &Path, unix_secs: u64) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_util::SETTINGS_FILE_NAME.to_string());
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let with_name = |name: String| match dir {
        Some(dir) => dir.join(name),
        None => PathBuf::from(name),
    };
    let first = with_name(path_util::SETTINGS_BACKUP_FILE_NAME.to_string());
    if !first.exists() {
        return first;
    }
    let stamped = with_name(format!("{file_name}.{unix_secs}.bak"));
    if !stamped.exists() {
        return stamped;
    }
    for n in 2..u32::MAX {
        let candidate = with_name(format!("{file_name}.{unix_secs}-{n}.bak"));
        if !candidate.exists() {
            return candidate;
        }
    }
    stamped
}

/// Moves (or copies and removes) an unreadable file aside so the original
/// bytes survive in the backup and the original path is free.
fn backup_corrupt_file(path: &Path, clock: &Arc<dyn Clock>) -> Option<PathBuf> {
    let backup = backup_path_for(path, clock.now_unix_secs());
    if fs::rename(path, &backup).is_ok() {
        return Some(backup);
    }
    if fs::copy(path, &backup).is_ok() {
        let _ = fs::remove_file(path);
        return Some(backup);
    }
    None
}

fn backup_with_message(path: &Path, clock: &Arc<dyn Clock>, template: &str) -> StoreNotice {
    let backup_path = backup_corrupt_file(path, clock);
    let message = match &backup_path {
        Some(backup) => template.replace("{}", &backup.display().to_string()),
        None => format!(
            "{}（备份失败，已恢复默认设置）",
            template.replace("{}", "<未生成>")
        ),
    };
    StoreNotice {
        message,
        backup_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const FIXED_SECS: u64 = 1_700_000_000;

    struct FixedClock(u64);

    impl Clock for FixedClock {
        fn now_unix_secs(&self) -> u64 {
            self.0
        }
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "rfm-settings-test-{}-{tag}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> PathBuf {
            self.0.join("settings.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixed_clock() -> Arc<dyn Clock> {
        Arc::new(FixedClock(FIXED_SECS))
    }

    #[test]
    fn missing_file_yields_defaults_without_notice() {
        let dir = TempDir::new("missing");
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let settings = store.settings();
        assert_eq!(settings.version, SETTINGS_FORMAT_VERSION);
        assert!(settings.show_hidden, "hidden files are shown by default");
        assert_eq!(settings.sort, SortPreference::default());
        assert_eq!(settings.column_widths, ColumnWidths::default());
        assert_eq!(settings.last_download_dir, None);
        assert!(!dir.path().exists());
    }

    #[test]
    fn update_persists_and_reopens() {
        let dir = TempDir::new("roundtrip");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store
            .update(|settings| {
                settings.show_hidden = false;
                settings.sort = SortPreference {
                    column: SortColumn::Size,
                    ascending: false,
                };
                settings.column_widths.name = 512.0;
                settings.last_download_dir = Some(r"C:\Users\demo\Downloads".to_string());
            })
            .unwrap();
        assert_eq!(store.settings().sort.column, SortColumn::Size);
        assert!(!store.settings().sort.ascending);
        assert!(!store.settings().show_hidden);
        // No temp file is left behind.
        assert!(!dir.0.join("settings.json.tmp").exists());
        assert_eq!(store.clock().now_unix_secs(), FIXED_SECS);

        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings(), store.settings());
        assert_eq!(reopened.settings().column_widths.name, 512.0);
        assert_eq!(
            reopened.settings().last_download_dir.as_deref(),
            Some(r"C:\Users\demo\Downloads")
        );
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_used() {
        let dir = TempDir::new("corrupt");
        fs::write(dir.path(), b"{not json").unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        let notice = notice.expect("corrupt file should produce a notice");
        let backup = notice.backup_path.expect("backup path");
        assert_eq!(backup.file_name().unwrap(), "settings.json.bak");
        assert_eq!(fs::read(&backup).unwrap(), b"{not json");
        assert!(!dir.path().exists());
        assert!(notice.message.contains("已损坏"), "{}", notice.message);
        assert_eq!(*store.settings(), Settings::default());
    }

    #[test]
    fn second_backup_uses_a_timestamped_name() {
        let dir = TempDir::new("backup-twice");
        fs::write(dir.path(), b"bad one").unwrap();
        let (_, first) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(first.unwrap().backup_path.is_some());

        fs::write(dir.path(), b"bad two").unwrap();
        let (_, second) = SettingsStore::open(dir.path(), fixed_clock());
        let backup = second.unwrap().backup_path.unwrap();
        assert_eq!(backup.file_name().unwrap(), "settings.json.1700000000.bak");
        assert_eq!(fs::read(&backup).unwrap(), b"bad two");
        let first_backup = dir.0.join("settings.json.bak");
        assert_eq!(fs::read(first_backup).unwrap(), b"bad one");
    }

    #[test]
    fn unsupported_version_is_backed_up() {
        let dir = TempDir::new("version");
        fs::write(dir.path(), br#"{"version": 99, "show_hidden": false}"#).unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        let notice = notice.expect("unsupported version notice");
        assert!(
            notice.message.contains("版本不受支持"),
            "{}",
            notice.message
        );
        assert_eq!(*store.settings(), Settings::default());
    }

    #[test]
    fn partial_and_invalid_widths_fall_back_to_defaults() {
        let dir = TempDir::new("partial");
        fs::write(
            dir.path(),
            br#"{"version":1,"show_hidden":false,"sort":{"column":"modified","ascending":false},"column_widths":{"name":-5,"size":10000,"modified":200,"permission":0,"kind":90}}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let settings = store.settings();
        assert!(!settings.show_hidden);
        assert_eq!(settings.sort.column, SortColumn::Modified);
        assert!(!settings.sort.ascending);
        let d = ColumnWidths::default();
        assert_eq!(settings.column_widths.name, d.name);
        assert_eq!(settings.column_widths.size, MAX_COLUMN_WIDTH);
        assert_eq!(settings.column_widths.modified, 200.0);
        assert_eq!(settings.column_widths.permission, d.permission);
        assert_eq!(settings.column_widths.kind, 90.0);
    }

    #[test]
    fn failed_write_keeps_previous_settings() {
        let dir = TempDir::new("write-fail");
        // Make the settings path a directory so write_atomic cannot replace it.
        fs::create_dir(dir.path()).unwrap();
        // Reading a directory fails, so open yields defaults + backup notice;
        // create a real store on a nested path instead.
        let nested = dir.0.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let target = nested.join("settings.json");
        let (mut store, _) = SettingsStore::open(&target, fixed_clock());
        // Block atomic writing by making the temp path a directory.
        fs::create_dir(nested.join("settings.json.tmp")).unwrap();
        let err = store
            .update(|settings| settings.show_hidden = false)
            .unwrap_err();
        assert!(err.user_message().contains("保存设置"), "{}", err);
        assert!(
            store.settings().show_hidden,
            "previous settings stay in memory"
        );
    }

    #[test]
    fn sort_columns_have_stable_keys_and_labels() {
        assert_eq!(SortColumn::Name.key(), "name");
        assert_eq!(SortColumn::Size.label(), "大小");
        assert_eq!(SortColumn::Modified.key(), "modified");
        assert_eq!(SortColumn::Permission.label(), "权限");
    }

    #[test]
    fn drawer_settings_default_clamp_and_fallback_page() {
        let dir = TempDir::new("drawer");
        fs::write(
            dir.path(),
            br#"{"version":1,"show_hidden":true,"bottom_drawer_open":true,"bottom_drawer_height":5.0,"bottom_drawer_page":"bogus"}"#,
        )
        .unwrap();
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(store.settings().bottom_drawer_open);
        assert_eq!(store.settings().bottom_drawer_height, MIN_DRAWER_HEIGHT);
        assert_eq!(store.settings().bottom_drawer_page, DrawerPage::Transfer);
        store
            .update(|settings| {
                settings.bottom_drawer_open = false;
                settings.bottom_drawer_height = 5000.0;
                settings.bottom_drawer_page = DrawerPage::Log;
            })
            .unwrap();
        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(!reopened.settings().bottom_drawer_open);
        assert_eq!(reopened.settings().bottom_drawer_height, MAX_DRAWER_HEIGHT);
        assert_eq!(reopened.settings().bottom_drawer_page, DrawerPage::Log);
    }

    #[test]
    fn old_settings_without_drawer_fields_use_defaults() {
        let dir = TempDir::new("drawer-old");
        fs::write(dir.path(), br#"{"version":1,"show_hidden":false}"#).unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(!store.settings().bottom_drawer_open);
        assert_eq!(store.settings().bottom_drawer_height, DEFAULT_DRAWER_HEIGHT);
        assert_eq!(store.settings().bottom_drawer_page, DrawerPage::Transfer);
    }
}
