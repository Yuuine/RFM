//! Application-managed `known_hosts` (US-104, US-105).
//!
//! File: `%APPDATA%\RemoteFileManager\known_hosts` — OpenSSH-compatible lines
//! (`host keytype base64 [comment]`, `[host]:port` for non-22 ports, `#`
//! comments allowed). The user's `~/.ssh/known_hosts` is never read or written.
//!
//! * Lookup reuses `russh::keys::known_hosts::known_host_keys_path` (the same
//!   parser Spike S-5 verified) and reports `Match` / `Unknown` / `Changed`.
//!   A host that has a recorded key of a different algorithm than the one the
//!   server now presents is `Changed`, never `Unknown` (US-105).
//! * Learning and updating rewrite the file atomically (`<file>.tmp` +
//!   rename); a failed update leaves the original record untouched.
//! * Changing an existing record is only possible through
//!   [`replace`], which is called after an explicit `UpdateAndContinue`
//!   decision. Only the entries of this `host:port` are replaced; other lines
//!   are preserved.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use russh::keys::known_hosts::known_host_keys_path;
use russh::keys::ssh_key::{HashAlg, PublicKey};

use crate::config::write_atomic;

/// Serializes read-modify-write updates from all tabs' SSH workers.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// OpenSSH-style SHA-256 fingerprint, e.g. `SHA256:Nh0Me49Zh9...`
/// (`SHA256:` + 43 base64 characters without padding).
pub fn fingerprint_sha256(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// SSH algorithm identifier of a public key, e.g. `ssh-ed25519`,
/// `ecdsa-sha2-nistp256` or `ssh-rsa`.
pub fn algorithm_name(key: &PublicKey) -> String {
    key.algorithm().as_str().to_string()
}

/// known_hosts host field: bare `host` for port 22, `[host]:port` otherwise.
pub fn host_field(host: &str, port: u16) -> String {
    let host = host.trim();
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// Result of looking up the server key in the application `known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownHostStatus {
    /// A recorded key for this `host:port` equals the key the server presented.
    Match,
    /// No key is recorded for this `host:port` (first contact).
    Unknown,
    /// The host has recorded keys, but none matches the presented key
    /// (possible man-in-the-middle, US-105).
    Changed {
        /// 1-based line number of the first recorded key.
        line: usize,
        /// Algorithm of the recorded key.
        saved_algorithm: String,
        /// SHA-256 fingerprint of the recorded key.
        saved_fingerprint: String,
    },
}

/// Looks up `key` for `host:port` in `path`.
///
/// A missing file or an empty file yields `Unknown`. A file that cannot be
/// parsed for this host is an error (the connection is refused rather than
/// silently trusting the host).
pub fn lookup(
    path: &Path,
    host: &str,
    port: u16,
    key: &PublicKey,
) -> Result<KnownHostStatus, String> {
    let recorded = known_host_keys_path(host, port, path)
        .map_err(|error| format!("无法读取 known_hosts：{error}"))?;
    if recorded.is_empty() {
        return Ok(KnownHostStatus::Unknown);
    }
    if recorded.iter().any(|(_, known)| known == key) {
        return Ok(KnownHostStatus::Match);
    }
    let (line, saved) = &recorded[0];
    Ok(KnownHostStatus::Changed {
        line: *line,
        saved_algorithm: algorithm_name(saved),
        saved_fingerprint: fingerprint_sha256(saved),
    })
}

/// Records `key` for `host:port` on first contact (TOFU, US-104 AC2).
///
/// Existing lines are preserved; the new entry is appended and the file is
/// written atomically (`<name>.tmp` + rename).
pub fn learn(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entry = format_entry(host, port, key)?;
    let mut content = read_existing(path)?;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&entry);
    content.push('\n');
    write_file(path, &content)
}

