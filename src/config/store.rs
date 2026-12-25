//! `profiles.json` persistence and CRUD (US-101, US-106, IA §3.8).
//!
//! * Writes are atomic: serialize to `<file>.tmp` in the same directory, then
//!   rename over the target, so a crash can never leave a half-written file.
//! * A missing file is an empty list. A file that cannot be read or parsed is
//!   never overwritten: it is moved aside to `profiles.json.bak` (a timestamped
//!   name when that backup already exists) and the store starts empty, with a
//!   [`StoreNotice`] for the UI toast (US-106 AC3; the M4 startup dialog will
//!   build on the same backup path).
//! * Creating, updating and deleting profiles persists immediately, and the
//!   in-memory list is rolled back if the write fails.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::config::Clock;
use crate::config::paths as path_util;
use crate::config::profile::{PROFILES_FORMAT_VERSION, Profile, ProfileId, ValidatedProfile};
use crate::credentials::{CredentialError, CredentialKind, CredentialStore};

/// On-disk document `{"version": 1, "profiles": [...]}`.
#[derive(Debug, Serialize, Deserialize)]
struct ProfilesFile {
    version: u32,
    #[serde(default)]
    profiles: Vec<Profile>,
}

/// A configuration file that failed the read-only startup check (M4-3).
///
/// [`ProfileStore::inspect`] and [`SettingsStore::inspect`](crate::config::SettingsStore::inspect)
/// never create, move or rename files; they only report the original path and
/// the backup path that "备份并重建" would use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProblem {
    /// The unreadable or invalid file.
    pub path: PathBuf,
    /// Preview of the backup target (`<file>.bak`, or a timestamped name when
    /// that already exists). Recomputed again when the backup is performed.
    pub backup_path: PathBuf,
}

impl ConfigProblem {
    /// Builds a problem description with the backup path preview for `path`.
    /// Performs no filesystem changes.
    pub fn preview(path: impl Into<PathBuf>, unix_secs: u64) -> Self {
        let path = path.into();
        let backup_path = preview_backup_path(&path, unix_secs);
        Self { path, backup_path }
    }
}

impl ProfileStore {
    /// Read-only startup validation for `profiles.json`.
    ///
    /// Returns `None` when the file is missing or valid (same acceptance rule
    /// as [`ProfileStore::open`]), and `Some` when it exists but cannot be
    /// read, parsed, or has an unsupported version. Nothing is backed up,
    /// overwritten or renamed here (US-605 AC4).
    pub fn inspect(path: &Path, unix_secs: u64) -> Option<ConfigProblem> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => return Some(ConfigProblem::preview(path, unix_secs)),
        };
        match serde_json::from_slice::<ProfilesFile>(&bytes) {
            Ok(file) if file.version == PROFILES_FORMAT_VERSION => None,
            _ => Some(ConfigProblem::preview(path, unix_secs)),
        }
    }
}

/// Outcome reported once when the store had to recover from a bad file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreNotice {
    /// Simplified Chinese message for a toast / banner.
    pub message: String,
    /// Where the unreadable file was moved or copied to, if that worked.
    pub backup_path: Option<PathBuf>,
}

