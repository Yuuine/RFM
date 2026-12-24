//! Connection profile model, draft validation and display helpers
//! (US-101, US-104, US-106).
//!
//! `profiles.json` holds only non-secret fields: name, host, port, username,
//! auth method, private key **path**, "remember" flags and `last_used_at`.
//! Passwords, key passphrases and key material live in the Windows Credential
//! Manager (see `crate::credentials`), never in this file.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Version stored in `profiles.json` for forward-compatible evolution.
pub const PROFILES_FORMAT_VERSION: u32 = 1;

/// Default SSH port (US-101 AC1).
pub const DEFAULT_SSH_PORT: u16 = 22;

/// Stable, unique identifier of a connection profile.
///
/// Generated as a random UUID v4 when a profile is created; it is the key used
/// for the profile's Windows Credential Manager entries and for UI selection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileId(String);

impl ProfileId {
    /// Generates a new random identifier (UUID v4).
    pub fn generate() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    /// Wraps an existing identifier (for example from a loaded file or a test).
    pub fn from_string(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Borrows the identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ProfileId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for ProfileId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ProfileId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

/// How a profile authenticates (US-101 AC1).
///
/// Serialized in `profiles.json` as `{"method":"password"}` or
/// `{"method":"private_key","key_path":"C:\\Users\\me\\.ssh\\id_ed25519"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum AuthMethod {
    /// Username + password.
    Password,
    /// Public key file on the local disk (RSA / ECDSA / Ed25519).
    PrivateKey {
        /// Path of the private key file (only the path, never the key itself).
        key_path: String,
    },
}

/// Auth method without the associated key path (for UI radio buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthMethodKind {
    /// Password authentication.
    Password,
    /// Public-key authentication.
    PrivateKey,
}

impl AuthMethodKind {
    /// Chinese label shown in the UI.
    pub fn label(&self) -> &'static str {
        match self {
            AuthMethodKind::Password => "密码",
            AuthMethodKind::PrivateKey => "私钥",
        }
    }
}

impl AuthMethod {
    /// Discards the key path and returns the method kind.
    pub fn kind(&self) -> AuthMethodKind {
        match self {
            AuthMethod::Password => AuthMethodKind::Password,
            AuthMethod::PrivateKey { .. } => AuthMethodKind::PrivateKey,
        }
    }
}

/// A saved connection profile as stored in `profiles.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable unique identifier (also the credential store account key).
    pub id: ProfileId,
    /// Optional display name; `None` (or blank) shows `用户名@主机` (US-101 AC1).
    #[serde(default)]
    pub name: Option<String>,
    /// Host name or IP address.
    pub host: String,
    /// TCP port (1–65535, default 22).
    pub port: u16,
    /// SSH user name.
    pub username: String,
    /// Authentication method (no secrets).
    pub auth: AuthMethod,
    /// "Remember password" checkbox state; the password itself is only in the
    /// Windows Credential Manager.
    #[serde(default)]
    pub remember_password: bool,
    /// "Remember passphrase" checkbox state; the passphrase itself is only in
    /// the Windows Credential Manager.
    #[serde(default)]
    pub remember_passphrase: bool,
    /// RFC 3339 UTC timestamp of the last successful connection, if any.
    #[serde(default)]
    pub last_used_at: Option<String>,
}

impl Profile {
    /// Name shown in the home view / navigation: the saved name, or
    /// `用户名@主机` when the name is blank (US-101 AC1).
    pub fn display_name(&self) -> String {
        match self.name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => format!("{}@{}", self.username, self.host),
        }
    }

    /// `host:port` as shown in the connection list and the host key dialogs.
    pub fn endpoint(&self) -> String {
        format_endpoint(&self.host, self.port)
    }
}

