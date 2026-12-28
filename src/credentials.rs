//! Credential storage abstraction (US-102 AC3, US-103 AC2, US-106 AC2).
//!
//! Remembered passwords and private-key passphrases live in the Windows
//! Credential Manager through the `keyring` crate, never in `profiles.json`.
//! Entries are keyed by the profile id and a credential kind:
//!
//! ```text
//! service : RemoteFileManager
//! account : <profile-id>:password | <profile-id>:passphrase
//! ```
//!
//! The engine and the profile store only depend on the [`CredentialStore`]
//! trait, so tests use [`MemoryCredentialStore`] and never touch the real
//! Windows Credential Manager.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use crate::config::ProfileId;

/// Release Windows Credential Manager service (target) name (IA §3.8).
pub const KEYRING_SERVICE: &str = "RemoteFileManager";
/// Debug-build keyring service so development runs never read/write the
/// installed app's saved credentials.
pub const DEV_KEYRING_SERVICE: &str = "RemoteFileManager-dev";

/// Keyring service name for the current build (release `RemoteFileManager`,
/// debug `RemoteFileManager-dev`).
pub fn keyring_service_name() -> &'static str {
    if cfg!(debug_assertions) {
        DEV_KEYRING_SERVICE
    } else {
        KEYRING_SERVICE
    }
}

/// Which secret of a profile is addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CredentialKind {
    /// SSH password (password auth).
    Password,
    /// Private-key passphrase (private-key auth).
    Passphrase,
}

impl CredentialKind {
    /// Suffix of the keyring account name.
    pub fn suffix(&self) -> &'static str {
        match self {
            CredentialKind::Password => "password",
            CredentialKind::Passphrase => "passphrase",
        }
    }

    /// Chinese label used in error messages.
    pub fn user_label(&self) -> &'static str {
        match self {
            CredentialKind::Password => "密码",
            CredentialKind::Passphrase => "口令",
        }
    }
}

/// Keyring account name for a profile credential, e.g. `p1:password`.
pub fn keyring_account(profile_id: &ProfileId, kind: CredentialKind) -> String {
    format!("{}:{}", profile_id.as_str(), kind.suffix())
}

/// Readable credential error. Messages never contain the secret itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialError {
    message: String,
}

impl CredentialError {
    /// Creates an error with a user-facing message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Simplified Chinese message suitable for a toast or dialog.
    pub fn user_message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CredentialError {}

/// Storage for remembered secrets, keyed by profile id.
///
/// `Ok(None)` from [`CredentialStore::get`] means "no saved secret"; failures
/// (credential manager unavailable, access denied, ...) are returned as
/// [`CredentialError`] with a readable message and must not crash the caller.
pub trait CredentialStore: Send + Sync {
    /// Saves (or replaces) the secret of `kind` for `profile_id`.
    fn set(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
        secret: &str,
    ) -> Result<(), CredentialError>;

    /// Loads the saved secret, or `Ok(None)` when none is stored.
    fn get(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
    ) -> Result<Option<String>, CredentialError>;

    /// Deletes the saved secret. Deleting a missing entry succeeds.
    fn delete(&self, profile_id: &ProfileId, kind: CredentialKind) -> Result<(), CredentialError>;

    /// Saves the password (convenience wrapper around [`CredentialStore::set`]).
    fn set_password(&self, profile_id: &ProfileId, password: &str) -> Result<(), CredentialError> {
        self.set(profile_id, CredentialKind::Password, password)
    }

    /// Loads the saved password.
    fn get_password(&self, profile_id: &ProfileId) -> Result<Option<String>, CredentialError> {
        self.get(profile_id, CredentialKind::Password)
    }

    /// Deletes the saved password.
    fn delete_password(&self, profile_id: &ProfileId) -> Result<(), CredentialError> {
        self.delete(profile_id, CredentialKind::Password)
    }

    /// Saves the private-key passphrase.
    fn set_passphrase(
        &self,
        profile_id: &ProfileId,
        passphrase: &str,
    ) -> Result<(), CredentialError> {
        self.set(profile_id, CredentialKind::Passphrase, passphrase)
    }

    /// Loads the saved private-key passphrase.
    fn get_passphrase(&self, profile_id: &ProfileId) -> Result<Option<String>, CredentialError> {
        self.get(profile_id, CredentialKind::Passphrase)
    }

    /// Deletes the saved private-key passphrase.
    fn delete_passphrase(&self, profile_id: &ProfileId) -> Result<(), CredentialError> {
        self.delete(profile_id, CredentialKind::Passphrase)
    }