/// Error from a profile store operation.
#[derive(Debug)]
pub enum StoreError {
    /// The profile id is not in the store.
    ProfileNotFound(ProfileId),
    /// The file could not be written / backed up.
    Io {
        /// What was being attempted, in Chinese.
        context: &'static str,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// JSON serialization failed (should not happen for valid profiles).
    Serialize(String),
}

impl StoreError {
    /// Simplified Chinese message for the UI.
    pub fn user_message(&self) -> String {
        match self {
            StoreError::ProfileNotFound(id) => {
                format!("连接配置不存在（{}）", id.as_str())
            }
            StoreError::Io { context, source } => format!("{context}失败：{source}"),
            StoreError::Serialize(detail) => format!("序列化连接配置失败：{detail}"),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Plaintext secrets typed in the connection dialog for one save operation.
///
/// `None` or an empty string means "leave the saved secret unchanged" — the
/// edit dialog shows "已保存（留空则不修改）" in that case. The values are
/// only passed to the [`CredentialStore`]; they are never written to
/// `profiles.json`.
#[derive(Clone, Default)]
pub struct SecretInput {
    /// Password typed in the dialog (password auth).
    pub password: Option<String>,
    /// Key passphrase typed in the dialog (private-key auth).
    pub passphrase: Option<String>,
}

impl fmt::Debug for SecretInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretInput")
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Result of [`ProfileStore::delete`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteOutcome {
    /// The removed profile.
    pub removed: Profile,
    /// Credential cleanup failures (the profile is deleted regardless, and
    /// the user can be warned with a toast).
    pub credential_warnings: Vec<String>,
}

/// Persistent connection profile store (`%APPDATA%\RemoteFileManager\profiles.json`).
pub struct ProfileStore {
    path: PathBuf,
    file: ProfilesFile,
    credentials: Arc<dyn CredentialStore>,
    clock: Arc<dyn Clock>,
}

impl ProfileStore {
    /// Opens (or creates in memory) the store at `path`.
    ///
    /// Returns the store plus an optional [`StoreNotice`] when an unreadable
    /// or unsupported file had to be backed up and replaced by an empty list.
    /// The notice is meant for a one-time toast (US-106 AC3).
    pub fn open(
        path: impl Into<PathBuf>,
        credentials: Arc<dyn CredentialStore>,
        clock: Arc<dyn Clock>,
    ) -> (Self, Option<StoreNotice>) {
        let path = path.into();
        let empty = || ProfilesFile {
            version: PROFILES_FORMAT_VERSION,
            profiles: Vec::new(),
        };

        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (
                    Self {
                        path,
                        file: empty(),
                        credentials,
                        clock,
                    },
                    None,
                );
            }
            Err(error) => {
                let notice = backup_corrupt_file(&path, &clock);
                return (
                    Self {
                        path,
                        file: empty(),
                        credentials,
                        clock,
                    },
                    Some(StoreNotice {
                        message: match &notice.backup_path {
                            Some(backup) => format!(
                                "连接配置文件无法读取（{}），已备份为 {} 并重新开始。",
                                error,
                                backup.display()
                            ),
                            None => format!(
                                "连接配置文件无法读取（{error}），且备份失败，已以空配置继续。"
                            ),
                        },
                        backup_path: notice.backup_path,
                    }),
                );
            }
        };

        match serde_json::from_slice::<ProfilesFile>(&bytes) {
            Ok(file) if file.version == PROFILES_FORMAT_VERSION => (
                Self {
                    path,
                    file,
                    credentials,
                    clock,
                },
                None,
            ),
            Ok(file) => {
                let notice = backup_with_message(
                    &path,
                    &clock,
                    &format!(
                        "连接配置版本不受支持（{}，当前支持 {}），已备份为 {{}} 并重新开始。",
                        file.version, PROFILES_FORMAT_VERSION
                    ),
                );
                (
                    Self {
                        path,
                        file: empty(),
                        credentials,
                        clock,
                    },
                    Some(notice),
                )
            }
            Err(error) => {
                let notice = backup_with_message(
                    &path,
                    &clock,
                    &format!("连接配置文件已损坏，无法解析（{error}），已备份为 {{}} 并重新开始。"),
                );
                (
                    Self {
                        path,
                        file: empty(),
                        credentials,
                        clock,
                    },
                    Some(notice),
                )
            }
        }
    }

    /// Path of the `profiles.json` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The credential store used for remembered secrets and delete cleanup.
    pub fn credentials(&self) -> &Arc<dyn CredentialStore> {
        &self.credentials
    }

    /// All profiles in file order.
    pub fn profiles(&self) -> &[Profile] {
        &self.file.profiles
    }

    /// Number of saved profiles.
    pub fn len(&self) -> usize {
        self.file.profiles.len()
    }

    /// `true` when no profile is saved.
    pub fn is_empty(&self) -> bool {
        self.file.profiles.is_empty()
    }

    /// Looks up a profile by id.
    pub fn get(&self, id: &ProfileId) -> Option<&Profile> {
        self.file.profiles.iter().find(|profile| &profile.id == id)
    }

    /// Creates and persists a new profile (US-101). The returned profile has a
    /// fresh id and `last_used_at = None`.
    pub fn create(&mut self, valid: ValidatedProfile) -> Result<Profile, StoreError> {
        let profile = Profile {
            id: ProfileId::generate(),
            name: valid.name,
            host: valid.host,
            port: valid.port,
            username: valid.username,
            auth: valid.auth,
            remember_password: valid.remember_password,
            remember_passphrase: valid.remember_passphrase,
            last_used_at: None,
        };
        self.file.profiles.push(profile.clone());
        if let Err(error) = self.persist() {
            self.file.profiles.pop();
            return Err(error);
        }
        Ok(profile)
    }

    /// Updates an existing profile in place (US-106 AC2). The id and
    /// `last_used_at` are preserved; the new fields take effect on the next
    /// connection.
    pub fn update(
        &mut self,
        id: &ProfileId,
        valid: ValidatedProfile,
    ) -> Result<Profile, StoreError> {
        let index = self
            .file
            .profiles
            .iter()
            .position(|profile| &profile.id == id)
            .ok_or_else(|| StoreError::ProfileNotFound(id.clone()))?;
        let previous = self.file.profiles[index].clone();
        let updated = Profile {
            id: id.clone(),
            name: valid.name,
            host: valid.host,
            port: valid.port,
            username: valid.username,
            auth: valid.auth,
            remember_password: valid.remember_password,
            remember_passphrase: valid.remember_passphrase,
            last_used_at: previous.last_used_at.clone(),
        };
        self.file.profiles[index] = updated.clone();
        if let Err(error) = self.persist() {
            self.file.profiles[index] = previous;
            return Err(error);
        }
        Ok(updated)
    }

    /// Duplicates a profile (US-106 AC1): new id, name `"<显示名> 副本"` (or
    /// `"… 副本 2"`, … when taken), `last_used_at = None`.
    ///
    /// Saved credentials are **not** copied: the copy starts with
    /// `remember_password = false` / `remember_passphrase = false`, since
    /// keyring entries are keyed by profile id.
    pub fn duplicate(&mut self, id: &ProfileId) -> Result<Profile, StoreError> {
        let original = self
            .get(id)
            .ok_or_else(|| StoreError::ProfileNotFound(id.clone()))?
            .clone();
        let name = self.unique_copy_name(&original.display_name());
        let copy = Profile {
            id: ProfileId::generate(),
            name: Some(name),
            host: original.host,
            port: original.port,
            username: original.username,
            auth: original.auth,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        };
        self.file.profiles.push(copy.clone());
        if let Err(error) = self.persist() {
            self.file.profiles.pop();
            return Err(error);
        }
        Ok(copy)
    }

    /// Deletes a profile and its remembered credentials (US-106 AC2).
    ///
    /// The profile is removed and persisted first; then both credential kinds
    /// are deleted from the credential store. Credential cleanup failures do
    /// not block the deletion and are reported in
    /// [`DeleteOutcome::credential_warnings`].
    pub fn delete(&mut self, id: &ProfileId) -> Result<DeleteOutcome, StoreError> {
        let index = self
            .file
            .profiles
            .iter()
            .position(|profile| &profile.id == id)
            .ok_or_else(|| StoreError::ProfileNotFound(id.clone()))?;
        let removed = self.file.profiles.remove(index);
        if let Err(error) = self.persist() {
            self.file.profiles.insert(index, removed);
            return Err(error);
        }
        let mut credential_warnings = Vec::new();
        for kind in [CredentialKind::Password, CredentialKind::Passphrase] {
            if let Err(error) = self.credentials.delete(id, kind) {
                credential_warnings.push(format!(
                    "{}：{}",
                    kind.user_label(),
                    error.user_message()
                ));
            }
        }
        Ok(DeleteOutcome {
            removed,
            credential_warnings,
        })
    }

    /// Records a successful connection time (RFC 3339 UTC from the injected
    /// clock) and persists it; used by the home view for "上次连接".
    pub fn record_last_used(&mut self, id: &ProfileId) -> Result<Profile, StoreError> {
        let now = self.clock.now_rfc3339();
        let index = self
            .file
            .profiles
            .iter()
            .position(|profile| &profile.id == id)
            .ok_or_else(|| StoreError::ProfileNotFound(id.clone()))?;
        let previous = self.file.profiles[index].last_used_at.replace(now);
        if let Err(error) = self.persist() {
            self.file.profiles[index].last_used_at = previous;
            return Err(error);
        }
        Ok(self.file.profiles[index].clone())
    }

    /// Stores or clears remembered secrets according to the profile's
    /// `remember_*` flags (US-102 AC3, US-103 AC2).
    ///
    /// * `remember_* = true` and a non-empty secret in `secrets` → saved;
    /// * `remember_* = true` and no new secret → the existing saved secret is
    ///   left unchanged;
    /// * `remember_* = false` → any saved secret is deleted (nothing is
    ///   written);
    /// * the credential kind that does not belong to the auth method is
    ///   deleted, so switching methods never leaves a stale secret behind.
    ///
    /// Errors are returned (readable, no secret content) but never written to
    /// `profiles.json`.
    pub fn sync_credentials(
        &self,
        profile: &Profile,
        secrets: &SecretInput,
    ) -> Result<(), CredentialError> {
        match &profile.auth {
            crate::config::AuthMethod::Password => {
                if profile.remember_password {
                    if let Some(password) = non_empty(secrets.password.as_deref()) {
                        self.credentials
                            .set(&profile.id, CredentialKind::Password, password)?;
                    }
                } else {
                    self.credentials
                        .delete(&profile.id, CredentialKind::Password)?;
                }
                self.credentials
                    .delete(&profile.id, CredentialKind::Passphrase)?;
            }
            crate::config::AuthMethod::PrivateKey { .. } => {
                if profile.remember_passphrase {
                    if let Some(passphrase) = non_empty(secrets.passphrase.as_deref()) {
                        self.credentials.set(
                            &profile.id,
                            CredentialKind::Passphrase,
                            passphrase,
                        )?;
                    }
                } else {
                    self.credentials
                        .delete(&profile.id, CredentialKind::Passphrase)?;
                }
                self.credentials
                    .delete(&profile.id, CredentialKind::Password)?;
            }
        }
        Ok(())
    }

    /// Loads the saved password of a profile (exposed through the credential
    /// store for the connection dialog / "已保存" placeholder).
    pub fn load_password(&self, id: &ProfileId) -> Result<Option<String>, CredentialError> {
        self.credentials.get(id, CredentialKind::Password)
    }

    /// Loads the saved private-key passphrase of a profile.
    pub fn load_passphrase(&self, id: &ProfileId) -> Result<Option<String>, CredentialError> {
        self.credentials.get(id, CredentialKind::Passphrase)
    }

    /// Whether a saved password exists (for the edit dialog hint). Keyring
    /// errors are treated as "not saved" here.
    pub fn has_saved_password(&self, id: &ProfileId) -> bool {
        matches!(
            self.credentials.get(id, CredentialKind::Password),
            Ok(Some(_))
        )
    }

    /// Whether a saved passphrase exists (for the edit dialog hint).
    pub fn has_saved_passphrase(&self, id: &ProfileId) -> bool {
        matches!(
            self.credentials.get(id, CredentialKind::Passphrase),
            Ok(Some(_))
        )
    }

    fn unique_copy_name(&self, base: &str) -> String {
        let taken = |candidate: &str| {
            self.file.profiles.iter().any(|profile| {
                profile
                    .name
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|name| name == candidate)
            })
        };
        let first = format!("{base} 副本");
        if !taken(&first) {
            return first;
        }
        for n in 2..u32::MAX {
            let candidate = format!("{base} 副本 {n}");
            if !taken(&candidate) {
                return candidate;
            }
        }
        first
    }

    fn persist(&mut self) -> Result<(), StoreError> {
        let json = serde_json::to_string_pretty(&self.file)
            .map_err(|error| StoreError::Serialize(error.to_string()))?;
        let mut bytes = json.into_bytes();
        bytes.push(b'\n');
        write_atomic(&self.path, &bytes).map_err(|source| StoreError::Io {
            context: "写入连接配置",
            source,
        })
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}

/// Writes `bytes` to `path` atomically: a sibling `<name>.tmp` file is written
/// (and flushed), then renamed over the target.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let temp = temp_path(path);
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    }
}

/// Chooses a free backup path for any config file: `<file>.bak`, then
/// `<file>.<unix-secs>.bak`, then `<file>.<unix-secs>-<n>.bak`.
fn preview_backup_path(path: &Path, unix_secs: u64) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_util::PROFILES_FILE_NAME.to_string());
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let with_name = |name: String| match dir {
        Some(dir) => dir.join(name),
        None => PathBuf::from(name),
    };
    let first = with_name(format!("{file_name}.bak"));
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