/// Formats `host:port`, bracketing IPv6 literals (`[::1]:22`).
pub fn format_endpoint(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Raw form values of the new/edit connection dialog.
///
/// Kept as strings so that field-level validation can report errors for the
/// port (for example `0`, `70000` or `abc`) and so the UI can bind its text
/// inputs directly. [`ProfileDraft::default`] pre-fills port `22`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDraft {
    /// Name (optional; blank means `用户名@主机`).
    pub name: String,
    /// Host (required).
    pub host: String,
    /// Port as typed (default `22`, range 1–65535).
    pub port: String,
    /// User name (required).
    pub username: String,
    /// Selected authentication method.
    pub auth_method: AuthMethodKind,
    /// Private key path (required when `auth_method` is `PrivateKey`).
    pub key_path: String,
    /// "Remember password" checkbox.
    pub remember_password: bool,
    /// "Remember passphrase" checkbox.
    pub remember_passphrase: bool,
}

impl Default for ProfileDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: DEFAULT_SSH_PORT.to_string(),
            username: String::new(),
            auth_method: AuthMethodKind::Password,
            key_path: String::new(),
            remember_password: false,
            remember_passphrase: false,
        }
    }
}

impl ProfileDraft {
    /// Builds a draft from an existing profile (edit dialog, US-106 AC2).
    pub fn from_profile(profile: &Profile) -> Self {
        let (auth_method, key_path) = match &profile.auth {
            AuthMethod::Password => (AuthMethodKind::Password, String::new()),
            AuthMethod::PrivateKey { key_path } => (AuthMethodKind::PrivateKey, key_path.clone()),
        };
        Self {
            name: profile.name.clone().unwrap_or_default(),
            host: profile.host.clone(),
            port: profile.port.to_string(),
            username: profile.username.clone(),
            auth_method,
            key_path,
            remember_password: profile.remember_password,
            remember_passphrase: profile.remember_passphrase,
        }
    }

    /// Validates the draft (US-101 AC2) and returns field-level Simplified
    /// Chinese messages, or a normalized [`ValidatedProfile`].
    ///
    /// All fields are checked at once so the dialog can show every error in
    /// place. Values are trimmed; a blank name becomes `None`; the "remember"
    /// flag that does not belong to the selected auth method is cleared.
    pub fn validate(&self) -> Result<ValidatedProfile, ValidationErrors> {
        let mut errors = ValidationErrors::default();

        let host = self.host.trim();
        if host.is_empty() {
            errors.host = Some("请输入主机地址".to_string());
        } else if host.chars().any(char::is_whitespace) {
            errors.host = Some("主机地址不能包含空格".to_string());
        }

        let port_text = self.port.trim();
        let port = if port_text.is_empty() {
            errors.port = Some("请输入端口号".to_string());
            None
        } else {
            match port_text.parse::<u16>() {
                Ok(port) if port != 0 => Some(port),
                _ => {
                    errors.port = Some("端口号必须是 1–65535 之间的数字".to_string());
                    None
                }
            }
        };

        let username = self.username.trim();
        if username.is_empty() {
            errors.username = Some("请输入用户名".to_string());
        } else if username.chars().any(char::is_whitespace) {
            errors.username = Some("用户名不能包含空格".to_string());
        }

        let key_path = self.key_path.trim();
        if self.auth_method == AuthMethodKind::PrivateKey && key_path.is_empty() {
            errors.key_path = Some("请选择私钥文件".to_string());
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        // Both checks above passed, so host / port / username are present.
        let (Some(port), false, false) = (port, host.is_empty(), username.is_empty()) else {
            return Err(errors);
        };

        let name = {
            let trimmed = self.name.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        let auth = match self.auth_method {
            AuthMethodKind::Password => AuthMethod::Password,
            AuthMethodKind::PrivateKey => AuthMethod::PrivateKey {
                key_path: key_path.to_string(),
            },
        };
        let (remember_password, remember_passphrase) = match self.auth_method {
            AuthMethodKind::Password => (self.remember_password, false),
            AuthMethodKind::PrivateKey => (false, self.remember_passphrase),
        };

        Ok(ValidatedProfile {
            name,
            host: host.to_string(),
            port,
            username: username.to_string(),
            auth,
            remember_password,
            remember_passphrase,
        })
    }
}

/// Normalized, validated profile fields returned by [`ProfileDraft::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProfile {
    /// Optional display name; blank input becomes `None`.
    pub name: Option<String>,
    /// Trimmed host.
    pub host: String,
    /// Port in 1–65535.
    pub port: u16,
    /// Trimmed user name.
    pub username: String,
    /// Auth method (with trimmed key path for private keys).
    pub auth: AuthMethod,
    /// Remember password (false for private-key profiles).
    pub remember_password: bool,
    /// Remember passphrase (false for password profiles).
    pub remember_passphrase: bool,
}

/// Field-level validation errors (Simplified Chinese, shown under each input).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ValidationErrors {
    /// Error under the host field.
    pub host: Option<String>,
    /// Error under the port field.
    pub port: Option<String>,
    /// Error under the username field.
    pub username: Option<String>,
    /// Error under the private key path field.
    pub key_path: Option<String>,
}