/// Replaces every recorded key of `host:port` with `key` (US-105
/// "更新指纹并继续", only after the user explicitly chose
/// `UpdateAndContinue`).
///
/// Entries of other hosts, comments and blank lines are preserved. The update
/// is a single atomic write; on failure the previous record stays intact.
pub fn replace(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entry = format_entry(host, port, key)?;
    let target = host_field(host, port);
    let existing = read_existing(path)?;

    let mut out = String::new();
    for line in existing.lines() {
        match strip_host_from_line(line, &target) {
            LineAction::Keep => {
                out.push_str(line);
                out.push('\n');
            }
            LineAction::Rewrite(rewritten) => {
                out.push_str(&rewritten);
                out.push('\n');
            }
            LineAction::Drop => {}
        }
    }
    out.push_str(&entry);
    out.push('\n');
    write_file(path, &out)
}

enum LineAction {
    Keep,
    Rewrite(String),
    Drop,
}

/// Removes `target` from a known_hosts line's comma-separated host list.
fn strip_host_from_line(line: &str, target: &str) -> LineAction {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return LineAction::Keep;
    }
    let Some((hosts, rest)) = line.split_once(char::is_whitespace) else {
        return LineAction::Keep;
    };
    let rest = rest.trim_start();
    if rest.is_empty() || hosts.starts_with('@') {
        // Malformed line or marker (@cert-authority / @revoked): leave as is.
        return LineAction::Keep;
    }
    let parts: Vec<&str> = hosts.split(',').collect();
    if !parts.contains(&target) {
        return LineAction::Keep;
    }
    let remaining: Vec<&str> = parts.into_iter().filter(|part| *part != target).collect();
    if remaining.is_empty() {
        LineAction::Drop
    } else {
        LineAction::Rewrite(format!("{} {rest}", remaining.join(",")))
    }
}

fn format_entry(host: &str, port: u16, key: &PublicKey) -> Result<String, String> {
    let openssh = key
        .to_openssh()
        .map_err(|error| format!("无法编码主机公钥：{error}"))?;
    Ok(format!("{} {}", host_field(host, port), openssh.trim()))
}

