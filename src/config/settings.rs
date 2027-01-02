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
use crate::config::store::{ConfigProblem, StoreNotice, write_atomic};

/// Current `settings.json` format version.
pub const SETTINGS_FORMAT_VERSION: u32 = 1;
/// Lowest supported UI font size level.
pub const MIN_FONT_LEVEL: u8 = 1;
/// Default UI font size level (second of five, on the smaller side).
pub const DEFAULT_FONT_LEVEL: u8 = 2;
/// Highest supported UI font size level.
pub const MAX_FONT_LEVEL: u8 = 5;

/// Clamps a persisted font level to the supported 1..=5 range.
pub fn clamp_font_level(level: u8) -> u8 {
    level.clamp(MIN_FONT_LEVEL, MAX_FONT_LEVEL)
}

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

/// Preferred width of the remote details sidebar (px).
pub const DEFAULT_DETAILS_WIDTH: f32 = 242.0;
/// Smallest persisted preferred width of the remote details sidebar (px).
pub const MIN_DETAILS_WIDTH: f32 = 220.0;
/// Largest persisted preferred width of the remote details sidebar (px).
pub const MAX_DETAILS_WIDTH: f32 = 480.0;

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

fn deserialize_list_density<'de, D>(deserializer: D) -> Result<ListDensity, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_str().map(ListDensity::parse).unwrap_or_default())
}

fn default_details_width() -> f32 {
    DEFAULT_DETAILS_WIDTH
}

fn deserialize_details_width<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_f64() {
        Some(width) if width.is_finite() && width > 0.0 => {
            width.clamp(MIN_DETAILS_WIDTH as f64, MAX_DETAILS_WIDTH as f64) as f32
        }
        _ => DEFAULT_DETAILS_WIDTH,
    })
}

fn sanitize_window(window: Option<WindowGeometry>) -> Option<WindowGeometry> {
    window.and_then(WindowGeometry::sanitized)
}

fn sanitize_font_family(value: Option<String>) -> Option<String> {
    value
        .map(|family| family.trim().to_string())
        .filter(|family| !family.is_empty())
}

fn sanitize_saved_history(paths: Vec<String>, max: usize) -> Vec<String> {
    let mut history: Vec<String> = Vec::new();
    for raw in paths {
        let mut path = raw.trim().to_string();
        if !path.starts_with('/') {
            continue;
        }
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_string();
        }
        if path.is_empty() || history.last() == Some(&path) {
            continue;
        }
        history.push(path);
    }
    if history.len() > max {
        history.drain(..history.len() - max);
    }
    history
}

fn sanitize_saved_tabs(tabs: Option<SavedTabs>) -> Option<SavedTabs> {
    let tabs = tabs?;
    let mut items = Vec::new();
    let mut seen_settings = false;
    let mut seen_whats_new = false;
    let mut active = tabs.active;
    for (index, tab) in tabs.items.into_iter().enumerate() {
        if items.len() >= MAX_SAVED_TABS {
            if index < tabs.active {
                active = active.saturating_sub(1);
            }
            break;
        }
        match tab {
            SavedTab::Home => items.push(SavedTab::Home),
            SavedTab::Remote {
                profile_id,
                path,
                back,
                forward,
            } => {
                let profile_id = profile_id.trim().to_string();
                if profile_id.is_empty() {
                    if index < tabs.active {
                        active = active.saturating_sub(1);
                    }
                    continue;
                }
                let mut path = path.trim().to_string();
                if path.len() > 1 {
                    path = path.trim_end_matches('/').to_string();
                }
                if !path.is_empty() && !path.starts_with('/') {
                    path.clear();
                }
                items.push(SavedTab::Remote {
                    profile_id,
                    path,
                    back: sanitize_saved_history(back, MAX_SAVED_HISTORY),
                    forward: sanitize_saved_history(forward, MAX_SAVED_HISTORY),
                });
            }
            SavedTab::Settings { section } => {
                if seen_settings {
                    if index < tabs.active {
                        active = active.saturating_sub(1);
                    }
                    continue;
                }
                seen_settings = true;
                let section = match section.trim() {
                    "appearance" => "appearance",
                    "data_logs" => "data_logs",
                    "about" => "about",
                    _ => "general",
                };
                items.push(SavedTab::Settings {
                    section: section.to_string(),
                });
            }
            SavedTab::WhatsNew {
                version,
                published_at,
                notes,
            } => {
                if seen_whats_new {
                    if index < tabs.active {
                        active = active.saturating_sub(1);
                    }
                    continue;
                }
                seen_whats_new = true;
                items.push(SavedTab::WhatsNew {
                    version: version.trim().to_string(),
                    published_at: published_at.trim().to_string(),
                    notes,
                });
            }
        }
    }
    if items.is_empty() {
        return None;
    }
    let active = active.min(items.len() - 1);
    Some(SavedTabs { active, items })
}

/// Reorders the pinned paths of `profile_id` to match `order` (a permutation
/// of that profile's pinned paths), leaving every other profile's entries in
/// their original positions. Returns `false` when the order is unchanged or
/// not a permutation of the profile's current pins.
pub(crate) fn apply_pinned_order(
    entries: &mut [PinnedRemotePath],
    profile_id: &str,
    order: &[String],
) -> bool {
    let current: Vec<String> = entries
        .iter()
        .filter(|entry| entry.profile_id == profile_id)
        .map(|entry| entry.path.clone())
        .collect();
    if current == order || order.len() != current.len() {
        return false;
    }
    let mut reordered: Vec<PinnedRemotePath> = Vec::with_capacity(order.len());
    for path in order {
        if current.iter().any(|known| known == path)
            && !reordered.iter().any(|entry| entry.path == *path)
        {
            reordered.push(PinnedRemotePath {
                profile_id: profile_id.to_string(),
                path: path.clone(),
            });
        }
    }
    if reordered.len() != current.len() {
        return false;
    }
    let mut next = reordered.into_iter();
    for entry in entries.iter_mut() {
        if entry.profile_id == profile_id
            && let Some(replacement) = next.next()
        {
            *entry = replacement;
        }
    }
    true
}