impl ValidationErrors {
    /// `true` when no field has an error.
    pub fn is_empty(&self) -> bool {
        self.host.is_none()
            && self.port.is_none()
            && self.username.is_none()
            && self.key_path.is_none()
    }

    /// All present errors with their field, in form order.
    pub fn fields(&self) -> Vec<(ProfileField, &str)> {
        let mut list = Vec::new();
        if let Some(message) = &self.host {
            list.push((ProfileField::Host, message.as_str()));
        }
        if let Some(message) = &self.port {
            list.push((ProfileField::Port, message.as_str()));
        }
        if let Some(message) = &self.username {
            list.push((ProfileField::Username, message.as_str()));
        }
        if let Some(message) = &self.key_path {
            list.push((ProfileField::KeyPath, message.as_str()));
        }
        list
    }

    /// First error message, for a compact toast/summary.
    pub fn first_message(&self) -> Option<&str> {
        self.fields().first().map(|(_, message)| *message)
    }
}

/// Identifies the form field an error belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    /// Host input.
    Host,
    /// Port input.
    Port,
    /// Username input.
    Username,
    /// Private key path input.
    KeyPath,
}

impl ProfileField {
    /// Chinese field label.
    pub fn label(&self) -> &'static str {
        match self {
            ProfileField::Host => "主机",
            ProfileField::Port => "端口",
            ProfileField::Username => "用户名",
            ProfileField::KeyPath => "私钥文件",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_draft() -> ProfileDraft {
        ProfileDraft {
            name: "  linux-lab  ".to_string(),
            host: " 192.0.2.10 ".to_string(),
            port: " 2222 ".to_string(),
            username: " user ".to_string(),
            auth_method: AuthMethodKind::Password,
            key_path: String::new(),
            remember_password: true,
            remember_passphrase: true,
        }
    }

    #[test]
    fn default_draft_prefills_port_22_and_password_auth() {
        let draft = ProfileDraft::default();
        assert_eq!(draft.port, "22");
        assert_eq!(draft.auth_method, AuthMethodKind::Password);
        assert!(!draft.remember_password);
        assert!(!draft.remember_passphrase);
    }

    #[test]
    fn valid_password_draft_is_normalized() {
        let valid = valid_draft().validate().unwrap();
        assert_eq!(valid.name.as_deref(), Some("linux-lab"));
        assert_eq!(valid.host, "192.0.2.10");
        assert_eq!(valid.port, 2222);
        assert_eq!(valid.username, "user");
        assert_eq!(valid.auth, AuthMethod::Password);
        // The passphrase flag does not apply to password auth and is cleared.
        assert!(valid.remember_password);
        assert!(!valid.remember_passphrase);
    }

    #[test]
    fn blank_name_becomes_none() {
        let mut draft = valid_draft();
        draft.name = "   ".to_string();
        let valid = draft.validate().unwrap();
        assert_eq!(valid.name, None);
    }

    #[test]
    fn default_port_22_is_accepted() {
        let mut draft = valid_draft();
        draft.port = "22".to_string();
        assert_eq!(draft.validate().unwrap().port, 22);
        draft.port = "65535".to_string();
        assert_eq!(draft.validate().unwrap().port, 65535);
        draft.port = "1".to_string();
        assert_eq!(draft.validate().unwrap().port, 1);
    }

    #[test]
    fn empty_required_fields_produce_field_level_chinese_errors() {
        let draft = ProfileDraft::default();
        let errors = draft.validate().unwrap_err();
        assert_eq!(errors.host.as_deref(), Some("请输入主机地址"));
        assert_eq!(errors.username.as_deref(), Some("请输入用户名"));
        assert_eq!(errors.port, None); // default "22" is valid
        assert_eq!(errors.key_path, None); // password auth
        assert!(!errors.is_empty());

        let fields = errors.fields();
        assert_eq!(
            fields.iter().map(|(f, _)| *f).collect::<Vec<_>>(),
            vec![ProfileField::Host, ProfileField::Username]
        );
        assert_eq!(fields[0].0.label(), "主机");
        assert_eq!(errors.first_message(), Some("请输入主机地址"));
    }

    #[test]
    fn whitespace_only_required_fields_are_rejected() {
        let mut draft = valid_draft();
        draft.host = "   ".to_string();
        draft.username = "\t".to_string();
        let errors = draft.validate().unwrap_err();
        assert!(errors.host.is_some());
        assert!(errors.username.is_some());
    }

    #[test]
    fn whitespace_inside_host_or_username_is_rejected() {
        let mut draft = valid_draft();
        draft.host = "192.0.2.10 extra".to_string();
        assert!(draft.validate().unwrap_err().host.is_some());
        draft.host = "192.0.2.10".to_string();
        draft.username = "two words".to_string();
        assert!(draft.validate().unwrap_err().username.is_some());
    }

    #[test]
    fn invalid_ports_are_rejected() {
        for bad in ["", " ", "0", "65536", "70000", "abc", "-1", "22.0"] {
            let mut draft = valid_draft();
            draft.port = (*bad).to_string();
            let errors = draft.validate().unwrap_err();
            assert!(errors.port.is_some(), "port {bad:?} should be rejected");
            let expected = if bad.trim().is_empty() {
                "请输入端口号"
            } else {
                "端口号必须是 1–65535 之间的数字"
            };
            assert_eq!(errors.port.as_deref(), Some(expected), "port {bad:?}");
            assert!(errors.host.is_none());
            assert!(errors.username.is_none());
        }
        // Surrounding whitespace is trimmed before parsing.
        let mut draft = valid_draft();
        draft.port = " 22 ".to_string();
        assert_eq!(draft.validate().unwrap().port, 22);
    }

    #[test]
    fn private_key_requires_key_path() {
        let mut draft = valid_draft();
        draft.auth_method = AuthMethodKind::PrivateKey;
        draft.key_path = "  ".to_string();
        let errors = draft.validate().unwrap_err();
        assert_eq!(errors.key_path.as_deref(), Some("请选择私钥文件"));
        let fields = errors.fields();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].0, ProfileField::KeyPath);
        assert_eq!(fields[0].0.label(), "私钥文件");
    }

    #[test]
    fn private_key_draft_keeps_trimmed_path_and_clears_password_flag() {
        let mut draft = valid_draft();
        draft.auth_method = AuthMethodKind::PrivateKey;
        draft.key_path = "  C:\\keys\\id_ed25519  ".to_string();
        draft.remember_passphrase = true;
        let valid = draft.validate().unwrap();
        assert_eq!(
            valid.auth,
            AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string()
            }
        );
        assert!(!valid.remember_password);
        assert!(valid.remember_passphrase);
    }

    #[test]
    fn display_name_uses_custom_name_or_username_at_host() {
        let mut profile = Profile {
            id: ProfileId::from("p1"),
            name: Some("linux-lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        };
        assert_eq!(profile.display_name(), "linux-lab");
        assert_eq!(profile.endpoint(), "192.0.2.10:22");

        profile.name = None;
        assert_eq!(profile.display_name(), "user@192.0.2.10");
        profile.name = Some("   ".to_string());
        assert_eq!(profile.display_name(), "user@192.0.2.10");
        profile.port = 2222;
        assert_eq!(profile.endpoint(), "192.0.2.10:2222");
    }

    #[test]
    fn endpoint_brackets_ipv6_literals() {
        assert_eq!(format_endpoint("::1", 22), "[::1]:22");
        assert_eq!(format_endpoint("[::1]", 22), "[::1]:22");
        assert_eq!(format_endpoint("192.0.2.10", 22), "192.0.2.10:22");
    }

    #[test]
    fn profile_json_contains_no_secret_fields() {
        let profile = Profile {
            id: ProfileId::from("p1"),
            name: Some("lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 2222,
            username: "user".to_string(),
            auth: AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string(),
            },
            remember_password: false,
            remember_passphrase: true,
            last_used_at: Some("2023-11-14T22:13:20Z".to_string()),
        };
        let json = serde_json::to_string(&profile).unwrap();
        for expected in [
            "\"id\":\"p1\"",
            "\"host\":\"192.0.2.10\"",
            "\"port\":2222",
            "\"method\":\"private_key\"",
            "\"key_path\":\"C:\\\\keys\\\\id_ed25519\"",
            "\"remember_passphrase\":true",
            "\"last_used_at\":\"2023-11-14T22:13:20Z\"",
        ] {
            assert!(json.contains(expected), "missing {expected} in {json}");
        }
        // `remember_password` / `remember_passphrase` are flags, not secrets;
        // only secret-bearing field names / material must be absent.
        for forbidden in ["\"password\":", "\"passphrase\":", "secret", "PRIVATE KEY"] {
            assert!(!json.contains(forbidden), "{json}");
        }
        let parsed: Profile = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, profile);
    }

    #[test]
    fn auth_method_roundtrips_both_forms() {
        let password: AuthMethod = serde_json::from_str("{\"method\":\"password\"}").unwrap();
        assert_eq!(password, AuthMethod::Password);
        let key: AuthMethod = serde_json::from_str(
            "{\"method\":\"private_key\",\"key_path\":\"C:\\\\keys\\\\id_ed25519\"}",
        )
        .unwrap();
        assert_eq!(key.kind(), AuthMethodKind::PrivateKey);
        assert_eq!(
            key,
            AuthMethod::PrivateKey {
                key_path: "C:\\keys\\id_ed25519".to_string()
            }
        );
        assert_eq!(
            serde_json::to_string(&AuthMethod::Password).unwrap(),
            "{\"method\":\"password\"}"
        );
    }

    #[test]
    fn draft_from_profile_roundtrips() {
        let mut draft = valid_draft();
        draft.auth_method = AuthMethodKind::PrivateKey;
        draft.key_path = "C:\\keys\\id_ed25519".to_string();
        draft.remember_passphrase = true;
        let valid = draft.validate().unwrap();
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
        let roundtrip = ProfileDraft::from_profile(&profile);
        assert_eq!(roundtrip.name, "linux-lab");
        assert_eq!(roundtrip.host, "192.0.2.10");
        assert_eq!(roundtrip.port, "2222");
        assert_eq!(roundtrip.username, "user");
        assert_eq!(roundtrip.auth_method, AuthMethodKind::PrivateKey);
        assert_eq!(roundtrip.key_path, "C:\\keys\\id_ed25519");
        assert!(!roundtrip.remember_password);
        assert!(roundtrip.remember_passphrase);
    }

    #[test]
    fn profile_id_is_unique_and_serializes_transparently() {
        let a = ProfileId::generate();
        let b = ProfileId::generate();
        assert_ne!(a, b);
        assert_eq!(a.as_str().len(), 36, "UUID v4 string");
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(json, format!("\"{a}\""));
        let back: ProfileId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }
}