/// Chooses a free backup path for `profiles.json`: `profiles.json.bak`, then
/// `profiles.json.<unix-secs>.bak`, then `profiles.json.<unix-secs>-<n>.bak`.
fn backup_path_for(path: &Path, unix_secs: u64) -> PathBuf {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let with_name = |name: String| match dir {
        Some(dir) => dir.join(name),
        None => PathBuf::from(name),
    };
    let first = with_name(path_util::PROFILES_BACKUP_FILE_NAME.to_string());
    if !first.exists() {
        return first;
    }
    let stamped = with_name(format!("profiles.json.{unix_secs}.bak"));
    if !stamped.exists() {
        return stamped;
    }
    for n in 2..u32::MAX {
        let candidate = with_name(format!("profiles.json.{unix_secs}-{n}.bak"));
        if !candidate.exists() {
            return candidate;
        }
    }
    stamped
}

struct BackupResult {
    backup_path: Option<PathBuf>,
}

/// Moves (or copies) an unreadable file aside. On success the original path is
/// free for a fresh `profiles.json`; the user's bytes survive in the backup.
fn backup_corrupt_file(path: &Path, clock: &Arc<dyn Clock>) -> BackupResult {
    let backup = backup_path_for(path, clock.now_unix_secs());
    let moved = fs::rename(path, &backup).is_ok();
    let copied = !moved && fs::copy(path, &backup).is_ok();
    BackupResult {
        backup_path: (moved || copied).then_some(backup),
    }
}