fn sanitize_pinned_paths(paths: Vec<PinnedRemotePath>) -> Vec<PinnedRemotePath> {
    let mut seen = std::collections::BTreeSet::new();
    paths
        .into_iter()
        .filter_map(|entry| {
            let profile_id = entry.profile_id.trim().to_string();
            let mut path = entry.path.trim().to_string();
            if path.len() > 1 {
                path = path.trim_end_matches('/').to_string();
            }
            if profile_id.is_empty() || !path.starts_with('/') {
                return None;
            }
            if seen.insert((profile_id.clone(), path.clone())) {
                Some(PinnedRemotePath { profile_id, path })
            } else {
                None
            }
        })
        .collect()
}

fn sanitize_last_profile_id(id: Option<String>) -> Option<String> {
    id.map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

pub(crate) fn sanitize_drawer_height(height: f32) -> f32 {
    if !height.is_finite() || height <= 0.0 {
        DEFAULT_DRAWER_HEIGHT
    } else {
        height.clamp(MIN_DRAWER_HEIGHT, MAX_DRAWER_HEIGHT)
    }
}

pub(crate) fn sanitize_details_width(width: f32) -> f32 {
    if !width.is_finite() || width <= 0.0 {
        DEFAULT_DETAILS_WIDTH
    } else {
        width.clamp(MIN_DETAILS_WIDTH, MAX_DETAILS_WIDTH)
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
///
/// Three header-click states are represented here: `column: None` is the
/// default Windows ordering (no column selected, no indicator), while
/// `Some(column)` is ascending or descending.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SortPreference {
    /// Active sorting column; `None` = default Windows ordering.
    pub column: Option<SortColumn>,
    /// `true` = ascending, `false` = descending (ignored when `column` is `None`).
    pub ascending: bool,
}

impl Default for SortPreference {
    fn default() -> Self {
        Self {
            column: None,
            ascending: true,
        }
    }
}

/// Release notes cached before launching an in-app update.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhatsNewEntry {
    /// Version the notes belong to.
    pub version: String,
    /// Publish timestamp from the update manifest (optional).
    #[serde(default)]
    pub published_at: String,
    /// Markdown-ish release notes from the update manifest.
    pub notes: String,
}

/// A remote directory pinned to the left sidebar's 快捷访问 section.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedRemotePath {
    /// Profile that owns the remote directory.
    pub profile_id: String,
    /// Normalized absolute remote path.
    pub path: String,
}

/// Maximum tabs restored from / saved to `settings.json`.
pub const MAX_SAVED_TABS: usize = 12;
/// Maximum length of each remote back/forward history stack.
pub const MAX_SAVED_HISTORY: usize = 50;

/// One persisted tab entry (order is the tab-bar order).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedTab {
    /// Home / connection-list tab (may appear multiple times).
    Home,
    /// Remote profile tab with the last directory and navigation history.
    Remote {
        /// Owning profile id.
        #[serde(default)]
        profile_id: String,
        /// Last absolute directory (`""` = open the profile home directory).
        #[serde(default)]
        path: String,
        /// Back history stack (most recent last).
        #[serde(default)]
        back: Vec<String>,
        /// Forward history stack (most recent last).
        #[serde(default)]
        forward: Vec<String>,
    },
    /// Settings tab; `section` is one of general/appearance/data_logs/about.
    Settings {
        #[serde(default)]
        section: String,
    },
    /// What's-new tab with its content snapshot.
    WhatsNew {
        #[serde(default)]
        version: String,
        #[serde(default)]
        published_at: String,
        #[serde(default)]
        notes: String,
    },
}

/// Persisted tab list and active index.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTabs {
    /// Active tab index (clamped during sanitization).
    pub active: usize,
    /// Ordered tab list.
    pub items: Vec<SavedTab>,
}

/// Display format of the remote-list permission column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionFormat {
    /// Symbolic `ls`-style mode, e.g. `drwxr-xr-x`.
    #[default]
    Rwx,
    /// Four-digit octal mode (permission bits only), e.g. `0755`.
    Numeric,
}

impl PermissionFormat {
    /// Display label for the settings segmented control.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rwx => "rwx",
            Self::Numeric => "数字",
        }
    }
}

/// Row density of the remote file list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListDensity {
    /// Compact rows (30 px).
    Compact,
    /// Standard rows (35 px, default).
    #[default]
    Standard,
    /// Comfortable rows (42 px).
    Comfortable,
}

impl ListDensity {
    /// Stable identifier persisted in `settings.json`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    /// Chinese menu label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Standard => "标准",
            Self::Comfortable => "宽松",
        }
    }

    /// Parses a persisted key, falling back to `standard` for unknown values.
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "compact" => Self::Compact,
            "comfortable" => Self::Comfortable,
            _ => Self::Standard,
        }
    }

    /// Row height in pixels from the desktop visual tokens (30 / 35 / 42).
    pub fn row_height(self) -> f32 {
        let heights = crate::theme::visual().row_heights;
        match self {
            Self::Compact => heights[0],
            Self::Standard => heights[1],
            Self::Comfortable => heights[2],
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

/// Smallest accepted main-window width / height (logical pixels).
pub const MIN_WINDOW_WIDTH: f32 = 720.0;
/// Smallest accepted main-window height.
pub const MIN_WINDOW_HEIGHT: f32 = 480.0;
/// Largest accepted main-window width / height.
pub const MAX_WINDOW_SIZE: f32 = 10_000.0;
/// Minimum horizontal overlap with a display for a restored window position
/// to be considered visible.
pub const MIN_VISIBLE_OVERLAP_WIDTH: f32 = 160.0;
/// Minimum vertical overlap with a display for a restored window position to
/// be considered visible.
pub const MIN_VISIBLE_OVERLAP_HEIGHT: f32 = 80.0;

/// Persisted main-window geometry (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowGeometry {
    /// Left edge in screen coordinates.
    pub x: f32,
    /// Top edge in screen coordinates.
    pub y: f32,
    /// Restored/current window width.
    pub width: f32,
    /// Restored/current window height.
    pub height: f32,
    /// Whether the window was maximized (the bounds above are then the
    /// restore size).
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1120.0,
            height: 720.0,
            maximized: false,
        }
    }
}