    /// Deletes both the password and the passphrase of a profile (US-106 AC2).
    ///
    /// Both deletions are attempted even when the first one fails; the first
    /// error is returned.
    fn delete_all(&self, profile_id: &ProfileId) -> Result<(), CredentialError> {
        let password = self.delete(profile_id, CredentialKind::Password);
        let passphrase = self.delete(profile_id, CredentialKind::Passphrase);
        password.and(passphrase)
    }
}

/// In-memory [`CredentialStore`] for tests (and for non-persistent sessions).
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    entries: Mutex<HashMap<(ProfileId, CredentialKind), String>>,
}

impl MemoryCredentialStore {
    /// Creates an empty in-memory store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored secrets (test helper).
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// `true` when nothing is stored (test helper).
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(ProfileId, CredentialKind), String>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn set(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
        secret: &str,
    ) -> Result<(), CredentialError> {
        self.lock()
            .insert((profile_id.clone(), kind), secret.to_string());
        Ok(())
    }

    fn get(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
    ) -> Result<Option<String>, CredentialError> {
        Ok(self.lock().get(&(profile_id.clone(), kind)).cloned())
    }

    fn delete(&self, profile_id: &ProfileId, kind: CredentialKind) -> Result<(), CredentialError> {
        self.lock().remove(&(profile_id.clone(), kind));
        Ok(())
    }
}

fn map_keyring_error(action: &str, kind: CredentialKind, error: keyring::Error) -> CredentialError {
    let reason = match &error {
        keyring::Error::NoDefaultStore => "Windows 凭据管理器不可用".to_string(),
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            "无法访问 Windows 凭据管理器".to_string()
        }
        other => format!("Windows 凭据管理器错误：{other}"),
    };
    CredentialError::new(format!("{action}{}失败：{reason}", kind.user_label()))
}

/// Windows Credential Manager backed store (`keyring` 4.2.0).
///
/// Uses [`keyring_service_name`] (release `RemoteFileManager`, debug
/// `RemoteFileManager-dev`); each profile has at most one `password` and one
/// `passphrase` entry. The store is only touched when a
/// method is called; constructing it is side-effect free.
#[derive(Debug, Clone)]
pub struct KeyringCredentialStore {
    service: String,
}

impl Default for KeyringCredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyringCredentialStore {
    /// Store using the build-specific application service name.
    pub fn new() -> Self {
        Self::with_service(keyring_service_name())
    }

    /// Store using an explicit service name (tests or isolated namespaces).
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The credential manager service / target name in use.
    pub fn service(&self) -> &str {
        &self.service
    }

    fn entry(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
    ) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service, &keyring_account(profile_id, kind))
            .map_err(|error| map_keyring_error("访问", kind, error))
    }
}

impl CredentialStore for KeyringCredentialStore {
    fn set(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
        secret: &str,
    ) -> Result<(), CredentialError> {
        let entry = self.entry(profile_id, kind)?;
        entry
            .set_password(secret)
            .map_err(|error| map_keyring_error("保存", kind, error))
    }

    fn get(
        &self,
        profile_id: &ProfileId,
        kind: CredentialKind,
    ) -> Result<Option<String>, CredentialError> {
        let entry = self.entry(profile_id, kind)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_keyring_error("读取", kind, error)),
        }
    }

    fn delete(&self, profile_id: &ProfileId, kind: CredentialKind) -> Result<(), CredentialError> {
        let entry = self.entry(profile_id, kind)?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            // Deleting a missing entry is a successful no-op.
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_keyring_error("删除", kind, error)),
        }
    }
}

/// Store whose operations always fail; used by unit tests to exercise error
/// propagation without touching the real Windows Credential Manager.
#[cfg(test)]
pub(crate) struct FailingCredentialStore;

#[cfg(test)]
impl CredentialStore for FailingCredentialStore {
    fn set(
        &self,
        _profile_id: &ProfileId,
        _kind: CredentialKind,
        _secret: &str,
    ) -> Result<(), CredentialError> {
        Err(CredentialError::new("Windows 凭据管理器不可用（测试）"))
    }

    fn get(
        &self,
        _profile_id: &ProfileId,
        _kind: CredentialKind,
    ) -> Result<Option<String>, CredentialError> {
        Err(CredentialError::new("无法访问 Windows 凭据管理器（测试）"))
    }