fn read_existing(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("无法读取 known_hosts：{error}")),
    }
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    write_atomic(path, content.as_bytes()).map_err(|error| format!("无法写入 known_hosts：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::PrivateKey;
    use russh::keys::key::safe_rng;
    use russh::keys::ssh_key::{Algorithm, EcdsaCurve};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "rfm-known-hosts-test-{}-{tag}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("known_hosts")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ed25519() -> PrivateKey {
        PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).unwrap()
    }

    fn ecdsa_p256() -> PrivateKey {
        PrivateKey::random(
            &mut safe_rng(),
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
        )
        .unwrap()
    }

    fn pubkey(key: &PrivateKey) -> PublicKey {
        key.public_key().clone()
    }

    #[test]
    fn fingerprint_is_openssh_sha256_format() {
        let key = pubkey(&ed25519());
        let fp = fingerprint_sha256(&key);
        assert!(fp.starts_with("SHA256:"), "{fp}");
        // 32 bytes base64 without padding = 43 characters.
        assert_eq!(fp.len(), "SHA256:".len() + 43, "{fp}");
        assert!(!fp.contains('='), "{fp}");
        assert_eq!(fp, fingerprint_sha256(&key));
        assert_ne!(fp, fingerprint_sha256(&pubkey(&ed25519())));
    }

    #[test]
    fn algorithm_names_match_ssh_identifiers() {
        assert_eq!(algorithm_name(&pubkey(&ed25519())), "ssh-ed25519");
        assert_eq!(
            algorithm_name(&pubkey(&ecdsa_p256())),
            "ecdsa-sha2-nistp256"
        );
    }

    #[test]
    fn host_field_uses_brackets_only_for_non_default_ports() {
        assert_eq!(host_field("192.0.2.10", 22), "192.0.2.10");
        assert_eq!(host_field("192.0.2.10", 2222), "[192.0.2.10]:2222");
        assert_eq!(host_field("example.test", 2200), "[example.test]:2200");
    }

    #[test]
    fn missing_file_is_unknown() {
        let dir = TempDir::new("missing");
        let key = pubkey(&ed25519());
        assert_eq!(
            lookup(&dir.file(), "192.0.2.10", 2222, &key).unwrap(),
            KnownHostStatus::Unknown
        );
        assert!(!dir.file().exists());
    }

    #[test]
    fn learn_then_lookup_matches_for_non_standard_port() {
        let dir = TempDir::new("tofu");
        let file = dir.file();
        let key = pubkey(&ed25519());
        assert_eq!(
            lookup(&file, "192.0.2.10", 2222, &key).unwrap(),
            KnownHostStatus::Unknown
        );
        learn(&file, "192.0.2.10", 2222, &key).unwrap();
        assert_eq!(
            lookup(&file, "192.0.2.10", 2222, &key).unwrap(),
            KnownHostStatus::Match
        );
        let text = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1, "{text}");
        assert!(
            lines[0].starts_with("[192.0.2.10]:2222 ssh-ed25519 "),
            "{text}"
        );
        assert_eq!(text.lines().next().unwrap().split(' ').count(), 3);
        assert!(!dir.0.join("known_hosts.tmp").exists());
    }

    #[test]
    fn port_22_uses_bare_host_field() {
        let dir = TempDir::new("port22");
        let file = dir.file();
        let key = pubkey(&ed25519());
        learn(&file, "192.0.2.10", 22, &key).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("192.0.2.10 ssh-ed25519 "), "{text}");
        assert_eq!(
            lookup(&file, "192.0.2.10", 22, &key).unwrap(),
            KnownHostStatus::Match
        );
        // Same host on another port or another host is still unknown.
        assert_eq!(
            lookup(&file, "192.0.2.10", 2222, &key).unwrap(),
            KnownHostStatus::Unknown
        );
        assert_eq!(
            lookup(&file, "192.0.2.11", 22, &key).unwrap(),
            KnownHostStatus::Unknown
        );
    }

    #[test]
    fn different_key_for_same_host_is_changed_with_saved_details() {
        let dir = TempDir::new("changed");
        let file = dir.file();
        let saved = pubkey(&ed25519());
        let offered = pubkey(&ed25519());
        learn(&file, "192.0.2.10", 2222, &saved).unwrap();
        match lookup(&file, "192.0.2.10", 2222, &offered).unwrap() {
            KnownHostStatus::Changed {
                line,
                saved_algorithm,
                saved_fingerprint,
            } => {
                assert_eq!(line, 1);
                assert_eq!(saved_algorithm, "ssh-ed25519");
                assert_eq!(saved_fingerprint, fingerprint_sha256(&saved));
                assert_ne!(saved_fingerprint, fingerprint_sha256(&offered));
            }
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn different_algorithm_for_a_known_host_is_changed_not_unknown() {
        let dir = TempDir::new("changed-alg");
        let file = dir.file();
        let saved = pubkey(&ed25519());
        let offered = pubkey(&ecdsa_p256());
        learn(&file, "192.0.2.10", 2222, &saved).unwrap();
        match lookup(&file, "192.0.2.10", 2222, &offered).unwrap() {
            KnownHostStatus::Changed {
                saved_algorithm,
                saved_fingerprint,
                ..
            } => {
                assert_eq!(saved_algorithm, "ssh-ed25519");
                assert_eq!(saved_fingerprint, fingerprint_sha256(&saved));
            }
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn multiple_recorded_keys_match_if_any_matches() {
        let dir = TempDir::new("multi");
        let file = dir.file();
        let first = pubkey(&ed25519());
        let second = pubkey(&ecdsa_p256());
        learn(&file, "192.0.2.10", 22, &first).unwrap();
        learn(&file, "192.0.2.10", 22, &second).unwrap();
        assert_eq!(
            lookup(&file, "192.0.2.10", 22, &first).unwrap(),
            KnownHostStatus::Match
        );
        assert_eq!(
            lookup(&file, "192.0.2.10", 22, &second).unwrap(),
            KnownHostStatus::Match
        );
        // Unknown key is changed, and the saved details come from the first record.
        let third = pubkey(&ed25519());
        match lookup(&file, "192.0.2.10", 22, &third).unwrap() {
            KnownHostStatus::Changed {
                line,
                saved_fingerprint,
                ..
            } => {
                assert_eq!(line, 1);
                assert_eq!(saved_fingerprint, fingerprint_sha256(&first));
            }
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn replace_updates_only_the_target_host_and_preserves_other_lines() {
        let dir = TempDir::new("replace");
        let file = dir.file();
        let old = pubkey(&ed25519());
        let new = pubkey(&ed25519());
        let other_host = pubkey(&ed25519());

        let header = "# RemoteFileManager known_hosts\n";
        fs::write(&file, header).unwrap();
        learn(&file, "192.0.2.10", 2222, &old).unwrap();
        learn(&file, "192.0.2.99", 22, &other_host).unwrap();
        learn(&file, "192.0.2.10", 22, &other_host).unwrap();

        replace(&file, "192.0.2.10", 2222, &new).unwrap();

        assert_eq!(
            lookup(&file, "192.0.2.10", 2222, &new).unwrap(),
            KnownHostStatus::Match
        );
        // The old key no longer matches; it is reported as changed (the record
        // was replaced, not duplicated).
        assert!(matches!(
            lookup(&file, "192.0.2.10", 2222, &old).unwrap(),
            KnownHostStatus::Changed { .. }
        ));
        // Other host / port entries are untouched.
        assert_eq!(
            lookup(&file, "192.0.2.99", 22, &other_host).unwrap(),
            KnownHostStatus::Match
        );
        assert_eq!(
            lookup(&file, "192.0.2.10", 22, &other_host).unwrap(),
            KnownHostStatus::Match
        );
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(header), "{text}");
        let target_lines = text
            .lines()
            .filter(|line| line.starts_with("[192.0.2.10]:2222 "))
            .count();
        assert_eq!(target_lines, 1, "{text}");
        assert!(!text.contains(&fingerprint_sha256(&old)), "{text}");
        assert!(text.contains(&new.to_openssh().unwrap()), "{text}");
        assert!(!dir.0.join("known_hosts.tmp").exists());
    }

    #[test]
    fn replace_on_missing_file_creates_the_record() {
        let dir = TempDir::new("replace-missing");
        let file = dir.0.join("nested").join("known_hosts");
        let key = pubkey(&ed25519());
        replace(&file, "192.0.2.10", 2222, &key).unwrap();
        assert_eq!(
            lookup(&file, "192.0.2.10", 2222, &key).unwrap(),
            KnownHostStatus::Match
        );
    }

    #[test]
    fn replace_removes_the_target_from_comma_separated_host_lists() {
        let dir = TempDir::new("replace-comma");
        let file = dir.file();
        let old = pubkey(&ed25519());
        let new = pubkey(&ed25519());
        let shared = pubkey(&ed25519());
        let shared_line = format!("192.0.2.10,alias.test {}", shared.to_openssh().unwrap());
        fs::write(&file, format!("{shared_line}\n")).unwrap();

        replace(&file, "192.0.2.10", 22, &new).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("alias.test ssh-ed25519 "), "{text}");
        assert!(!text.contains("192.0.2.10,alias.test"), "{text}");
        assert_eq!(
            lookup(&file, "alias.test", 22, &shared).unwrap(),
            KnownHostStatus::Match
        );
        assert_eq!(
            lookup(&file, "192.0.2.10", 22, &new).unwrap(),
            KnownHostStatus::Match
        );

        // A line whose only host is the target is dropped entirely.
        learn(&file, "192.0.2.10", 22, &old).unwrap();
        replace(&file, "192.0.2.10", 22, &new).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains(&old.to_openssh().unwrap()), "{text}");
    }
}