impl WindowGeometry {
    /// Validates the fields: finite coordinates and a sane window size.
    /// Returns `None` for invalid/absurd values so the caller falls back to
    /// the centered 1120×720 default.
    pub fn sanitized(self) -> Option<Self> {
        let finite = self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite();
        let in_range = self.width >= MIN_WINDOW_WIDTH
            && self.height >= MIN_WINDOW_HEIGHT
            && self.width <= MAX_WINDOW_SIZE
            && self.height <= MAX_WINDOW_SIZE
            && self.x.abs() <= 100_000.0
            && self.y.abs() <= 100_000.0;
        (finite && in_range).then_some(self)
    }

    /// `true` when the window intersects at least one visible screen area
    /// (`(x, y, width, height)` tuples) enough to keep its title bar usable.
    pub fn visible_on(&self, screens: &[(f32, f32, f32, f32)]) -> bool {
        screens.iter().any(|&(sx, sy, sw, sh)| {
            let overlap_w = (self.x + self.width).min(sx + sw) - self.x.max(sx);
            let overlap_h = (self.y + self.height).min(sy + sh) - self.y.max(sy);
            overlap_w >= MIN_VISIBLE_OVERLAP_WIDTH && overlap_h >= MIN_VISIBLE_OVERLAP_HEIGHT
        })
    }
}

/// Persisted update-check schedule and notification preferences.
///
/// All timestamps are UTC Unix seconds. The policy is implemented in
/// `crate::update::schedule`; this type only holds serialized state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSchedule {
    /// Whether automatic update checks are enabled.
    pub auto_check: bool,
    /// UTC Unix seconds of the last successful update check.
    pub last_success_at: Option<u64>,
    /// UTC Unix seconds of the last failed update check.
    pub(crate) last_failure_at: Option<u64>,
    /// Consecutive failed checks, capped at the 24-hour backoff step.
    pub(crate) consecutive_failures: u8,
    /// Version the user chose to skip (never newer versions).
    pub(crate) skipped_version: Option<String>,
    /// Version the user chose to snooze.
    pub(crate) snoozed_version: Option<String>,
    /// UTC Unix seconds when the snooze started.
    pub(crate) snoozed_at: Option<u64>,
}

impl Default for UpdateSchedule {
    fn default() -> Self {
        Self {
            auto_check: true,
            last_success_at: None,
            last_failure_at: None,
            consecutive_failures: 0,
            skipped_version: None,
            snoozed_version: None,
            snoozed_at: None,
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
    /// Show what's-new highlights after an update (About & Updates toggle).
    pub show_whats_new: bool,
    /// Update-check schedule and notification preferences.
    pub update_schedule: UpdateSchedule,
    /// UI font size level (1..=5, default 2 = baseline).
    pub font_level: u8,
    /// Preferred UI font family (`None` = probed default).
    pub ui_font_family: Option<String>,
    /// Preferred monospace font family (`None` = probed default).
    pub mono_font_family: Option<String>,
    /// Whether the remote list shows the 权限 column.
    pub show_permission_column: bool,
    /// How permission bits are formatted in the remote list.
    pub permission_format: PermissionFormat,
    /// Row density of the remote file list.
    #[serde(default, deserialize_with = "deserialize_list_density")]
    pub list_density: ListDensity,
    /// Remote directories pinned to the left sidebar 快捷访问 section.
    pub pinned_paths: Vec<PinnedRemotePath>,
    /// Saved open tabs and active tab (`None` = start with a fresh Home tab).
    pub tabs: Option<SavedTabs>,
    /// Last app version whose what's-new page was shown (or silently
    /// recorded on first launch); used to detect version changes.
    pub last_shown_version: Option<String>,
    /// Release notes persisted before an in-app update, shown once on the
    /// first launch of the new version.
    pub pending_whats_new: Option<WhatsNewEntry>,
    /// Sorting preference of the remote list.
    pub sort: SortPreference,
    /// Column widths of the remote list.
    pub column_widths: ColumnWidths,
    /// Directory last picked in the download dialog.
    pub last_download_dir: Option<String>,
    /// Shared bottom drawer content height (including its tab bar, excluding
    /// the status bar), in px.
    pub bottom_drawer_height: f32,
    /// Active page of the shared bottom drawer (`transfer` / `log`).
    #[serde(default, deserialize_with = "deserialize_drawer_page")]
    pub bottom_drawer_page: DrawerPage,
    /// Preferred width of the remote details sidebar (px); viewport limits
    /// are applied when laying out the window, not persisted here.
    #[serde(
        default = "default_details_width",
        deserialize_with = "deserialize_details_width"
    )]
    pub details_width: f32,
    /// Whether the main window restores its last position/size/maximized
    /// state on startup and keeps writing it to `window`.
    pub remember_window_geometry: bool,
    /// Whether open tabs are restored on startup and kept in `tabs`.
    pub remember_tabs: bool,
    /// Last main-window position/size/maximized state (`None` = default).
    pub window: Option<WindowGeometry>,
    /// Last successfully connected profile id; highlighted on the home list
    /// at startup but never connected automatically.
    pub last_profile_id: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_FORMAT_VERSION,
            show_hidden: true,
            show_whats_new: true,
            update_schedule: UpdateSchedule::default(),
            font_level: DEFAULT_FONT_LEVEL,
            ui_font_family: None,
            mono_font_family: None,
            show_permission_column: true,
            permission_format: PermissionFormat::default(),
            list_density: ListDensity::Standard,
            pinned_paths: Vec::new(),
            tabs: None,
            last_shown_version: None,
            pending_whats_new: None,
            sort: SortPreference::default(),
            column_widths: ColumnWidths::default(),
            last_download_dir: None,
            bottom_drawer_height: DEFAULT_DRAWER_HEIGHT,
            bottom_drawer_page: DrawerPage::Transfer,
            details_width: DEFAULT_DETAILS_WIDTH,
            remember_window_geometry: true,
            remember_tabs: true,
            window: None,
            last_profile_id: None,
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
                settings.details_width = sanitize_details_width(settings.details_width);
                settings.window = sanitize_window(settings.window);
                if !settings.remember_window_geometry {
                    settings.window = None;
                }
                settings.last_profile_id = sanitize_last_profile_id(settings.last_profile_id);
                settings.font_level = clamp_font_level(settings.font_level);
                settings.ui_font_family = sanitize_font_family(settings.ui_font_family);
                settings.mono_font_family = sanitize_font_family(settings.mono_font_family);
                settings.pinned_paths = sanitize_pinned_paths(settings.pinned_paths);
                settings.tabs = if settings.remember_tabs {
                    sanitize_saved_tabs(settings.tabs)
                } else {
                    None
                };
                settings.last_shown_version = settings
                    .last_shown_version
                    .take()
                    .map(|version| version.trim().to_string())
                    .filter(|version| !version.is_empty());
                settings.pending_whats_new =
                    settings.pending_whats_new.take().and_then(|mut entry| {
                        entry.version = entry.version.trim().to_string();
                        if entry.version.is_empty() {
                            None
                        } else {
                            Some(entry)
                        }
                    });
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