    fn delete(
        &self,
        _profile_id: &ProfileId,
        _kind: CredentialKind,
    ) -> Result<(), CredentialError> {
        Err(CredentialError::new("无法删除凭据（测试）"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> ProfileId {
        ProfileId::from(name)
    }

    #[test]
    fn account_names_are_scoped_by_profile_and_kind() {
        assert_eq!(KEYRING_SERVICE, "RemoteFileManager");
        assert_eq!(DEV_KEYRING_SERVICE, "RemoteFileManager-dev");
        assert_eq!(
            keyring_service_name(),
            if cfg!(debug_assertions) {
                DEV_KEYRING_SERVICE
            } else {
                KEYRING_SERVICE
            }
        );
        assert_eq!(
            keyring_account(&id("p1"), CredentialKind::Password),
            "p1:password"
        );
        assert_eq!(
            keyring_account(&id("p1"), CredentialKind::Passphrase),
            "p1:passphrase"
        );
        assert_ne!(
            keyring_account(&id("p1"), CredentialKind::Password),
            keyring_account(&id("p2"), CredentialKind::Password)
        );
        assert_eq!(CredentialKind::Password.suffix(), "password");
        assert_eq!(CredentialKind::Passphrase.suffix(), "passphrase");
        assert_eq!(CredentialKind::Password.user_label(), "密码");
        assert_eq!(CredentialKind::Passphrase.user_label(), "口令");
    }

    #[test]
    fn keyring_store_construction_does_not_touch_the_credential_manager() {
        let store = KeyringCredentialStore::new();
        assert_eq!(store.service(), keyring_service_name());
        let custom = KeyringCredentialStore::with_service("RemoteFileManager-test");
        assert_eq!(custom.service(), "RemoteFileManager-test");
        assert_eq!(
            KeyringCredentialStore::default().service(),
            keyring_service_name()
        );
    }

    #[test]
    fn keyring_errors_map_to_readable_messages_without_secrets() {
        let err = map_keyring_error(
            "读取",
            CredentialKind::Password,
            keyring::Error::NoDefaultStore,
        );
        assert!(err.user_message().contains("读取密码失败"), "{err}");
        assert!(
            err.user_message().contains("Windows 凭据管理器不可用"),
            "{err}"
        );
        let err = map_keyring_error(
            "保存",
            CredentialKind::Passphrase,
            keyring::Error::NoDefaultStore,
        );
        assert!(err.user_message().contains("保存口令失败"), "{err}");
        assert!(!err.user_message().contains("hunter2"));
    }

    #[test]
    fn memory_store_roundtrips_and_isolates_entries() {
        let store = MemoryCredentialStore::new();
        assert!(store.is_empty());
        assert_eq!(store.get_password(&id("p1")).unwrap(), None);
        assert_eq!(store.get_passphrase(&id("p1")).unwrap(), None);

        store.set_password(&id("p1"), "pw-1").unwrap();
        store.set_passphrase(&id("p1"), "pp-1").unwrap();
        store.set_password(&id("p2"), "pw-2").unwrap();
        assert_eq!(store.len(), 3);

        assert_eq!(
            store.get_password(&id("p1")).unwrap().as_deref(),
            Some("pw-1")
        );
        assert_eq!(
            store.get_passphrase(&id("p1")).unwrap().as_deref(),
            Some("pp-1")
        );
        assert_eq!(
            store.get_password(&id("p2")).unwrap().as_deref(),
            Some("pw-2")
        );

        // Overwrite replaces the previous secret.
        store.set_password(&id("p1"), "pw-1b").unwrap();
        assert_eq!(
            store.get_password(&id("p1")).unwrap().as_deref(),
            Some("pw-1b")
        );
        assert_eq!(store.len(), 3);

        // Deleting one kind leaves the other intact; deleting again is a no-op.
        store.delete_password(&id("p1")).unwrap();
        assert_eq!(store.get_password(&id("p1")).unwrap(), None);
        assert_eq!(
            store.get_passphrase(&id("p1")).unwrap().as_deref(),
            Some("pp-1")
        );
        store.delete_password(&id("p1")).unwrap();
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn delete_all_removes_both_kinds_for_that_profile_only() {
        let store = MemoryCredentialStore::new();
        store.set_password(&id("p1"), "a").unwrap();
        store.set_passphrase(&id("p1"), "b").unwrap();
        store.set_password(&id("p2"), "c").unwrap();
        store.delete_all(&id("p1")).unwrap();
        assert_eq!(store.get_password(&id("p1")).unwrap(), None);
        assert_eq!(store.get_passphrase(&id("p1")).unwrap(), None);
        assert_eq!(store.get_password(&id("p2")).unwrap().as_deref(), Some("c"));
        // Idempotent.
        store.delete_all(&id("p1")).unwrap();
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn failing_store_returns_readable_errors_without_panicking() {
        let store = FailingCredentialStore;
        let err = store.get_password(&id("p1")).unwrap_err();
        assert!(err.user_message().contains("Windows 凭据管理器"), "{err}");
        let err = store.set_password(&id("p1"), "secret").unwrap_err();
        assert!(err.user_message().contains("不可用"), "{err}");
        assert!(!err.user_message().contains("secret"));
        let err = store.delete_all(&id("p1")).unwrap_err();
        assert!(err.user_message().contains("凭据"), "{err}");
    }
}
