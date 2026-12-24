//! Private-key loading and classification (RSA / ECDSA / Ed25519,
//! OpenSSH format required, PKCS#1/PKCS#8 PEM when russh accepts it, with or
//! without a passphrase). Validated during technical spike S-5.
//!
//! `load_private_key` does blocking file I/O and, for encrypted keys, bcrypt
//! decryption (+290–440 ms measured in S-5), so the engine always calls it on
//! a blocking thread (`tokio::task::spawn_blocking`) — never on the UI thread
//! and never inline on an async worker.

use std::fmt;
use std::io::ErrorKind;
use std::path::Path;

use russh::keys::ssh_key::{Algorithm, EcdsaCurve, HashAlg};
use russh::keys::{PrivateKey, load_secret_key};

/// Why a private key could not be loaded. Messages never contain the key path
/// contents, the passphrase or key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyErrorKind {
    /// The file does not exist.
    NotFound,
    /// The file exists but could not be read (permissions, I/O, ...).
    Unreadable,
    /// The file is not a key format russh/ssh-key understands.
    Malformed,
    /// The key is encrypted and no passphrase was supplied.
    PassphraseRequired,
    /// The key is encrypted and the passphrase did not decrypt it.
    WrongPassphrase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError {
    pub kind: KeyErrorKind,
    /// Technical detail (never contains secrets).
    pub message: String,
}

impl KeyError {
    /// Stable label for logs and tests.
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            KeyErrorKind::NotFound => "not_found",
            KeyErrorKind::Unreadable => "unreadable",
            KeyErrorKind::Malformed => "malformed",
            KeyErrorKind::PassphraseRequired => "passphrase_required",
            KeyErrorKind::WrongPassphrase => "wrong_passphrase",
        }
    }
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.kind_name())
    }
}

impl std::error::Error for KeyError {}

/// Loads a private key (OpenSSH, PKCS#1, PKCS#8), decrypting it when needed.
///
/// `load_secret_key` comes from russh: the `key-rsa` feature enables PKCS#1
/// and OpenSSH RSA keys, `key-ecdsa` enables ECDSA curves and `key-encryption`
/// enables bcrypt/PKCS#8 decryption. Errors are classified so the UI can say
/// "需要口令" vs "口令错误" vs "文件不存在" vs "格式不支持".
pub fn load_private_key(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey, KeyError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(KeyError {
                kind: KeyErrorKind::NotFound,
                message: "private key file does not exist".to_string(),
            });
        }
        Err(error) => {
            return Err(KeyError {
                kind: KeyErrorKind::Unreadable,
                message: format!("cannot read private key file: {}", error.kind()),
            });
        }
    };

    // Parse once to find out whether the key is encrypted, so a failed load
    // can be reported as "passphrase required" vs "wrong passphrase".
    let encrypted = match russh::keys::ssh_key::PrivateKey::from_openssh(&text) {
        Ok(key) => key.is_encrypted(),
        // Not OpenSSH format (PKCS#1/PKCS#8): encryption is decided by the loader.
        Err(_) => text.contains("ENCRYPTED"),
    };

    let passphrase = passphrase.filter(|p| !p.is_empty());
    match load_secret_key(path, passphrase) {
        Ok(key) => Ok(key),
        Err(error) => {
            let kind = if encrypted {
                if passphrase.is_some() {
                    KeyErrorKind::WrongPassphrase
                } else {
                    KeyErrorKind::PassphraseRequired
                }
            } else if matches!(error, russh::keys::Error::IO(_)) {
                KeyErrorKind::Unreadable
            } else {
                KeyErrorKind::Malformed
            };
            let message = match kind {
                KeyErrorKind::PassphraseRequired => {
                    "private key is encrypted: a passphrase is required".to_string()
                }
                KeyErrorKind::WrongPassphrase => {
                    "could not decrypt private key: wrong passphrase or corrupt key".to_string()
                }
                _ => format!("could not parse private key: {error}"),
            };
            Err(KeyError { kind, message })
        }
    }
}

/// Short algorithm label for logs and reports, e.g. `ed25519`,
/// `ecdsa-p256`, `rsa`.
pub fn key_kind(key: &PrivateKey) -> String {
    match key.algorithm() {
        Algorithm::Ed25519 => "ed25519".to_string(),
        Algorithm::Ecdsa { curve } => match curve {
            EcdsaCurve::NistP256 => "ecdsa-p256".to_string(),
            EcdsaCurve::NistP384 => "ecdsa-p384".to_string(),
            EcdsaCurve::NistP521 => "ecdsa-p521".to_string(),
        },
        Algorithm::Rsa { .. } => "rsa".to_string(),
        other => other.to_string(),
    }
}