    /// Read-only startup validation for `settings.json` (M4-3).
    ///
    /// Returns `None` when the file is missing or a supported document, and
    /// `Some` when it exists but cannot be read, parsed, or has an unsupported
    /// version. Nothing is backed up, overwritten or renamed here.
    pub fn inspect(path: &Path, unix_secs: u64) -> Option<ConfigProblem> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => return Some(ConfigProblem::preview(path, unix_secs)),
        };
        match serde_json::from_slice::<Settings>(&bytes) {
            Ok(settings) if settings.version == SETTINGS_FORMAT_VERSION => None,
            _ => Some(ConfigProblem::preview(path, unix_secs)),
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
        next.details_width = sanitize_details_width(next.details_width);
        next.window = sanitize_window(next.window);
        if !next.remember_window_geometry {
            next.window = None;
        }
        next.last_profile_id = sanitize_last_profile_id(next.last_profile_id);
        next.ui_font_family = sanitize_font_family(next.ui_font_family);
        next.mono_font_family = sanitize_font_family(next.mono_font_family);
        next.pinned_paths = sanitize_pinned_paths(next.pinned_paths);
        next.tabs = if next.remember_tabs {
            sanitize_saved_tabs(next.tabs)
        } else {
            None
        };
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
        assert!(settings.show_whats_new, "whats-new notice is on by default");
        assert_eq!(settings.font_level, DEFAULT_FONT_LEVEL);
        assert_eq!(settings.ui_font_family, None);
        assert_eq!(settings.mono_font_family, None);
        assert!(settings.show_permission_column);
        assert_eq!(settings.permission_format, PermissionFormat::Rwx);
        assert_eq!(settings.list_density, ListDensity::Standard);
        assert!(settings.pinned_paths.is_empty());
        assert_eq!(settings.tabs, None);
        assert!(settings.remember_tabs);
        assert_eq!(settings.last_shown_version, None);
        assert_eq!(settings.pending_whats_new, None);
        assert_eq!(settings.sort, SortPreference::default());
        assert_eq!(
            settings.sort.column, None,
            "no sort column is selected by default"
        );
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
                settings.show_whats_new = false;
                settings.font_level = 4;
                settings.ui_font_family = Some("Noto Sans SC".to_string());
                settings.mono_font_family = Some("JetBrains Mono".to_string());
                settings.show_permission_column = false;
                settings.permission_format = PermissionFormat::Numeric;
                settings.list_density = ListDensity::Comfortable;
                settings.pinned_paths = vec![PinnedRemotePath {
                    profile_id: "p1".to_string(),
                    path: "/home/user/project".to_string(),
                }];
                settings.last_shown_version = Some("0.1.1".to_string());
                settings.pending_whats_new = Some(super::WhatsNewEntry {
                    version: "0.2.0".to_string(),
                    published_at: "2026-12-28T10:00:00Z".to_string(),
                    notes: "- 新功能".to_string(),
                });
                settings.sort = SortPreference {
                    column: Some(SortColumn::Size),
                    ascending: false,
                };
                settings.column_widths.name = 512.0;
                settings.last_download_dir = Some(r"C:\Users\demo\Downloads".to_string());
            })
            .unwrap();
        assert_eq!(store.settings().sort.column, Some(SortColumn::Size));
        assert!(!store.settings().sort.ascending);
        assert!(!store.settings().show_hidden);
        assert!(!store.settings().show_whats_new);
        assert_eq!(store.settings().font_level, 4);
        assert_eq!(
            store.settings().ui_font_family.as_deref(),
            Some("Noto Sans SC")
        );
        assert_eq!(
            store.settings().mono_font_family.as_deref(),
            Some("JetBrains Mono")
        );
        assert!(!store.settings().show_permission_column);
        assert_eq!(
            store.settings().permission_format,
            PermissionFormat::Numeric
        );
        assert_eq!(store.settings().list_density, ListDensity::Comfortable);
        assert_eq!(store.settings().pinned_paths.len(), 1);
        assert_eq!(
            store.settings().last_shown_version.as_deref(),
            Some("0.1.1")
        );
        assert_eq!(
            store
                .settings()
                .pending_whats_new
                .as_ref()
                .map(|entry| entry.version.as_str()),
            Some("0.2.0")
        );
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
            br#"{"version":1,"show_hidden":false,"font_level":99,"sort":{"column":"modified","ascending":false},"column_widths":{"name":-5,"size":10000,"modified":200,"permission":0,"kind":90}}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let settings = store.settings();
        assert!(!settings.show_hidden);
        assert_eq!(settings.font_level, MAX_FONT_LEVEL);
        assert_eq!(settings.sort.column, Some(SortColumn::Modified));
        assert!(!settings.sort.ascending);
        let d = ColumnWidths::default();
        assert_eq!(settings.column_widths.name, d.name);
        assert_eq!(settings.column_widths.size, MAX_COLUMN_WIDTH);
        assert_eq!(settings.column_widths.modified, 200.0);
        assert_eq!(settings.column_widths.permission, d.permission);
        assert_eq!(settings.column_widths.kind, 90.0);
        assert_eq!(settings.list_density, ListDensity::Standard);
    }

    #[test]
    fn list_density_defaults_to_standard_and_maps_row_heights() {
        assert_eq!(ListDensity::default(), ListDensity::Standard);
        assert_eq!(ListDensity::Compact.key(), "compact");
        assert_eq!(ListDensity::Standard.key(), "standard");
        assert_eq!(ListDensity::Comfortable.key(), "comfortable");
        assert_eq!(ListDensity::Compact.label(), "紧凑");
        assert_eq!(ListDensity::Standard.label(), "标准");
        assert_eq!(ListDensity::Comfortable.label(), "宽松");
        assert_eq!(ListDensity::parse("compact"), ListDensity::Compact);
        assert_eq!(ListDensity::parse("standard"), ListDensity::Standard);
        assert_eq!(ListDensity::parse("comfortable"), ListDensity::Comfortable);
        assert_eq!(ListDensity::parse("dense"), ListDensity::Standard);
        assert_eq!(ListDensity::Compact.row_height(), 30.0);
        assert_eq!(ListDensity::Standard.row_height(), 35.0);
        assert_eq!(ListDensity::Comfortable.row_height(), 42.0);
    }

    #[test]
    fn legacy_settings_without_list_density_keep_other_preferences() {
        let dir = TempDir::new("legacy-density");
        fs::write(
            dir.path(),
            br#"{"version":1,"show_permission_column":false,"permission_format":"numeric","font_level":4,"show_hidden":false}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        let settings = store.settings();
        assert!(notice.is_none());
        assert_eq!(settings.list_density, ListDensity::Standard);
        assert!(!settings.show_permission_column);
        assert_eq!(settings.permission_format, PermissionFormat::Numeric);
        assert_eq!(settings.font_level, 4);
        assert!(!settings.show_hidden);
    }

    #[test]
    fn unknown_list_density_falls_back_to_standard_without_resetting_settings() {
        let dir = TempDir::new("unknown-density");
        fs::write(
            dir.path(),
            br#"{"version":1,"list_density":"huge","show_permission_column":false,"permission_format":"numeric","font_level":4}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        let settings = store.settings();
        assert!(notice.is_none());
        assert_eq!(settings.list_density, ListDensity::Standard);
        assert!(!settings.show_permission_column);
        assert_eq!(settings.permission_format, PermissionFormat::Numeric);
        assert_eq!(settings.font_level, 4);

        let malformed = TempDir::new("malformed-density");
        fs::write(
            malformed.path(),
            br#"{"version":1,"list_density":2,"show_permission_column":false,"permission_format":"numeric"}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(malformed.path(), fixed_clock());
        let settings = store.settings();
        assert!(notice.is_none());
        assert_eq!(settings.list_density, ListDensity::Standard);
        assert!(!settings.show_permission_column);
        assert_eq!(settings.permission_format, PermissionFormat::Numeric);
    }

    #[test]
    fn switching_list_density_persists_and_keeps_permission_settings() {
        let dir = TempDir::new("density-persist");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store
            .update(|settings| {
                settings.show_permission_column = false;
                settings.permission_format = PermissionFormat::Numeric;
                settings.font_level = 4;
            })
            .unwrap();
        store
            .update(|settings| settings.list_density = ListDensity::Compact)
            .unwrap();
        assert_eq!(store.settings().list_density, ListDensity::Compact);
        assert!(!store.settings().show_permission_column);
        assert_eq!(
            store.settings().permission_format,
            PermissionFormat::Numeric
        );
        assert_eq!(store.settings().font_level, 4);
        let raw = fs::read_to_string(dir.path()).unwrap();
        assert!(raw.contains("\"list_density\": \"compact\""), "{raw}");

        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings().list_density, ListDensity::Compact);
        assert!(!reopened.settings().show_permission_column);
        assert_eq!(
            reopened.settings().permission_format,
            PermissionFormat::Numeric
        );
        assert_eq!(reopened.settings().font_level, 4);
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
        assert_eq!(store.settings().bottom_drawer_height, MIN_DRAWER_HEIGHT);
        assert_eq!(store.settings().bottom_drawer_page, DrawerPage::Transfer);
        store
            .update(|settings| {
                settings.bottom_drawer_height = 5000.0;
                settings.bottom_drawer_page = DrawerPage::Log;
            })
            .unwrap();
        let written = fs::read_to_string(dir.path()).unwrap();
        assert!(!written.contains("bottom_drawer_open"));
        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings().bottom_drawer_height, MAX_DRAWER_HEIGHT);
        assert_eq!(reopened.settings().bottom_drawer_page, DrawerPage::Log);
    }

    #[test]
    fn old_settings_without_drawer_fields_use_defaults() {
        let dir = TempDir::new("drawer-old");
        fs::write(dir.path(), br#"{"version":1,"show_hidden":false}"#).unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(store.settings().bottom_drawer_height, DEFAULT_DRAWER_HEIGHT);
        assert_eq!(store.settings().bottom_drawer_page, DrawerPage::Transfer);
    }

    #[test]
    fn details_width_constants_and_legacy_missing_field_keep_other_settings() {
        assert_eq!(DEFAULT_DETAILS_WIDTH, 242.0);
        assert_eq!(MIN_DETAILS_WIDTH, 220.0);
        assert_eq!(MAX_DETAILS_WIDTH, 480.0);
        assert_eq!(Settings::default().details_width, DEFAULT_DETAILS_WIDTH);

        let dir = TempDir::new("details-legacy");
        fs::write(
            dir.path(),
            br#"{"version":1,"show_hidden":false,"font_level":4,"column_widths":{"name":320}}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let settings = store.settings();
        assert_eq!(settings.details_width, DEFAULT_DETAILS_WIDTH);
        assert!(!settings.show_hidden);
        assert_eq!(settings.font_level, 4);
        assert_eq!(settings.column_widths.name, 320.0);
    }

    #[test]
    fn details_width_update_persists_reopens_and_keeps_other_settings() {
        let dir = TempDir::new("details-roundtrip");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(store.settings().details_width, DEFAULT_DETAILS_WIDTH);
        store
            .update(|settings| {
                settings.details_width = 336.0;
                settings.show_hidden = false;
                settings.font_level = 4;
                settings.bottom_drawer_height = 360.0;
            })
            .unwrap();
        assert_eq!(store.settings().details_width, 336.0);
        let raw = fs::read_to_string(dir.path()).unwrap();
        assert!(raw.contains("\"details_width\": 336.0"), "{raw}");
        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings().details_width, 336.0);
        assert!(!reopened.settings().show_hidden);
        assert_eq!(reopened.settings().font_level, 4);
        assert_eq!(reopened.settings().bottom_drawer_height, 360.0);
    }

    #[test]
    fn details_width_clamps_bounds_and_handles_non_finite_values() {
        let dir = TempDir::new("details-bounds");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        for (input, expected) in [
            (100.0, MIN_DETAILS_WIDTH),
            (MAX_DETAILS_WIDTH + 500.0, MAX_DETAILS_WIDTH),
            (MIN_DETAILS_WIDTH, MIN_DETAILS_WIDTH),
            (MAX_DETAILS_WIDTH, MAX_DETAILS_WIDTH),
            (0.0, DEFAULT_DETAILS_WIDTH),
            (-20.0, DEFAULT_DETAILS_WIDTH),
            (f32::NAN, DEFAULT_DETAILS_WIDTH),
            (f32::INFINITY, DEFAULT_DETAILS_WIDTH),
            (f32::NEG_INFINITY, DEFAULT_DETAILS_WIDTH),
        ] {
            store
                .update(|settings| settings.details_width = input)
                .unwrap();
            assert_eq!(
                store.settings().details_width,
                expected,
                "sanitized input {input}"
            );
            let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
            assert!(notice.is_none());
            assert_eq!(
                reopened.settings().details_width,
                expected,
                "reopened input {input}"
            );
        }
    }

    #[test]
    fn bad_persisted_details_width_falls_back_without_losing_other_settings() {
        let cases = [
            ("too-small", "100.0", MIN_DETAILS_WIDTH),
            ("too-large", "999.0", MAX_DETAILS_WIDTH),
            ("huge", "1e300", MAX_DETAILS_WIDTH),
            ("wrong-type", "\"wide\"", DEFAULT_DETAILS_WIDTH),
            ("null", "null", DEFAULT_DETAILS_WIDTH),
            ("negative", "-10.0", DEFAULT_DETAILS_WIDTH),
        ];
        for (tag, value, expected) in cases {
            let dir = TempDir::new(tag);
            let json = format!(
                r#"{{"version":1,"show_hidden":false,"font_level":4,"details_width":{value},"column_widths":{{"name":321}},"bottom_drawer_height":333.0}}"#
            );
            fs::write(dir.path(), json).unwrap();
            let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
            assert!(notice.is_none(), "{tag}");
            let settings = store.settings();
            assert_eq!(settings.details_width, expected, "{tag}");
            assert!(!settings.show_hidden, "{tag}");
            assert_eq!(settings.font_level, 4, "{tag}");
            assert_eq!(settings.column_widths.name, 321.0, "{tag}");
            assert_eq!(settings.bottom_drawer_height, 333.0, "{tag}");
        }
    }

    #[test]
    fn inspect_reports_corruption_without_touching_files() {
        let dir = TempDir::new("inspect");
        let missing = dir.path();
        assert_eq!(SettingsStore::inspect(&missing, FIXED_SECS), None);
        assert!(!missing.exists());

        let settings_path = dir.path();
        fs::write(&settings_path, br#"{"version":1,"show_hidden":false}"#).unwrap();
        assert_eq!(SettingsStore::inspect(&settings_path, FIXED_SECS), None);

        fs::write(&settings_path, b"{broken").unwrap();
        let problem = SettingsStore::inspect(&settings_path, FIXED_SECS).unwrap();
        assert_eq!(problem.path, settings_path);
        assert_eq!(problem.backup_path, dir.0.join("settings.json.bak"));
        assert_eq!(fs::read(&settings_path).unwrap(), b"{broken");
        assert!(!problem.backup_path.exists());

        let bak = dir.0.join(crate::config::SETTINGS_BACKUP_FILE_NAME);
        fs::write(&bak, b"older").unwrap();
        let problem = SettingsStore::inspect(&settings_path, FIXED_SECS).unwrap();
        assert_eq!(
            problem.backup_path,
            dir.0.join("settings.json.1700000000.bak")
        );

        fs::write(&settings_path, br#"{"version":99}"#).unwrap();
        assert!(SettingsStore::inspect(&settings_path, FIXED_SECS).is_some());
    }

    #[test]
    fn window_geometry_and_last_profile_roundtrip_and_sanitize() {
        let dir = TempDir::new("geometry");
        let geometry = WindowGeometry {
            x: -120.0,
            y: 40.0,
            width: 1280.0,
            height: 800.0,
            maximized: true,
        };
        let (mut store, _) = SettingsStore::open(dir.path(), fixed_clock());
        store
            .update(|settings| {
                settings.window = Some(geometry);
                settings.last_profile_id = Some("  profile-1  ".to_string());
            })
            .unwrap();
        assert!(store.settings().remember_window_geometry);
        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings().window, Some(geometry));
        assert_eq!(
            reopened.settings().last_profile_id.as_deref(),
            Some("profile-1")
        );

        // Turning off "remember window geometry" clears the stored bounds and
        // keeps it cleared when reading back the file.
        store
            .update(|settings| {
                settings.remember_window_geometry = false;
            })
            .unwrap();
        assert!(!store.settings().remember_window_geometry);
        assert_eq!(store.settings().window, None);
        let (reopened, _) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(!reopened.settings().remember_window_geometry);
        assert_eq!(reopened.settings().window, None);
        store
            .update(|settings| {
                settings.remember_window_geometry = true;
                settings.window = Some(geometry);
                settings.last_profile_id = Some("  profile-1  ".to_string());
            })
            .unwrap();
        let (reopened, _) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(reopened.settings().remember_window_geometry);
        assert_eq!(reopened.settings().window, Some(geometry));
        assert_eq!(
            reopened.settings().last_profile_id.as_deref(),
            Some("profile-1")
        );

        // Invalid geometry and empty ids are dropped, not persisted.
        store
            .update(|settings| {
                settings.window = Some(WindowGeometry {
                    width: 10.0,
                    ..geometry
                });
                settings.last_profile_id = Some("   ".to_string());
            })
            .unwrap();
        assert_eq!(store.settings().window, None);
        assert_eq!(store.settings().last_profile_id, None);
        let (reopened, _) = SettingsStore::open(dir.path(), fixed_clock());
        assert_eq!(reopened.settings().window, None);
        assert_eq!(reopened.settings().last_profile_id, None);

        // Reading a file with out-of-range values also sanitizes.
        fs::write(
            dir.path(),
            br#"{"version":1,"window":{"x":0,"y":0,"width":10,"height":10,"maximized":false},"last_profile_id":"p"}"#,
        )
        .unwrap();
        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reopened.settings().window, None);
        assert_eq!(reopened.settings().last_profile_id.as_deref(), Some("p"));
    }

    #[test]
    fn window_geometry_visibility_requires_enough_overlap_with_a_screen() {
        let screen = (0.0, 0.0, 1920.0, 1040.0);
        let inside = WindowGeometry {
            x: 100.0,
            y: 100.0,
            width: 1120.0,
            height: 720.0,
            maximized: false,
        };
        assert!(inside.visible_on(&[screen]));

        // Moved completely off-screen.
        let off = WindowGeometry {
            x: 2500.0,
            ..inside
        };
        assert!(!off.visible_on(&[screen]));
        // Only a sliver visible is rejected.
        let sliver = WindowGeometry {
            x: 1800.0,
            ..inside
        };
        assert!(!sliver.visible_on(&[screen]));
        // Partially visible on a second monitor is accepted.
        let second = (1920.0, 0.0, 1920.0, 1040.0);
        let across = WindowGeometry {
            x: 1500.0,
            ..inside
        };
        assert!(across.visible_on(&[screen, second]));
        // Non-finite values are invalid.
        assert!(
            WindowGeometry {
                x: f32::NAN,
                ..inside
            }
            .sanitized()
            .is_none()
        );
    }
    #[test]
    fn pinned_order_only_reorders_the_active_profile() {
        let mut entries = vec![
            PinnedRemotePath {
                profile_id: "p1".to_string(),
                path: "/a".to_string(),
            },
            PinnedRemotePath {
                profile_id: "p2".to_string(),
                path: "/x".to_string(),
            },
            PinnedRemotePath {
                profile_id: "p1".to_string(),
                path: "/b".to_string(),
            },
            PinnedRemotePath {
                profile_id: "p1".to_string(),
                path: "/c".to_string(),
            },
        ];
        let order = vec!["/b".to_string(), "/c".to_string(), "/a".to_string()];
        assert!(super::apply_pinned_order(&mut entries, "p1", &order));
        let p1: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.profile_id == "p1")
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(p1, vec!["/b", "/c", "/a"]);
        assert_eq!(entries[1].profile_id, "p2");
        assert_eq!(entries[1].path, "/x");

        let order = vec!["/a".to_string(), "/b".to_string(), "/c".to_string()];
        assert!(super::apply_pinned_order(&mut entries, "p1", &order));
        assert!(!super::apply_pinned_order(&mut entries, "p1", &order));
        assert!(!super::apply_pinned_order(
            &mut entries,
            "p1",
            &["/a".to_string(), "/b".to_string()],
        ));
        assert!(!super::apply_pinned_order(
            &mut entries,
            "missing",
            &["/a".to_string()],
        ));
    }

    #[test]
    fn pinned_paths_are_normalized_and_deduplicated() {
        let dir = TempDir::new("pins");
        fs::write(
            dir.path(),
            br#"{"version":1,"pinned_paths":[{"profile_id":"p1","path":" /home/user/project/ "},{"profile_id":"p1","path":"/home/user/project"},{"profile_id":"","path":"/a"},{"profile_id":"p2","path":"relative"},{"profile_id":"p2","path":"/"}]}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(
            store.settings().pinned_paths,
            vec![
                PinnedRemotePath {
                    profile_id: "p1".to_string(),
                    path: "/home/user/project".to_string(),
                },
                PinnedRemotePath {
                    profile_id: "p2".to_string(),
                    path: "/".to_string(),
                },
            ]
        );
    }
    #[test]
    fn font_families_are_trimmed_and_blank_becomes_default() {
        let dir = TempDir::new("fonts");
        fs::write(
            dir.path(),
            br#"{"version":1,"ui_font_family":"  Segoe UI  ","mono_font_family":"   "}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert_eq!(store.settings().ui_font_family.as_deref(), Some("Segoe UI"));
        assert_eq!(store.settings().mono_font_family, None);
    }
    #[test]
    fn saved_tabs_roundtrip_and_sanitize() {
        let dir = TempDir::new("tabs");
        let tabs = SavedTabs {
            active: 2,
            items: vec![
                SavedTab::Home,
                SavedTab::Remote {
                    profile_id: "p1".to_string(),
                    path: "/home/user/project/".to_string(),
                    back: vec!["/home/user".to_string(), "relative".to_string()],
                    forward: Vec::new(),
                },
                SavedTab::Settings {
                    section: "appearance".to_string(),
                },
                SavedTab::Remote {
                    profile_id: String::new(),
                    path: "/x".to_string(),
                    back: Vec::new(),
                    forward: Vec::new(),
                },
                SavedTab::Settings {
                    section: "about".to_string(),
                },
                SavedTab::WhatsNew {
                    version: "0.1.2".to_string(),
                    published_at: "2026-12-28T10:00:00Z".to_string(),
                    notes: "- note".to_string(),
                },
            ],
        };
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store.update(|settings| settings.tabs = Some(tabs)).unwrap();
        let saved = store.settings().tabs.clone().unwrap();
        assert_eq!(saved.active, 2);
        assert_eq!(
            saved.items,
            vec![
                SavedTab::Home,
                SavedTab::Remote {
                    profile_id: "p1".to_string(),
                    path: "/home/user/project".to_string(),
                    back: vec!["/home/user".to_string()],
                    forward: Vec::new(),
                },
                SavedTab::Settings {
                    section: "appearance".to_string(),
                },
                SavedTab::WhatsNew {
                    version: "0.1.2".to_string(),
                    published_at: "2026-12-28T10:00:00Z".to_string(),
                    notes: "- note".to_string(),
                },
            ]
        );
        let (reopened, _) = SettingsStore::open(dir.path(), fixed_clock());
        assert_eq!(reopened.settings().tabs, Some(saved));
    }
    #[test]
    fn legacy_search_max_results_field_is_ignored() {
        let dir = TempDir::new("search-limit-legacy");
        let legacy = r#"{"version":1,"show_hidden":false,"search_max_results":100000}"#;
        fs::write(dir.path(), legacy).unwrap();
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(!store.settings().show_hidden);
        store
            .update(|settings| settings.show_hidden = true)
            .unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path()).unwrap()).unwrap();
        assert!(saved.get("search_max_results").is_none());
    }

    #[test]
    fn remember_tabs_off_clears_saved_tabs() {
        let dir = TempDir::new("remember-tabs");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store
            .update(|settings| {
                settings.tabs = Some(SavedTabs {
                    active: 0,
                    items: vec![
                        SavedTab::Home,
                        SavedTab::Settings {
                            section: "about".to_string(),
                        },
                    ],
                });
            })
            .unwrap();
        assert!(store.settings().tabs.is_some());
        store
            .update(|settings| settings.remember_tabs = false)
            .unwrap();
        assert_eq!(store.settings().tabs, None);
        let (reopened, _) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(!reopened.settings().remember_tabs);
        assert_eq!(reopened.settings().tabs, None);
    }

    #[test]
    fn legacy_settings_default_update_schedule_enabled() {
        let dir = TempDir::new("update-schedule-legacy");
        fs::write(
            dir.path(),
            br#"{"version":1,"show_hidden":false,"show_whats_new":false}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let settings = store.settings();
        assert!(!settings.show_hidden);
        assert!(!settings.show_whats_new);
        assert!(settings.update_schedule.auto_check);
        assert_eq!(settings.update_schedule.last_success_at, None);
        assert!(settings.update_schedule.is_due(FIXED_SECS));

        let partial = TempDir::new("update-schedule-partial");
        fs::write(
            partial.path(),
            br#"{"version":1,"update_schedule":{"auto_check":false}}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::open(partial.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(!store.settings().update_schedule.auto_check);
        assert_eq!(store.settings().update_schedule.last_success_at, None);
        assert!(!store.settings().update_schedule.is_due(FIXED_SECS));
    }

    #[test]
    fn update_schedule_roundtrips_restart_boundaries_and_disable() {
        let dir = TempDir::new("update-schedule-roundtrip");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store
            .update(|settings| {
                settings.show_whats_new = false;
                settings.update_schedule.record_success(FIXED_SECS);
            })
            .unwrap();

        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path()).unwrap()).unwrap();
        assert_eq!(saved["update_schedule"]["auto_check"].as_bool(), Some(true));
        assert_eq!(
            saved["update_schedule"]["last_success_at"].as_u64(),
            Some(FIXED_SECS)
        );

        let restart_clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS + 3_600));
        let (mut reopened, notice) = SettingsStore::open(dir.path(), restart_clock);
        assert!(notice.is_none());
        assert!(!reopened.settings().show_whats_new);
        let schedule = reopened.settings().update_schedule.clone();
        assert!(schedule.auto_check);
        assert_eq!(schedule.last_success_at, Some(FIXED_SECS));
        // Same-day restart and exact 24-hour boundary.
        assert!(!schedule.is_due(FIXED_SECS + 3_600));
        assert!(!schedule.is_due(FIXED_SECS + 86_399));
        assert!(schedule.is_due(FIXED_SECS + 86_400));
        // Clock rollback must not leave the schedule blocked in the future.
        assert!(schedule.is_due(FIXED_SECS - 1));

        reopened
            .update(|settings| settings.update_schedule.auto_check = false)
            .unwrap();
        let (disabled, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        assert!(!disabled.settings().update_schedule.auto_check);
        assert!(!disabled.settings().show_whats_new);
        assert!(
            !disabled
                .settings()
                .update_schedule
                .is_due(FIXED_SECS + 100 * 86_400)
        );
    }

    #[test]
    fn update_schedule_persists_failure_skip_and_snooze_state() {
        let dir = TempDir::new("update-schedule-state");
        let (mut store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        store
            .update(|settings| {
                settings.update_schedule.record_failure(FIXED_SECS);
                settings.update_schedule.skip("0.1.9");
                settings.update_schedule.snooze("0.2.0", FIXED_SECS);
            })
            .unwrap();

        let (reopened, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let schedule = &reopened.settings().update_schedule;
        assert!(!schedule.is_due(FIXED_SECS + 3_599));
        assert!(schedule.is_due(FIXED_SECS + 3_600));
        assert!(schedule.is_skipped("0.1.9"));
        assert!(!schedule.is_skipped("0.2.0"));
        assert!(!schedule.can_notify("0.1.9", FIXED_SECS));
        assert!(!schedule.can_notify("0.2.0", FIXED_SECS));
        assert!(!schedule.can_notify("0.2.0", FIXED_SECS + 86_399));
        assert!(schedule.can_notify("0.2.0", FIXED_SECS + 86_400));
        assert!(schedule.can_notify("0.2.1", FIXED_SECS));
    }

    #[test]
    fn future_update_schedule_timestamp_does_not_block_checks() {
        let dir = TempDir::new("update-schedule-future");
        let future = FIXED_SECS + 30 * 86_400;
        let legacy = serde_json::json!({
            "version": 1,
            "update_schedule": {
                "auto_check": true,
                "last_success_at": future,
            }
        });
        fs::write(dir.path(), legacy.to_string()).unwrap();
        let (store, notice) = SettingsStore::open(dir.path(), fixed_clock());
        assert!(notice.is_none());
        let schedule = &store.settings().update_schedule;
        assert_eq!(schedule.last_success_at, Some(future));
        assert!(schedule.is_due(FIXED_SECS));
    }
}