fn backup_with_message(path: &Path, clock: &Arc<dyn Clock>, template: &str) -> StoreNotice {
    let result = backup_corrupt_file(path, clock);
    let message = match &result.backup_path {
        Some(backup) => template.replace("{}", &backup.display().to_string()),
        None => format!(
            "{}（备份失败，已以空配置继续）",
            template.replace("{}", "<未生成>")
        ),
    };
    StoreNotice {
        message,
        backup_path: result.backup_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::paths::PROFILES_BACKUP_FILE_NAME;
    use crate::config::profile::{AuthMethod, AuthMethodKind, ProfileDraft};
    use crate::credentials::{CredentialStore, FailingCredentialStore, MemoryCredentialStore};
    use std::sync::atomic::{AtomicU32, Ordering};

    const FIXED_SECS: u64 = 1_700_000_000; // 2023-11-14T22:13:20Z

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
            let dir = std::env::temp_dir()
                .join(format!("rfm-store-test-{}-{tag}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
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

    fn draft(name: &str, host: &str, port: &str, user: &str) -> ProfileDraft {
        ProfileDraft {
            name: name.to_string(),
            host: host.to_string(),
            port: port.to_string(),
            username: user.to_string(),
            auth_method: AuthMethodKind::Password,
            key_path: String::new(),
            remember_password: false,
            remember_passphrase: false,
        }
    }

    fn valid(name: &str, host: &str, port: &str, user: &str) -> ValidatedProfile {
        draft(name, host, port, user).validate().unwrap()
    }

    fn memory() -> Arc<MemoryCredentialStore> {
        Arc::new(MemoryCredentialStore::new())
    }

    #[test]
    fn missing_file_opens_as_an_empty_list_without_notice() {
        let dir = TempDir::new("missing");
        let path = dir.path().join("profiles.json");
        let (store, notice) = ProfileStore::open(&path, memory(), fixed_clock());
        assert!(notice.is_none());
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);
        assert_eq!(store.path(), path.as_path());
        assert!(!path.exists(), "opening must not create the file");
    }

    #[test]
    fn create_persists_versioned_json_and_reloads() {
        let dir = TempDir::new("create");
        let path = dir.path().join("profiles.json");
        let creds = memory();
        let (mut store, _) = ProfileStore::open(&path, creds.clone(), fixed_clock());

        let profile = store
            .create(valid("linux-lab", "192.0.2.10", "2222", "user"))
            .unwrap();
        assert_eq!(profile.name.as_deref(), Some("linux-lab"));
        assert_eq!(profile.host, "192.0.2.10");
        assert_eq!(profile.port, 2222);
        assert_eq!(profile.username, "user");
        assert_eq!(profile.auth, AuthMethod::Password);
        assert_eq!(profile.last_used_at, None);
        assert!(!profile.id.as_str().is_empty());

        let text = fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["profiles"][0]["id"], profile.id.as_str());
        assert_eq!(json["profiles"][0]["host"], "192.0.2.10");
        assert_eq!(json["profiles"][0]["port"], 2222);
        assert!(json["profiles"][0].get("password").is_none());
        assert!(json["profiles"][0].get("passphrase").is_none());
        // Security-sensitive strings never appear anywhere in the file.
        for forbidden in ["\"password\":", "\"passphrase\":", "PRIVATE KEY"] {
            assert!(!text.contains(forbidden), "{forbidden} found in {text}");
        }
        assert!(
            !path.with_extension("json.tmp").exists(),
            "temp file must be renamed away"
        );
        assert!(
            !dir.path().join("profiles.json.tmp").exists(),
            "temp file must be renamed away"
        );

        // Reopening from disk returns the same profile (id preserved).
        let (reloaded, notice) = ProfileStore::open(&path, creds, fixed_clock());
        assert!(notice.is_none());
        assert_eq!(reloaded.profiles(), &[profile]);
    }

    #[test]
    fn create_accepts_multiple_profiles_and_keeps_order() {
        let dir = TempDir::new("multi");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let a = store.create(valid("a", "192.0.2.10", "22", "u1")).unwrap();
        let b = store
            .create(valid("b", "192.0.2.11", "2222", "u2"))
            .unwrap();
        let c = store.create(valid("", "192.0.2.12", "22", "u3")).unwrap();
        assert_ne!(a.id, b.id);
        assert_ne!(b.id, c.id);
        assert_eq!(c.display_name(), "u3@192.0.2.12");
        let ids: Vec<&ProfileId> = store.profiles().iter().map(|p| &p.id).collect();
        assert_eq!(ids, vec![&a.id, &b.id, &c.id]);
        assert_eq!(store.get(&b.id), Some(&b));
        assert_eq!(store.get(&ProfileId::from("missing")), None);

        let (reloaded, _) = ProfileStore::open(&path, memory(), fixed_clock());
        assert_eq!(reloaded.len(), 3);
        assert_eq!(reloaded.profiles()[2].id, c.id);
    }

    #[test]
    fn update_preserves_id_and_last_used_and_persists() {
        let dir = TempDir::new("update");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let created = store
            .create(valid("old", "192.0.2.10", "22", "user"))
            .unwrap();
        let used = store.record_last_used(&created.id).unwrap();
        assert_eq!(used.last_used_at.as_deref(), Some("2023-11-14T22:13:20Z"));

        let mut edited = valid("new name", "192.0.2.20", "2200", "other");
        edited.auth = AuthMethod::PrivateKey {
            key_path: "C:\\keys\\id_ed25519".to_string(),
        };
        edited.remember_passphrase = true;
        let updated = store.update(&created.id, edited).unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.name.as_deref(), Some("new name"));
        assert_eq!(updated.host, "192.0.2.20");
        assert_eq!(updated.port, 2200);
        assert_eq!(updated.username, "other");
        assert_eq!(
            updated.auth,
            AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string()
            }
        );
        assert!(updated.remember_passphrase);
        assert!(!updated.remember_password);
        assert_eq!(
            updated.last_used_at.as_deref(),
            Some("2023-11-14T22:13:20Z")
        );

        let (reloaded, _) = ProfileStore::open(&path, memory(), fixed_clock());
        assert_eq!(reloaded.profiles(), &[updated]);
    }

    #[test]
    fn update_unknown_id_is_not_found() {
        let dir = TempDir::new("update-missing");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let err = store
            .update(
                &ProfileId::from("nope"),
                valid("x", "192.0.2.10", "22", "u"),
            )
            .unwrap_err();
        assert!(matches!(&err, StoreError::ProfileNotFound(id) if id.as_str() == "nope"));
        assert!(err.user_message().contains("连接配置不存在"));
        assert!(!path.exists(), "failed update must not create the file");
    }

    #[test]
    fn duplicate_gets_new_id_copy_name_and_no_remember_flags() {
        let dir = TempDir::new("duplicate");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let original = store
            .create({
                let mut v = valid("linux-lab", "192.0.2.10", "2222", "user");
                v.remember_password = true;
                v
            })
            .unwrap();
        store.record_last_used(&original.id).unwrap();

        let copy = store.duplicate(&original.id).unwrap();
        assert_ne!(copy.id, original.id);
        assert_eq!(copy.name.as_deref(), Some("linux-lab 副本"));
        assert_eq!(copy.host, original.host);
        assert_eq!(copy.port, original.port);
        assert_eq!(copy.username, original.username);
        assert_eq!(copy.auth, original.auth);
        assert!(!copy.remember_password);
        assert!(!copy.remember_passphrase);
        assert_eq!(copy.last_used_at, None);
        assert_eq!(store.len(), 2);

        let copy2 = store.duplicate(&original.id).unwrap();
        assert_eq!(copy2.name.as_deref(), Some("linux-lab 副本 2"));
        let copy_of_copy = store.duplicate(&copy.id).unwrap();
        assert_eq!(copy_of_copy.name.as_deref(), Some("linux-lab 副本 副本"));

        // Unnamed profiles copy their fallback display name.
        let unnamed = store.create(valid("", "192.0.2.30", "22", "bob")).unwrap();
        let unnamed_copy = store.duplicate(&unnamed.id).unwrap();
        assert_eq!(unnamed_copy.name.as_deref(), Some("bob@192.0.2.30 副本"));

        // Original is untouched and everything persisted.
        assert_eq!(
            store.get(&original.id).unwrap().name.as_deref(),
            Some("linux-lab")
        );
        let (reloaded, _) = ProfileStore::open(&path, memory(), fixed_clock());
        assert_eq!(reloaded.len(), 6);
        assert_eq!(
            reloaded.get(&copy.id).unwrap().name.as_deref(),
            Some("linux-lab 副本")
        );
    }

    #[test]
    fn duplicate_unknown_id_is_not_found() {
        let dir = TempDir::new("duplicate-missing");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let err = store.duplicate(&ProfileId::from("nope")).unwrap_err();
        assert!(matches!(err, StoreError::ProfileNotFound(_)));
    }

    #[test]
    fn delete_removes_profile_and_both_credentials_of_that_profile_only() {
        let dir = TempDir::new("delete");
        let path = dir.path().join("profiles.json");
        let creds = memory();
        let (mut store, _) = ProfileStore::open(&path, creds.clone(), fixed_clock());
        let a = store.create(valid("a", "192.0.2.10", "22", "u1")).unwrap();
        let b = store.create(valid("b", "192.0.2.11", "22", "u2")).unwrap();
        creds.set_password(&a.id, "pw-a").unwrap();
        creds.set_passphrase(&a.id, "pp-a").unwrap();
        creds.set_password(&b.id, "pw-b").unwrap();

        let outcome = store.delete(&a.id).unwrap();
        assert_eq!(outcome.removed, a);
        assert!(outcome.credential_warnings.is_empty());
        assert_eq!(store.len(), 1);
        assert_eq!(store.get(&a.id), None);
        assert_eq!(store.get(&b.id), Some(&b));
        assert_eq!(creds.get_password(&a.id).unwrap(), None);
        assert_eq!(creds.get_passphrase(&a.id).unwrap(), None);
        assert_eq!(creds.get_password(&b.id).unwrap().as_deref(), Some("pw-b"));

        let (reloaded, _) = ProfileStore::open(&path, memory(), fixed_clock());
        assert_eq!(reloaded.profiles(), std::slice::from_ref(&b));

        let err = store.delete(&a.id).unwrap_err();
        assert!(matches!(err, StoreError::ProfileNotFound(_)));
    }

    #[test]
    fn delete_still_succeeds_when_credential_cleanup_fails() {
        let dir = TempDir::new("delete-fail");
        let path = dir.path().join("profiles.json");
        let creds: Arc<dyn CredentialStore> = Arc::new(FailingCredentialStore);
        let (mut store, _) = ProfileStore::open(&path, creds, fixed_clock());
        let profile = store.create(valid("a", "192.0.2.10", "22", "u1")).unwrap();
        let outcome = store.delete(&profile.id).unwrap();
        assert_eq!(outcome.removed, profile);
        assert_eq!(outcome.credential_warnings.len(), 2);
        assert!(outcome.credential_warnings[0].contains("密码"));
        assert!(outcome.credential_warnings[1].contains("口令"));
        assert!(store.is_empty());
    }

    #[test]
    fn record_last_used_sets_rfc3339_time_and_persists() {
        let dir = TempDir::new("last-used");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let profile = store.create(valid("a", "192.0.2.10", "22", "u1")).unwrap();
        assert_eq!(profile.last_used_at, None);

        let used = store.record_last_used(&profile.id).unwrap();
        assert_eq!(used.last_used_at.as_deref(), Some("2023-11-14T22:13:20Z"));
        let (reloaded, _) = ProfileStore::open(&path, memory(), fixed_clock());
        assert_eq!(
            reloaded.get(&profile.id).unwrap().last_used_at.as_deref(),
            Some("2023-11-14T22:13:20Z")
        );

        let err = store
            .record_last_used(&ProfileId::from("nope"))
            .unwrap_err();
        assert!(matches!(err, StoreError::ProfileNotFound(_)));
    }

    #[test]
    fn corrupt_file_is_backed_up_and_store_starts_empty() {
        let dir = TempDir::new("corrupt");
        let path = dir.path().join("profiles.json");
        let original = "{ this is not valid json";
        fs::write(&path, original).unwrap();
        let creds = memory();
        let (mut store, notice) = ProfileStore::open(&path, creds.clone(), fixed_clock());

        let notice = notice.expect("corrupt file must produce a notice");
        assert!(notice.message.contains("已备份"), "{}", notice.message);
        let backup = notice.backup_path.expect("backup path");
        assert_eq!(
            backup,
            dir.path().join(PROFILES_BACKUP_FILE_NAME),
            "first backup uses profiles.json.bak"
        );
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        assert!(
            !path.exists(),
            "corrupt file is moved aside, not overwritten"
        );
        assert!(store.is_empty());

        // US-106 AC3: the app keeps working and can create new profiles.
        let profile = store
            .create(valid("fresh", "192.0.2.10", "22", "u1"))
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["profiles"][0]["id"], profile.id.as_str());
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    }

    #[test]
    fn corrupt_file_keeps_an_existing_backup_and_uses_a_timestamped_name() {
        let dir = TempDir::new("corrupt-existing-bak");
        let path = dir.path().join("profiles.json");
        let bak = dir.path().join(PROFILES_BACKUP_FILE_NAME);
        fs::write(&bak, "older backup").unwrap();
        fs::write(&path, "still not json").unwrap();

        let (store, notice) = ProfileStore::open(&path, memory(), fixed_clock());
        let notice = notice.unwrap();
        let backup = notice.backup_path.unwrap();
        assert_eq!(backup, dir.path().join("profiles.json.1700000000.bak"));
        assert_eq!(fs::read_to_string(&backup).unwrap(), "still not json");
        assert_eq!(fs::read_to_string(&bak).unwrap(), "older backup");
        assert!(store.is_empty());
    }

    #[test]
    fn unsupported_version_is_backed_up_instead_of_parsed() {
        let dir = TempDir::new("version");
        let path = dir.path().join("profiles.json");
        let newer = r#"{"version": 99, "profiles": []}"#;
        fs::write(&path, newer).unwrap();
        let (store, notice) = ProfileStore::open(&path, memory(), fixed_clock());
        let notice = notice.unwrap();
        assert!(
            notice.message.contains("版本不受支持"),
            "{}",
            notice.message
        );
        let backup = notice.backup_path.unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), newer);
        assert!(!path.exists());
        assert!(store.is_empty());
        assert!(
            fs::read_to_string(dir.path().join(PROFILES_BACKUP_FILE_NAME))
                .is_ok_and(|text| text == newer)
        );
    }

    #[test]
    fn missing_version_field_is_treated_as_corrupt() {
        let dir = TempDir::new("no-version");
        let path = dir.path().join("profiles.json");
        fs::write(&path, r#"{"profiles": []}"#).unwrap();
        let (store, notice) = ProfileStore::open(&path, memory(), fixed_clock());
        assert!(notice.is_some());
        assert!(store.is_empty());
        assert!(dir.path().join(PROFILES_BACKUP_FILE_NAME).exists());
    }

    #[test]
    fn failed_write_rolls_back_in_memory_state() {
        let dir = TempDir::new("rollback");
        let path = dir.path().join("profiles.json");
        let (mut store, _) = ProfileStore::open(&path, memory(), fixed_clock());
        let keep = store
            .create(valid("keep", "192.0.2.10", "22", "u1"))
            .unwrap();

        // A directory at the temp path makes the atomic write fail.
        let temp_blocker = dir.path().join("profiles.json.tmp");
        fs::create_dir_all(&temp_blocker).unwrap();

        let err = store
            .create(valid("drop", "192.0.2.11", "22", "u2"))
            .unwrap_err();
        assert!(matches!(err, StoreError::Io { .. }));
        assert!(err.user_message().contains("写入连接配置失败"));
        assert_eq!(store.profiles(), std::slice::from_ref(&keep));

        let err = store
            .update(&keep.id, valid("changed", "192.0.2.12", "22", "u3"))
            .unwrap_err();
        assert!(matches!(err, StoreError::Io { .. }));
        assert_eq!(store.get(&keep.id).unwrap().name.as_deref(), Some("keep"));

        let err = store.record_last_used(&keep.id).unwrap_err();
        assert!(matches!(err, StoreError::Io { .. }));
        assert_eq!(store.get(&keep.id).unwrap().last_used_at, None);

        let err = store.delete(&keep.id).unwrap_err();
        assert!(matches!(err, StoreError::Io { .. }));
        assert_eq!(store.len(), 1);

        // The file on disk is still the last good version.
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(json["profiles"][0]["name"], "keep");
    }

    #[test]
    fn write_atomic_writes_file_and_leaves_no_temp_file() {
        let dir = TempDir::new("atomic");
        let path = dir.path().join("nested").join("file.json");
        write_atomic(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert!(!dir.path().join("nested").join("file.json.tmp").exists());
    }

    fn password_profile(id: &str) -> Profile {
        Profile {
            id: ProfileId::from(id),
            name: None,
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        }
    }

    fn key_profile(id: &str) -> Profile {
        Profile {
            id: ProfileId::from(id),
            name: None,
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string(),
            },
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        }
    }

    #[test]
    fn sync_credentials_obeys_remember_flags_and_keep_existing_rule() {
        let dir = TempDir::new("sync");
        let path = dir.path().join("profiles.json");
        let creds = memory();
        let (store, _) = ProfileStore::open(&path, creds.clone(), fixed_clock());

        // Not remembered: nothing is written, even when a secret was typed.
        let mut profile = password_profile("p1");
        store
            .sync_credentials(
                &profile,
                &SecretInput {
                    password: Some("typed-but-not-remembered".to_string()),
                    passphrase: None,
                },
            )
            .unwrap();
        assert!(creds.is_empty());

        // Remembered + typed secret → stored.
        profile.remember_password = true;
        store
            .sync_credentials(
                &profile,
                &SecretInput {
                    password: Some("pw-1".to_string()),
                    passphrase: Some("ignored".to_string()),
                },
            )
            .unwrap();
        assert_eq!(
            creds.get_password(&profile.id).unwrap().as_deref(),
            Some("pw-1")
        );
        assert_eq!(creds.get_passphrase(&profile.id).unwrap(), None);

        // Remembered + empty/None secret → existing saved secret is kept.
        for input in [
            SecretInput {
                password: None,
                passphrase: None,
            },
            SecretInput {
                password: Some(String::new()),
                passphrase: None,
            },
        ] {
            store.sync_credentials(&profile, &input).unwrap();
            assert_eq!(
                creds.get_password(&profile.id).unwrap().as_deref(),
                Some("pw-1")
            );
        }

        // Unchecking "remember" deletes the saved secret.
        profile.remember_password = false;
        store
            .sync_credentials(
                &profile,
                &SecretInput {
                    password: Some("pw-2".to_string()),
                    passphrase: None,
                },
            )
            .unwrap();
        assert_eq!(creds.get_password(&profile.id).unwrap(), None);

        // Switching to private key clears a stale password and stores the
        // passphrase when remembered.
        creds.set_password(&profile.id, "stale-pw").unwrap();
        let mut key = key_profile("p1");
        key.remember_passphrase = true;
        store
            .sync_credentials(
                &key,
                &SecretInput {
                    password: Some("ignored".to_string()),
                    passphrase: Some("pp-1".to_string()),
                },
            )
            .unwrap();
        assert_eq!(creds.get_password(&profile.id).unwrap(), None);
        assert_eq!(
            creds.get_passphrase(&profile.id).unwrap().as_deref(),
            Some("pp-1")
        );
        assert!(store.has_saved_passphrase(&profile.id));
        assert!(!store.has_saved_password(&profile.id));
        assert_eq!(
            store.load_passphrase(&profile.id).unwrap().as_deref(),
            Some("pp-1")
        );

        // Switching back to password clears the passphrase.
        store
            .sync_credentials(&password_profile("p1"), &SecretInput::default())
            .unwrap();
        assert_eq!(creds.get_passphrase(&profile.id).unwrap(), None);
        assert!(creds.is_empty());

        // Debug output never leaks secrets.
        let debug = format!(
            "{:?}",
            SecretInput {
                password: Some("top-secret".to_string()),
                passphrase: Some("pp-secret".to_string()),
            }
        );
        assert!(!debug.contains("top-secret"), "{debug}");
        assert!(!debug.contains("pp-secret"), "{debug}");
    }

    #[test]
    fn sync_credentials_propagates_credential_errors_without_losing_profile() {
        let dir = TempDir::new("sync-fail");
        let path = dir.path().join("profiles.json");
        let creds: Arc<dyn CredentialStore> = Arc::new(FailingCredentialStore);
        let (store, _) = ProfileStore::open(&path, creds, fixed_clock());
        let mut profile = password_profile("p1");
        profile.remember_password = true;
        let err = store
            .sync_credentials(
                &profile,
                &SecretInput {
                    password: Some("pw".to_string()),
                    passphrase: None,
                },
            )
            .unwrap_err();
        assert!(err.user_message().contains("Windows 凭据管理器"), "{err}");
        assert_eq!(
            store.load_password(&profile.id).unwrap_err().user_message(),
            "无法访问 Windows 凭据管理器（测试）"
        );
    }

    #[test]
    fn inspect_reports_corruption_without_touching_files() {
        let dir = TempDir::new("inspect");
        let missing = dir.path().join("profiles.json");
        assert_eq!(ProfileStore::inspect(&missing, FIXED_SECS), None);
        assert!(!missing.exists());

        let valid = dir.path().join("valid.json");
        fs::write(&valid, br#"{"version": 1, "profiles": []}"#).unwrap();
        assert_eq!(ProfileStore::inspect(&valid, FIXED_SECS), None);

        let corrupt = dir.path().join("profiles.json");
        fs::write(&corrupt, b"{broken").unwrap();
        let problem = ProfileStore::inspect(&corrupt, FIXED_SECS).unwrap();
        assert_eq!(problem.path, corrupt);
        assert_eq!(problem.backup_path, dir.path().join("profiles.json.bak"));
        assert_eq!(
            fs::read(&corrupt).unwrap(),
            b"{broken",
            "inspect must not overwrite or rename"
        );
        assert!(!problem.backup_path.exists());

        // Preview respects existing backups and unsupported versions.
        let bak = dir.path().join(PROFILES_BACKUP_FILE_NAME);
        fs::write(&bak, b"older").unwrap();
        let problem = ProfileStore::inspect(&corrupt, FIXED_SECS).unwrap();
        assert_eq!(
            problem.backup_path,
            dir.path().join("profiles.json.1700000000.bak")
        );
        fs::write(&corrupt, br#"{"version": 99, "profiles": []}"#).unwrap();
        assert!(ProfileStore::inspect(&corrupt, FIXED_SECS).is_some());

        // A directory in place of the file counts as unreadable.
        let dir_as_file = dir.path().join("dir.json");
        fs::create_dir(&dir_as_file).unwrap();
        assert!(ProfileStore::inspect(&dir_as_file, FIXED_SECS).is_some());
    }
}