/// Signature algorithm label for the public-key auth attempt.
///
/// For RSA keys `hash_alg` is the hash chosen from the server's
/// `server-sig-algs` extension (`best_supported_rsa_hash`). `None` means the
/// legacy `ssh-rsa` SHA-1 signature.
pub fn signature_algorithm(key: &PrivateKey, hash_alg: Option<HashAlg>) -> String {
    match key.algorithm() {
        Algorithm::Ed25519 => "ssh-ed25519".to_string(),
        Algorithm::Ecdsa { curve } => match curve {
            EcdsaCurve::NistP256 => "ecdsa-sha2-nistp256".to_string(),
            EcdsaCurve::NistP384 => "ecdsa-sha2-nistp384".to_string(),
            EcdsaCurve::NistP521 => "ecdsa-sha2-nistp521".to_string(),
        },
        Algorithm::Rsa { .. } => match hash_alg {
            Some(HashAlg::Sha256) => "rsa-sha2-256".to_string(),
            Some(HashAlg::Sha512) => "rsa-sha2-512".to_string(),
            _ => "ssh-rsa".to_string(),
        },
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::key::safe_rng;
    use russh::keys::ssh_key::LineEnding;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir()
                .join(format!("rfm-auth-test-{}-{tag}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_key(dir: &TempDir, name: &str, pem: &str) -> PathBuf {
        let path = dir.0.join(name);
        std::fs::write(&path, pem).unwrap();
        path
    }

    fn ed25519_pem(passphrase: Option<&str>) -> String {
        let key = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).unwrap();
        match passphrase {
            Some(pass) => key
                .encrypt(&mut safe_rng(), pass)
                .unwrap()
                .to_openssh(LineEnding::LF)
                .unwrap()
                .to_string(),
            None => key.to_openssh(LineEnding::LF).unwrap().to_string(),
        }
    }

    #[test]
    fn loads_unencrypted_ed25519() {
        let dir = TempDir::new("plain");
        let pem = ed25519_pem(None);
        let path = write_key(&dir, "id_ed25519", &pem);
        let key = load_private_key(&path, None).unwrap();
        assert_eq!(key_kind(&key), "ed25519");
        assert_eq!(signature_algorithm(&key, None), "ssh-ed25519");
    }

    #[test]
    fn loads_encrypted_ed25519_with_passphrase() {
        let dir = TempDir::new("enc");
        let pem = ed25519_pem(Some("correct horse  battery="));
        assert!(pem.contains("BEGIN OPENSSH PRIVATE KEY"));
        let path = write_key(&dir, "id_ed25519_enc", &pem);
        let key = load_private_key(&path, Some("correct horse  battery=")).unwrap();
        assert_eq!(key_kind(&key), "ed25519");
    }

    #[test]
    fn encrypted_key_without_passphrase_reports_passphrase_required() {
        let dir = TempDir::new("nopass");
        let pem = ed25519_pem(Some("secret"));
        let path = write_key(&dir, "id_enc", &pem);
        let err = load_private_key(&path, None).unwrap_err();
        assert_eq!(err.kind, KeyErrorKind::PassphraseRequired);
        assert_eq!(err.kind_name(), "passphrase_required");
        let err = load_private_key(&path, Some("")).unwrap_err();
        assert_eq!(err.kind, KeyErrorKind::PassphraseRequired);
    }

    #[test]
    fn encrypted_key_with_wrong_passphrase_reports_wrong_passphrase() {
        let dir = TempDir::new("wrongpass");
        let pem = ed25519_pem(Some("secret"));
        let path = write_key(&dir, "id_enc", &pem);
        let err = load_private_key(&path, Some("not-the-passphrase")).unwrap_err();
        assert_eq!(err.kind, KeyErrorKind::WrongPassphrase);
        assert_eq!(err.kind_name(), "wrong_passphrase");
        assert!(!err.to_string().contains("not-the-passphrase"));
    }

    #[test]
    fn missing_file_reports_not_found() {
        let dir = TempDir::new("missing");
        let err = load_private_key(&dir.0.join("does-not-exist"), None).unwrap_err();
        assert_eq!(err.kind, KeyErrorKind::NotFound);
        assert_eq!(err.kind_name(), "not_found");
        assert!(!err.to_string().contains("does-not-exist"));
    }

    #[test]
    fn garbage_file_reports_malformed() {
        let dir = TempDir::new("garbage");
        let path = write_key(&dir, "garbage", "not a key at all\n");
        let err = load_private_key(&path, None).unwrap_err();
        assert_eq!(err.kind, KeyErrorKind::Malformed);
    }

    #[test]
    fn key_kind_and_signature_algorithm_labels() {
        let ed = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).unwrap();
        assert_eq!(key_kind(&ed), "ed25519");
        assert_eq!(
            signature_algorithm(&ed, Some(HashAlg::Sha512)),
            "ssh-ed25519"
        );

        let ecdsa = PrivateKey::random(
            &mut safe_rng(),
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
        )
        .unwrap();
        assert_eq!(key_kind(&ecdsa), "ecdsa-p256");
        assert_eq!(signature_algorithm(&ecdsa, None), "ecdsa-sha2-nistp256");
    }
}
