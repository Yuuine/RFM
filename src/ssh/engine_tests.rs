//! SSH connection engine tests (M1a).
//!
//! Everything runs against the in-process russh server in `test_server` on
//! 127.0.0.1 with ephemeral ports and temporary directories: no external
//! network, no real test machine, no real credentials, and no contact with
//! the user's real Windows Credential Manager or `~/.ssh`.
//!
//! Covered matrix:
//! * password login, unknown host → prompt → TrustAndSave → known_hosts →
//!   second connection matches without prompting;
//! * no authentication request is sent while a host-key prompt is open;
//! * unknown host Cancel / invalid decision → aborted, nothing saved;
//! * changed host key → Changed prompt (saved + current fingerprint) → Cancel
//!   or invalid decision keeps the record; UpdateAndContinue replaces it and
//!   writes the change event to the app log (US-105 AC3);
//! * wrong password → `AuthFailedPassword` message;
//! * Ed25519 / ECDSA / RSA private keys (with passphrase), passphrase
//!   required/wrong, missing/malformed key, unauthorized key;
//! * saved credentials from the credential store (memory store only), missing
//!   credential store, failing store, mismatched credential kind;
//! * single-session replacement and user disconnect;
//! * disconnect while waiting for a host key decision;
//! * connection timeout (silent TCP peer), connection refused, DNS failure;
//! * host key review time does not count toward the connect timeout;
//! * server-side disconnect reports a reason and clears the session;
//! * ProfileStore + credential store + engine roundtrip (create, Saved login,
//!   last_used, delete cascades credentials).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use russh::keys::key::safe_rng;
use russh::keys::ssh_key::{Algorithm, EcdsaCurve, LineEnding};
use russh::keys::{PrivateKey, PublicKey};

use super::known_hosts::{self, KnownHostStatus};
use super::service::*;
use super::test_server::{self, ServerHandle, ServerState};
use crate::config::{
    AuthMethodKind, Clock, Profile, ProfileDraft, ProfileId, ProfileStore, SecretInput,
};
use crate::credentials::{CredentialStore, FailingCredentialStore, MemoryCredentialStore};

const USER: &str = "rfm-test-user";
/// Test-only literal; not a real credential.
const PASSWORD: &str = "rfm-test-only-password";
const ECDSA_PASS: &str = "ecdsa test pass phrase";
const RSA_PASS: &str = "rsa test pass phrase";
const STORED_PASSPHRASE: &str = "stored test passphrase";
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

const FIXED_SECS: u64 = 1_700_000_000;
const FIXED_RFC3339: &str = "2023-11-14T22:13:20Z";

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
        let dir =
            std::env::temp_dir().join(format!("rfm-ssh-test-{}-{tag}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Temporary directory layout + service configuration for one test.
struct TestEnv {
    dir: TempDir,
    known_hosts: PathBuf,
    log_path: PathBuf,
    sftp_root: PathBuf,
}

impl TestEnv {
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let known_hosts = dir.path().join("known_hosts");
        let log_path = dir.path().join("logs").join("app.log");
        let sftp_root = dir.path().join("sftp-root");
        std::fs::create_dir_all(&sftp_root).unwrap();
        Self {
            dir,
            known_hosts,
            log_path,
            sftp_root,
        }
    }

    fn config(&self) -> SshServiceConfig {
        SshServiceConfig::new(&self.known_hosts, Some(self.log_path.clone()))
            .with_clock(Arc::new(FixedClock(FIXED_SECS)))
    }

    fn service(&self) -> SshService {
        SshService::new(self.config()).expect("ssh service")
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log_path).unwrap_or_default()
    }
}

/// In-process SSH + SFTP server on an ephemeral 127.0.0.1 port.
struct TestServer {
    handle: ServerHandle,
    state: Arc<ServerState>,
    host_key: PrivateKey,
}

impl TestServer {
    async fn start(env: &TestEnv, allowed_keys: Vec<PublicKey>) -> Self {
        let host_key = test_server::generate_host_key();
        let state = Arc::new(ServerState::new(USER, PASSWORD, allowed_keys));
        let handle = test_server::start(host_key.clone(), state.clone(), env.sftp_root.clone())
            .await
            .expect("in-process test server");
        Self {
            handle,
            state,
            host_key,
        }
    }

    fn port(&self) -> u16 {
        self.handle.port()
    }

    fn host_key_pub(&self) -> PublicKey {
        self.host_key.public_key().clone()
    }

    async fn stop(self) {
        self.handle.stop().await;
    }
}

fn gen_key(algorithm: Algorithm) -> PrivateKey {
    PrivateKey::random(&mut safe_rng(), algorithm).expect("test key generation")
}

fn write_key(dir: &Path, name: &str, key: &PrivateKey, passphrase: Option<&str>) -> PathBuf {
    let pem = match passphrase {
        Some(pass) => key
            .encrypt(&mut safe_rng(), pass)
            .expect("encrypt test key")
            .to_openssh(LineEnding::LF)
            .expect("encode encrypted test key"),
        None => key.to_openssh(LineEnding::LF).expect("encode test key"),
    };
    let path = dir.join(name);
    std::fs::write(&path, pem.as_bytes()).expect("write test key");
    path
}

fn password_request(profile_id: &str, port: u16, password: &str) -> ConnectRequest {
    ConnectRequest {
        profile_id: ProfileId::from(profile_id),
        host: "127.0.0.1".to_string(),
        port,
        username: USER.to_string(),
        auth: ConnectAuth::Password,
        credential: ConnectCredential::Password(password.to_string()),
    }
}

fn key_request(
    profile_id: &str,
    port: u16,
    key_path: &Path,
    passphrase: Option<&str>,
) -> ConnectRequest {
    ConnectRequest {
        profile_id: ProfileId::from(profile_id),
        host: "127.0.0.1".to_string(),
        port,
        username: USER.to_string(),
        auth: ConnectAuth::PrivateKey {
            key_path: key_path.to_string_lossy().into_owned(),
        },
        credential: ConnectCredential::PrivateKey {
            passphrase: passphrase.map(str::to_string),
        },
    }
}

async fn recv_until<F: Fn(&Event) -> bool>(
    service: &mut SshService,
    seen: &mut Vec<Event>,
    pred: F,
) -> Event {
    let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let event = match tokio::time::timeout(remaining, service.recv_event()).await {
            Ok(Some(event)) => event,
            Ok(None) => panic!("event channel closed; seen so far: {seen:?}"),
            Err(_) => panic!("timed out waiting for event; seen so far: {seen:?}"),
        };
        let matched = pred(&event);
        seen.push(event.clone());
        if matched {
            return event;
        }
    }
}

async fn expect_state(service: &mut SshService, seen: &mut Vec<Event>, state: ConnectionState) {
    recv_until(
        service,
        seen,
        |event| matches!(event, Event::StateChanged(current) if *current == state),
    )
    .await;
}

async fn expect_connected(service: &mut SshService, seen: &mut Vec<Event>) -> ConnectedInfo {
    let event = recv_until(service, seen, |event| matches!(event, Event::Connected(_))).await;
    let Event::Connected(info) = event else {
        unreachable!("predicate matched Connected");
    };
    // `Connected` is followed by the authoritative state transition.
    expect_state(service, seen, ConnectionState::Connected).await;
    info
}

async fn expect_connect_failed(service: &mut SshService, seen: &mut Vec<Event>) -> ConnectFailure {
    let event = recv_until(service, seen, |event| {
        matches!(event, Event::ConnectFailed(_))
    })
    .await;
    let Event::ConnectFailed(failure) = event else {
        unreachable!("predicate matched ConnectFailed");
    };
    expect_state(service, seen, ConnectionState::Disconnected).await;
    failure
}

async fn expect_disconnected(service: &mut SshService, seen: &mut Vec<Event>) -> DisconnectedInfo {
    let event = recv_until(service, seen, |event| {
        matches!(event, Event::Disconnected(_))
    })
    .await;
    let Event::Disconnected(info) = event else {
        unreachable!("predicate matched Disconnected");
    };
    expect_state(service, seen, ConnectionState::Disconnected).await;
    info
}

async fn expect_host_key_prompt(service: &mut SshService, seen: &mut Vec<Event>) -> HostKeyPrompt {
    let event = recv_until(service, seen, |event| {
        matches!(event, Event::HostKeyPrompt(_))
    })
    .await;
    let Event::HostKeyPrompt(prompt) = event else {
        unreachable!("predicate matched HostKeyPrompt");
    };
    assert!(
        seen.contains(&Event::StateChanged(ConnectionState::WaitingHostKey)),
        "HostKeyPrompt must be preceded by StateChanged(WaitingHostKey): {seen:?}"
    );
    prompt
}

fn has_prompt(seen: &[Event]) -> bool {
    seen.iter().any(|event| {
        matches!(
            event,
            Event::HostKeyPrompt(_) | Event::StateChanged(ConnectionState::WaitingHostKey)
        )
    })
}

// ---------------------------------------------------------------------------
// Host key flow (US-104 / US-105)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn password_auth_unknown_host_trust_then_match_without_prompt() {
    let env = TestEnv::new("password-tofu");
    let server = TestServer::start(&env, Vec::new()).await;
    let server_key = server.host_key_pub();
    let expected_fp = known_hosts::fingerprint_sha256(&server_key);
    let mut service = env.service();

    // First contact: prompt, with no authentication before the decision.
    let request = password_request("p1", server.port(), PASSWORD);
    let mut seen = Vec::new();
    assert!(service.connect(request.clone()));
    let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
    assert_eq!(prompt.profile_id, ProfileId::from("p1"));
    assert_eq!(prompt.host, "127.0.0.1");
    assert_eq!(prompt.port, server.port());
    assert_eq!(prompt.algorithm, "ssh-ed25519");
    assert_eq!(prompt.fingerprint, expected_fp);
    assert!(
        prompt.fingerprint.starts_with("SHA256:"),
        "{}",
        prompt.fingerprint
    );
    assert_eq!(prompt.fingerprint.len(), "SHA256:".len() + 43);
    assert_eq!(prompt.kind, HostKeyPromptKind::Unknown);
    assert!(!prompt.is_changed());
    assert_eq!(prompt.endpoint(), format!("127.0.0.1:{}", server.port()));
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Connecting)));

    // US-104 AC1: the server must not receive any authentication request while
    // the host key prompt is open; known_hosts must not be written yet.
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        server.state.auth_log().is_empty(),
        "auth sent before host key confirmation: {:?}",
        server.state.auth_log()
    );
    assert!(
        service.try_recv_event().is_none(),
        "unexpected event while waiting for the host key decision"
    );
    assert!(
        !env.known_hosts.exists(),
        "known_hosts written before decision"
    );
    assert!(service.active_sftp().is_none());

    // TrustAndSave → authenticated + SFTP ready.
    assert!(service.respond_host_key(HostKeyDecision::TrustAndSave));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p1"));
    assert_eq!(info.host, "127.0.0.1");
    assert_eq!(info.port, server.port());
    assert_eq!(info.username, USER);
    assert_eq!(info.home_dir, "/");
    assert_eq!(info.endpoint(), format!("127.0.0.1:{}", server.port()));
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Authenticating)));

    let active = service
        .active_sftp()
        .expect("active SFTP session after Connected");
    assert_eq!(active.profile_id, ProfileId::from("p1"));
    assert_eq!(active.username, USER);
    assert_eq!(active.home_dir, "/");
    // The SFTP session is usable (realpath through the live session).
    assert_eq!(
        active.sftp.canonicalize(".").await.unwrap().to_string(),
        "/"
    );
    let auth = server.state.auth_log();
    assert_eq!(auth.len(), 1, "{auth:?}");
    assert_eq!(auth[0].method, "password");
    assert!(auth[0].ok);

    // known_hosts has one OpenSSH line with the bracketed non-22 host field.
    let text = std::fs::read_to_string(&env.known_hosts).unwrap();
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(
        lines[0].starts_with(&format!("[127.0.0.1]:{} ssh-ed25519 ", server.port())),
        "{text}"
    );
    assert_eq!(
        known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &server_key).unwrap(),
        KnownHostStatus::Match
    );

    // User disconnect.
    let mut seen = Vec::new();
    assert!(service.disconnect());
    let info = expect_disconnected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p1"));
    assert_eq!(info.reason, DisconnectReason::UserRequested);
    assert_eq!(
        seen.first(),
        Some(&Event::StateChanged(ConnectionState::Disconnecting))
    );
    assert!(service.active_sftp().is_none());

    // Second connection: known host → no prompt, no WaitingHostKey, auth only.
    let mut seen = Vec::new();
    assert!(service.connect(request));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.home_dir, "/");
    assert!(
        !has_prompt(&seen),
        "a known host must not prompt again: {seen:?}"
    );
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Connecting)));
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Authenticating)));
    let text_after = std::fs::read_to_string(&env.known_hosts).unwrap();
    assert_eq!(
        text_after.lines().filter(|line| !line.is_empty()).count(),
        1,
        "matching must not add a second record: {text_after}"
    );
    let auth = server.state.auth_log();
    assert_eq!(auth.len(), 2, "{auth:?}");
    assert!(auth.iter().all(|record| record.ok));

    // Log holds safe host key / connection events, never the password.
    let log_text = env.log_text();
    for needle in [
        "[hostkey]",
        "event=unknown_prompt",
        "event=trusted_saved",
        "event=connected",
        FIXED_RFC3339,
    ] {
        assert!(
            log_text.contains(needle),
            "log missing {needle}: {log_text}"
        );
    }
    assert!(!log_text.contains(PASSWORD), "{log_text}");

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    server.stop().await;
}

#[tokio::test]
async fn unknown_host_cancel_or_invalid_decision_aborts_without_auth_or_save() {
    let env = TestEnv::new("unknown-cancel");
    let server = TestServer::start(&env, Vec::new()).await;
    let server_key = server.host_key_pub();
    let mut service = env.service();

    for (attempt, decision) in [
        (0, HostKeyDecision::Cancel),
        // UpdateAndContinue is not valid for an unknown host: strict abort.
        (1, HostKeyDecision::UpdateAndContinue),
    ] {
        let profile_id = format!("p-cancel-{attempt}");
        let mut seen = Vec::new();
        assert!(service.connect(password_request(&profile_id, server.port(), PASSWORD)));
        let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
        assert_eq!(prompt.kind, HostKeyPromptKind::Unknown);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(server.state.auth_log().is_empty());
        assert!(service.respond_host_key(decision));

        let failure = expect_connect_failed(&mut service, &mut seen).await;
        assert_eq!(failure.error, ConnectError::HostKeyCancelled);
        assert_eq!(failure.stage, ConnectStage::HostKey);
        assert_eq!(failure.profile_id, ProfileId::from(profile_id.as_str()));
        assert_eq!(failure.endpoint(), format!("127.0.0.1:{}", server.port()));
        assert!(failure.user_message().contains("取消"));
        assert!(service.active_sftp().is_none());
        assert!(
            server.state.auth_log().is_empty(),
            "no authentication after {decision:?}: {:?}",
            server.state.auth_log()
        );
        assert!(
            !env.known_hosts.exists(),
            "known_hosts must not be saved after {decision:?}"
        );
        assert_eq!(
            known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &server_key).unwrap(),
            KnownHostStatus::Unknown
        );
        assert!(!env.log_text().contains(PASSWORD));
    }
    server.stop().await;
}

#[tokio::test]
async fn changed_host_key_never_auto_continues_and_rejected_decision_keeps_record() {
    let env = TestEnv::new("changed-cancel");
    let server = TestServer::start(&env, Vec::new()).await;
    let server_key = server.host_key_pub();
    let saved_key = gen_key(Algorithm::Ed25519).public_key().clone();
    known_hosts::learn(&env.known_hosts, "127.0.0.1", server.port(), &saved_key).unwrap();
    let original = std::fs::read_to_string(&env.known_hosts).unwrap();
    let saved_fp = known_hosts::fingerprint_sha256(&saved_key);
    let current_fp = known_hosts::fingerprint_sha256(&server_key);
    assert_ne!(saved_fp, current_fp);
    let mut service = env.service();

    for (attempt, decision) in [
        (0, HostKeyDecision::Cancel),
        // TrustAndSave is not valid for a changed key: it must not overwrite.
        (1, HostKeyDecision::TrustAndSave),
    ] {
        let mut seen = Vec::new();
        assert!(service.connect(password_request(
            &format!("p-changed-{attempt}"),
            server.port(),
            PASSWORD
        )));
        let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
        assert!(prompt.is_changed());
        assert_eq!(prompt.algorithm, "ssh-ed25519");
        assert_eq!(prompt.fingerprint, current_fp);
        match &prompt.kind {
            HostKeyPromptKind::Changed {
                saved_fingerprint,
                saved_algorithm,
                current_fingerprint,
                current_algorithm,
            } => {
                assert_eq!(saved_fingerprint, &saved_fp);
                assert_eq!(saved_algorithm, "ssh-ed25519");
                assert_eq!(current_fingerprint, &current_fp);
                assert_eq!(current_algorithm, "ssh-ed25519");
            }
            other => panic!("expected Changed, got {other:?}"),
        }

        // No credential is sent while the warning is open.
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            server.state.auth_log().is_empty(),
            "no auth before the changed-key decision"
        );
        assert!(service.respond_host_key(decision));

        let failure = expect_connect_failed(&mut service, &mut seen).await;
        let ConnectError::HostKeyChangedRejected {
            saved_algorithm,
            saved_fingerprint,
            current_algorithm,
            current_fingerprint,
        } = &failure.error
        else {
            panic!("expected HostKeyChangedRejected, got {:?}", failure.error);
        };
        assert_eq!(saved_algorithm, "ssh-ed25519");
        assert_eq!(saved_fingerprint, &saved_fp);
        assert_eq!(current_algorithm, "ssh-ed25519");
        assert_eq!(current_fingerprint, &current_fp);
        assert_eq!(failure.stage, ConnectStage::HostKey);
        assert!(failure.user_message().contains("主机密钥"));
        assert!(
            server.state.auth_log().is_empty(),
            "auth must not be sent after {decision:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&env.known_hosts).unwrap(),
            original,
            "the saved record must stay intact after {decision:?}"
        );
        assert!(matches!(
            known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &server_key).unwrap(),
            KnownHostStatus::Changed { .. }
        ));
        assert_eq!(
            known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &saved_key).unwrap(),
            KnownHostStatus::Match
        );
        assert!(service.active_sftp().is_none());
    }

    // US-105 AC3: the change event is in the local log (no credentials).
    let log_text = env.log_text();
    for needle in [
        "event=changed_prompt",
        "event=changed_rejected",
        &saved_fp,
        &current_fp,
    ] {
        assert!(
            log_text.contains(needle),
            "log missing {needle}: {log_text}"
        );
    }
    assert!(!log_text.contains(PASSWORD), "{log_text}");
    server.stop().await;
}

#[tokio::test]
async fn changed_host_key_update_and_continue_replaces_record_and_logs() {
    let env = TestEnv::new("changed-update");
    let server = TestServer::start(&env, Vec::new()).await;
    let server_key = server.host_key_pub();
    let saved_key = gen_key(Algorithm::Ed25519).public_key().clone();
    known_hosts::learn(&env.known_hosts, "127.0.0.1", server.port(), &saved_key).unwrap();
    let saved_fp = known_hosts::fingerprint_sha256(&saved_key);
    let current_fp = known_hosts::fingerprint_sha256(&server_key);
    let mut service = env.service();

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-update", server.port(), PASSWORD)));
    let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
    assert!(prompt.is_changed());
    assert!(service.respond_host_key(HostKeyDecision::UpdateAndContinue));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.home_dir, "/");
    assert_eq!(info.profile_id, ProfileId::from("p-update"));

    // The record was replaced (old key gone, new key matches).
    assert_eq!(
        known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &server_key).unwrap(),
        KnownHostStatus::Match
    );
    assert!(matches!(
        known_hosts::lookup(&env.known_hosts, "127.0.0.1", server.port(), &saved_key).unwrap(),
        KnownHostStatus::Changed { .. }
    ));
    let text = std::fs::read_to_string(&env.known_hosts).unwrap();
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(
        lines[0].contains(&server_key.to_openssh().unwrap()),
        "{text}"
    );
    assert!(
        !text.contains(&saved_key.to_openssh().unwrap()),
        "the old key must be replaced, not kept: {text}"
    );

    let auth = server.state.auth_log();
    assert_eq!(auth.len(), 1, "{auth:?}");
    assert!(auth[0].ok);

    let log_text = env.log_text();
    for needle in [
        "[hostkey]",
        "event=changed_prompt",
        "event=changed_accepted",
        "saved_fingerprint=",
        &saved_fp,
        &current_fp,
        FIXED_RFC3339,
    ] {
        assert!(
            log_text.contains(needle),
            "log missing {needle}: {log_text}"
        );
    }
    assert!(!log_text.contains(PASSWORD), "{log_text}");
    assert!(
        !log_text.contains(USER),
        "the log must not contain the username: {log_text}"
    );

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Password authentication (US-102)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn wrong_password_maps_to_auth_failed_message() {
    let env = TestEnv::new("wrong-password");
    let server = TestServer::start(&env, Vec::new()).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();
    let mut service = env.service();

    let mut seen = Vec::new();
    assert!(service.connect(password_request(
        "p-bad-pw",
        server.port(),
        "definitely-wrong-password"
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::AuthFailedPassword);
    assert_eq!(failure.stage, ConnectStage::Authenticating);
    assert_eq!(failure.user_message(), "认证失败，请检查用户名或密码");
    assert!(!has_prompt(&seen), "known host must not prompt: {seen:?}");
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Authenticating)));
    assert!(service.active_sftp().is_none());

    let auth = server.state.auth_log();
    assert_eq!(auth.len(), 1, "{auth:?}");
    assert_eq!(auth[0].method, "password");
    assert!(!auth[0].ok);
    let log_text = env.log_text();
    assert!(log_text.contains("kind=auth_failed_password"), "{log_text}");
    assert!(
        !log_text.contains("definitely-wrong-password"),
        "{log_text}"
    );
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Private-key authentication (US-103)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn private_key_auth_matrix_and_error_classification() {
    let env = TestEnv::new("keys");
    let ed = gen_key(Algorithm::Ed25519);
    let ecdsa = gen_key(Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    });
    let rsa = gen_key(Algorithm::Rsa { hash: None });
    let unauthorized = gen_key(Algorithm::Ed25519);
    let allowed = vec![
        ed.public_key().clone(),
        ecdsa.public_key().clone(),
        rsa.public_key().clone(),
    ];
    let server = TestServer::start(&env, allowed).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();

    let keys_dir = env.dir.path().join("test-keys");
    std::fs::create_dir_all(&keys_dir).unwrap();
    let ed_path = write_key(&keys_dir, "id_ed25519", &ed, None);
    let ecdsa_path = write_key(&keys_dir, "id_ecdsa", &ecdsa, Some(ECDSA_PASS));
    let rsa_path = write_key(&keys_dir, "id_rsa", &rsa, Some(RSA_PASS));
    let unauthorized_path = write_key(&keys_dir, "id_unauthorized", &unauthorized, None);
    let garbage_path = keys_dir.join("garbage");
    std::fs::write(&garbage_path, "this is not a private key\n").unwrap();
    let missing_path = keys_dir.join("does-not-exist");
    let mut service = env.service();

    // 1. Ed25519, unencrypted.
    let mut seen = Vec::new();
    assert!(service.connect(key_request("k-ed", server.port(), &ed_path, None)));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.username, USER);
    let last = server.state.auth_log().last().cloned().unwrap();
    assert_eq!(last.method, "publickey");
    assert!(last.ok);
    assert_eq!(last.algorithm.as_deref(), Some("ssh-ed25519"));
    let auth_count = server.state.auth_log().len();

    // 2. Encrypted ECDSA key without passphrase → needs a passphrase, and no
    //    network authentication attempt is made (fails fast while preparing).
    let mut seen = Vec::new();
    assert!(service.connect(key_request(
        "k-ecdsa-nopass",
        server.port(),
        &ecdsa_path,
        None
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PrivateKeyPassphraseRequired);
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("请输入口令"));
    assert_eq!(server.state.auth_log().len(), auth_count);
    assert!(service.active_sftp().is_none());

    // 3. Encrypted ECDSA key with a wrong passphrase.
    let mut seen = Vec::new();
    assert!(service.connect(key_request(
        "k-ecdsa-wrong",
        server.port(),
        &ecdsa_path,
        Some("wrong passphrase")
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PrivateKeyWrongPassphrase);
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("口令错误"));
    assert_eq!(server.state.auth_log().len(), auth_count);

    // 4. Encrypted ECDSA key with the correct passphrase.
    let mut seen = Vec::new();
    assert!(service.connect(key_request(
        "k-ecdsa",
        server.port(),
        &ecdsa_path,
        Some(ECDSA_PASS)
    )));
    let _ = expect_connected(&mut service, &mut seen).await;
    let last = server.state.auth_log().last().cloned().unwrap();
    assert!(last.ok);
    assert_eq!(last.algorithm.as_deref(), Some("ecdsa-sha2-nistp256"));

    // 5. Encrypted RSA key with the correct passphrase (RSA uses SHA-2 via
    //    best_supported_rsa_hash).
    let mut seen = Vec::new();
    assert!(service.connect(key_request(
        "k-rsa",
        server.port(),
        &rsa_path,
        Some(RSA_PASS)
    )));
    let _ = expect_connected(&mut service, &mut seen).await;
    let last = server.state.auth_log().last().cloned().unwrap();
    assert_eq!(last.method, "publickey");
    assert!(last.ok);
    let algorithm = last.algorithm.unwrap_or_default();
    assert!(
        algorithm.starts_with("rsa-sha2-"),
        "RSA must use a SHA-2 signature algorithm, got {algorithm}"
    );

    // 6. Valid key that is not authorized on the server.
    let auth_count = server.state.auth_log().len();
    let mut seen = Vec::new();
    assert!(service.connect(key_request(
        "k-unauth",
        server.port(),
        &unauthorized_path,
        None
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PublicKeyRejected);
    assert_eq!(failure.stage, ConnectStage::Authenticating);
    assert!(failure.user_message().contains("私钥"));
    assert!(server.state.auth_log().len() > auth_count);

    // 7. Missing key file → fail fast, no network attempt at all.
    let auth_count = server.state.auth_log().len();
    let mut seen = Vec::new();
    assert!(service.connect(key_request("k-missing", server.port(), &missing_path, None)));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PrivateKeyNotFound);
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("找不到私钥文件"));
    assert_eq!(server.state.auth_log().len(), auth_count);

    // 8. Malformed key file.
    let mut seen = Vec::new();
    assert!(service.connect(key_request("k-garbage", server.port(), &garbage_path, None)));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PrivateKeyUnsupported);
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("不支持的私钥格式"));
    assert_eq!(server.state.auth_log().len(), auth_count);
    assert!(service.active_sftp().is_none());

    // Secrets and key material never reach the log or known_hosts.
    let log_text = env.log_text();
    for secret in [ECDSA_PASS, RSA_PASS, "wrong passphrase", PASSWORD] {
        assert!(!log_text.contains(secret), "{secret} leaked: {log_text}");
    }
    let known = std::fs::read_to_string(&env.known_hosts).unwrap();
    assert!(!known.contains("PRIVATE KEY"), "{known}");
    assert!(!env.log_text().contains("PRIVATE KEY"));
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Saved credentials (US-102 AC3 / US-103 AC2, memory store only)
// ---------------------------------------------------------------------------

fn profile_from_draft(id: &str, draft: &ProfileDraft) -> Profile {
    let valid = draft.validate().expect("valid test draft");
    Profile {
        id: ProfileId::from(id),
        name: valid.name,
        host: valid.host,
        port: valid.port,
        username: valid.username,
        auth: valid.auth,
        remember_password: valid.remember_password,
        remember_passphrase: valid.remember_passphrase,
        last_used_at: None,
    }
}

#[tokio::test]
async fn saved_credentials_are_read_from_the_store_and_errors_are_reported() {
    let env = TestEnv::new("saved");
    let key = gen_key(Algorithm::Ed25519);
    let server = TestServer::start(&env, vec![key.public_key().clone()]).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();
    let creds = Arc::new(MemoryCredentialStore::new());
    let config = env.config().with_credentials(creds.clone());
    let mut service = SshService::new(config).expect("service");

    let password_draft = ProfileDraft {
        name: "lab".to_string(),
        host: "127.0.0.1".to_string(),
        port: server.port().to_string(),
        username: USER.to_string(),
        auth_method: AuthMethodKind::Password,
        key_path: String::new(),
        remember_password: true,
        remember_passphrase: false,
    };
    let password_profile = profile_from_draft("saved-pw", &password_draft);

    // No saved password yet: readable error, no authentication request.
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest::from_profile(
        &password_profile,
        ConnectCredential::Saved
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::SavedCredentialMissing);
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("已保存的凭据"));
    assert!(server.state.auth_log().is_empty());

    // Save the password → Saved works.
    creds.set_password(&password_profile.id, PASSWORD).unwrap();
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest::from_profile(
        &password_profile,
        ConnectCredential::Saved
    )));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, password_profile.id);
    assert_eq!(info.home_dir, "/");

    // Saved passphrase for an encrypted private key.
    let key_path = write_key(
        env.dir.path(),
        "id_ed25519_saved",
        &key,
        Some(STORED_PASSPHRASE),
    );
    let key_draft = ProfileDraft {
        name: "lab-key".to_string(),
        host: "127.0.0.1".to_string(),
        port: server.port().to_string(),
        username: USER.to_string(),
        auth_method: AuthMethodKind::PrivateKey,
        key_path: key_path.to_string_lossy().into_owned(),
        remember_password: false,
        remember_passphrase: true,
    };
    let key_profile = profile_from_draft("saved-pp", &key_draft);
    // Not saved yet → the engine resolves "no passphrase" and asks for one.
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest::from_profile(
        &key_profile,
        ConnectCredential::Saved
    )));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::PrivateKeyPassphraseRequired);
    assert_eq!(failure.stage, ConnectStage::Preparing);

    creds
        .set_passphrase(&key_profile.id, STORED_PASSPHRASE)
        .unwrap();
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest::from_profile(
        &key_profile,
        ConnectCredential::Saved
    )));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, key_profile.id);

    // No credential store configured → readable credential store error.
    let env_no_store = TestEnv::new("saved-nostore");
    let mut no_store = env_no_store.service();
    let mut seen = Vec::new();
    assert!(no_store.connect(ConnectRequest::from_profile(
        &password_profile,
        ConnectCredential::Saved
    )));
    let failure = expect_connect_failed(&mut no_store, &mut seen).await;
    assert_eq!(
        failure.error,
        ConnectError::CredentialStore("未配置凭据存储".into())
    );
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("凭据管理器"));

    // A failing credential store reports an error instead of panicking.
    let mut failing_config = env.config();
    failing_config.credentials = Some(Arc::new(FailingCredentialStore));
    let mut failing = SshService::new(failing_config).expect("service");
    let mut seen = Vec::new();
    assert!(failing.connect(ConnectRequest::from_profile(
        &password_profile,
        ConnectCredential::Saved
    )));
    let failure = expect_connect_failed(&mut failing, &mut seen).await;
    assert!(matches!(failure.error, ConnectError::CredentialStore(_)));
    assert_eq!(failure.stage, ConnectStage::Preparing);
    assert!(failure.user_message().contains("凭据管理器"));

    // Credential kind does not match the auth method → CredentialMissing.
    let mut mismatch = env.service();
    let mut seen = Vec::new();
    assert!(mismatch.connect(ConnectRequest {
        credential: ConnectCredential::PrivateKey { passphrase: None },
        ..ConnectRequest::from_profile(&password_profile, ConnectCredential::Saved)
    }));
    let failure = expect_connect_failed(&mut mismatch, &mut seen).await;
    assert_eq!(failure.error, ConnectError::CredentialMissing);
    assert_eq!(failure.stage, ConnectStage::Preparing);

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    let log_text = env.log_text();
    for secret in [PASSWORD, STORED_PASSPHRASE] {
        assert!(!log_text.contains(secret), "{secret} leaked: {log_text}");
    }
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Single session, disconnect and cancellation (US-107)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn single_session_replacement_and_user_disconnect() {
    let env = TestEnv::new("single-session");
    let server = TestServer::start(&env, Vec::new()).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();
    let mut service = env.service();

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-a", server.port(), PASSWORD)));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p-a"));
    assert_eq!(
        service.active_sftp().expect("active").profile_id,
        ProfileId::from("p-a")
    );

    // Connecting a second profile first disconnects the first (US-107 AC1).
    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-b", server.port(), PASSWORD)));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p-b"));
    let disconnected_at = seen.iter().position(|event| {
        matches!(
            event,
            Event::Disconnected(DisconnectedInfo {
                reason: DisconnectReason::ReplacedByNewConnection,
                profile_id,
                ..
            }) if profile_id.as_str() == "p-a"
        )
    });
    let disconnected_at =
        disconnected_at.unwrap_or_else(|| panic!("missing Replaced event: {seen:?}"));
    let disconnecting_at = seen
        .iter()
        .position(|event| *event == Event::StateChanged(ConnectionState::Disconnecting))
        .unwrap_or_else(|| panic!("missing Disconnecting: {seen:?}"));
    let connecting_at = seen
        .iter()
        .position(|event| *event == Event::StateChanged(ConnectionState::Connecting))
        .unwrap_or_else(|| panic!("missing Connecting: {seen:?}"));
    assert!(
        disconnecting_at < disconnected_at && disconnected_at < connecting_at,
        "expected Disconnecting → Disconnected(Replaced) → Connecting: {seen:?}"
    );
    assert_eq!(
        service.active_sftp().expect("active").profile_id,
        ProfileId::from("p-b")
    );
    // Both SSH sessions reached the server; the first was cleanly closed.
    assert_eq!(server.state.sessions(), 2);
    assert_eq!(server.state.sftp_sessions(), 2);

    // User disconnect.
    let mut seen = Vec::new();
    assert!(service.disconnect());
    let info = expect_disconnected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p-b"));
    assert_eq!(info.reason, DisconnectReason::UserRequested);
    assert_eq!(
        seen.first(),
        Some(&Event::StateChanged(ConnectionState::Disconnecting))
    );
    assert!(service.active_sftp().is_none());

    // Disconnect while idle emits nothing and does not crash.
    assert!(service.disconnect());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(service.try_recv_event().is_none());

    server.stop().await;
}

#[tokio::test]
async fn disconnect_while_waiting_for_host_key_cancels_without_saving() {
    let env = TestEnv::new("disconnect-prompt");
    let server = TestServer::start(&env, Vec::new()).await;
    let mut service = env.service();

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-wait", server.port(), PASSWORD)));
    let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
    assert_eq!(prompt.kind, HostKeyPromptKind::Unknown);

    assert!(service.disconnect());
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::Cancelled);
    assert_eq!(failure.stage, ConnectStage::Connecting);
    assert!(failure.user_message().contains("取消"));

    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(service.try_recv_event().is_none());
    assert!(server.state.auth_log().is_empty());
    assert!(!env.known_hosts.exists());
    assert!(service.active_sftp().is_none());

    // A stale answer after cancellation is ignored.
    assert!(service.respond_host_key(HostKeyDecision::TrustAndSave));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(service.try_recv_event().is_none());
    assert!(!env.known_hosts.exists());
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Network error mapping and timeout semantics
// ---------------------------------------------------------------------------

#[tokio::test]
async fn network_errors_map_to_readable_categories() {
    let env = TestEnv::new("network");

    // 1. Silent TCP peer (accepts but never speaks SSH) → handshake timeout.
    let dummy = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let dummy_port = dummy.local_addr().unwrap().port();
    let holder = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = dummy.accept().await {
            held.push(socket);
        }
        held
    });
    let short_config = env.config().with_timeouts(
        Duration::from_millis(250),
        Duration::from_secs(2),
        Duration::from_secs(2),
    );
    let mut timeout_service = SshService::new(short_config).expect("service");
    let mut seen = Vec::new();
    assert!(timeout_service.connect(password_request("p-timeout", dummy_port, PASSWORD)));
    let failure = expect_connect_failed(&mut timeout_service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::ConnectionTimedOut);
    assert_eq!(failure.stage, ConnectStage::Connecting);
    assert!(failure.user_message().contains("超时"));
    assert!(failure.user_message().contains("连接"));
    assert!(timeout_service.active_sftp().is_none());
    holder.abort();

    let mut service = env.service();

    // 2. Nothing listens on the port → refused (or OS-level timeout).
    let probe = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let closed_port = probe.local_addr().unwrap().port();
    drop(probe);
    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-refused", closed_port, PASSWORD)));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert!(
        matches!(
            failure.error,
            ConnectError::ConnectionRefused | ConnectError::ConnectionTimedOut
        ),
        "unexpected error for a closed port: {:?}",
        failure.error
    );
    assert_eq!(failure.stage, ConnectStage::Connecting);
    assert!(!failure.user_message().is_empty());

    // 3. DNS failure: a label longer than 63 characters cannot resolve.
    let bad_host = format!("{}.invalid", "x".repeat(64));
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest {
        host: bad_host,
        ..password_request("p-dns", 22, PASSWORD)
    }));
    let failure = expect_connect_failed(&mut service, &mut seen).await;
    assert_eq!(failure.error, ConnectError::DnsResolutionFailed);
    assert_eq!(failure.stage, ConnectStage::Connecting);
    assert!(failure.user_message().contains("主机名"));
}

#[tokio::test]
async fn host_key_review_time_does_not_count_as_connect_timeout() {
    let env = TestEnv::new("prompt-timeout");
    let server = TestServer::start(&env, Vec::new()).await;
    let config = env.config().with_timeouts(
        Duration::from_millis(250),
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    let mut service = SshService::new(config).expect("service");

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-slow-prompt", server.port(), PASSWORD)));
    let prompt = expect_host_key_prompt(&mut service, &mut seen).await;
    assert_eq!(prompt.kind, HostKeyPromptKind::Unknown);

    // Keep the prompt open much longer than connect_timeout: the timeout must
    // pause while the user reviews the fingerprint.
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(
        service.try_recv_event().is_none(),
        "connect timeout must not fire while the host key prompt is open"
    );
    assert!(service.respond_host_key(HostKeyDecision::TrustAndSave));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.home_dir, "/");
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::ConnectFailed(_))),
        "{seen:?}"
    );
    assert_eq!(
        known_hosts::lookup(
            &env.known_hosts,
            "127.0.0.1",
            server.port(),
            &server.host_key_pub()
        )
        .unwrap(),
        KnownHostStatus::Match
    );

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    server.stop().await;
}

// ---------------------------------------------------------------------------
// Passive disconnect (server initiated)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn server_disconnect_reports_reason_and_clears_session() {
    let env = TestEnv::new("passive");
    let server = TestServer::start(&env, Vec::new()).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();
    // This test covers the legacy passive-disconnect path, so disable the
    // automatic reconnect cycle that production enables.
    let mut service = SshService::new(env.config().with_auto_reconnect(false)).expect("service");

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-passive", server.port(), PASSWORD)));
    let _ = expect_connected(&mut service, &mut seen).await;
    assert!(service.active_sftp().is_some());

    // Stopping the server sends SSH_MSG_DISCONNECT to connected sessions.
    server.stop().await;

    let mut seen = Vec::new();
    let info = expect_disconnected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, ProfileId::from("p-passive"));
    assert!(
        matches!(
            info.reason,
            DisconnectReason::Remote { .. } | DisconnectReason::Transport(_)
        ),
        "unexpected disconnect reason: {:?}",
        info.reason
    );
    assert!(!info.reason.user_message().is_empty());
    assert!(service.active_sftp().is_none());
    assert!(seen.contains(&Event::StateChanged(ConnectionState::Disconnected)));

    let log_text = env.log_text();
    assert!(log_text.contains("event=disconnected"), "{log_text}");
    assert!(!log_text.contains(PASSWORD), "{log_text}");
}

#[tokio::test]
async fn unexpected_disconnect_reconnects_after_server_restart() {
    let env = TestEnv::new("reconnect-restart");
    let server = TestServer::start(&env, Vec::new()).await;
    let port = server.port();
    let host_key = server.host_key.clone();
    let state = server.state.clone();
    known_hosts::learn(&env.known_hosts, "127.0.0.1", port, &server.host_key_pub()).unwrap();
    let config = env
        .config()
        .with_reconnect_backoff(vec![Duration::from_millis(60), Duration::from_millis(80)]);
    let mut service = SshService::new(config).expect("service");

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-reconnect", port, PASSWORD)));
    expect_connected(&mut service, &mut seen).await;

    // Stopping the server drops the live session; automatic reconnect starts
    // immediately and keeps retrying with the configured backoff.
    server.stop().await;
    let wait = recv_until(&mut service, &mut seen, |event| {
        matches!(
            event,
            Event::Reconnect(snapshot)
                if snapshot.failures >= 1
                    && matches!(snapshot.phase, ReconnectPhase::Waiting { .. })
        )
    })
    .await;
    let Event::Reconnect(snapshot) = wait else {
        unreachable!()
    };
    assert_eq!(snapshot.profile_id, ProfileId::from("p-reconnect"));
    assert!(matches!(
        snapshot.last_error,
        Some(ConnectError::ConnectionRefused)
    ));
    assert!(service.active_sftp().is_none());

    // Bring the same server back on the same port: the next backoff attempt
    // reconnects and the SFTP session is active again.
    let restarted = test_server::start_on(host_key, state, env.sftp_root.clone(), port)
        .await
        .expect("restart server");
    let seen_after = &mut Vec::new();
    let info = expect_connected(&mut service, seen_after).await;
    assert_eq!(info.profile_id, ProfileId::from("p-reconnect"));
    assert_eq!(service.active_sftp().expect("active").port, port);
    assert!(
        seen_after.iter().any(|event| matches!(
            event,
            Event::Reconnect(snapshot) if snapshot.failures >= 1
        )),
        "expected reconnect status before success: {seen_after:?}"
    );
    let log_text = env.log_text();
    for needle in [
        "event=reconnect_started",
        "event=reconnect_attempt",
        "event=reconnect_failed",
        "event=reconnect_wait",
        "event=reconnected",
    ] {
        assert!(log_text.contains(needle), "missing {needle} in {log_text}");
    }
    assert!(!log_text.contains(PASSWORD), "{log_text}");

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    restarted.stop().await;
}

#[tokio::test]
async fn retry_now_skips_backoff_and_disconnect_stops_reconnect() {
    let env = TestEnv::new("reconnect-control");
    let server = TestServer::start(&env, Vec::new()).await;
    let port = server.port();
    known_hosts::learn(&env.known_hosts, "127.0.0.1", port, &server.host_key_pub()).unwrap();
    // A very long backoff proves RetryNow does not wait for the timer.
    let config = env
        .config()
        .with_reconnect_backoff(vec![Duration::from_secs(30)]);
    let mut service = SshService::new(config).expect("service");

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-control", port, PASSWORD)));
    expect_connected(&mut service, &mut seen).await;
    server.stop().await;

    recv_until(&mut service, &mut seen, |event| {
        matches!(
            event,
            Event::Reconnect(snapshot)
                if snapshot.failures >= 1
                    && matches!(snapshot.phase, ReconnectPhase::Waiting { .. })
        )
    })
    .await;
    assert!(service.retry_now());
    let attempt = recv_until(&mut service, &mut seen, |event| {
        matches!(
            event,
            Event::Reconnect(snapshot)
                if snapshot.attempt == 2
                    && snapshot.failures == 1
                    && matches!(snapshot.phase, ReconnectPhase::Attempting)
        )
    })
    .await;
    assert!(matches!(attempt, Event::Reconnect(_)));

    // Explicit disconnect cancels the reconnect cycle and reports the old
    // user-requested disconnect sequence.
    assert!(service.disconnect());
    let mut after = Vec::new();
    let info = expect_disconnected(&mut service, &mut after).await;
    assert_eq!(info.profile_id, ProfileId::from("p-control"));
    assert_eq!(info.reason, DisconnectReason::UserRequested);
    assert!(service.active_sftp().is_none());
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !matches!(
            service.try_recv_event(),
            Some(Event::Reconnect(_) | Event::Connected(_))
        ),
        "reconnect must stay stopped after user disconnect"
    );
    let log_text = env.log_text();
    assert!(
        log_text.contains("event=reconnect_stopped") && log_text.contains("reason=user_disconnect"),
        "{log_text}"
    );
}

#[tokio::test]
async fn terminal_auth_failure_stops_reconnect_instead_of_looping() {
    let env = TestEnv::new("reconnect-auth");
    let server = TestServer::start(&env, Vec::new()).await;
    let port = server.port();
    let host_key = server.host_key.clone();
    let sftp_root = env.sftp_root.clone();
    known_hosts::learn(&env.known_hosts, "127.0.0.1", port, &server.host_key_pub()).unwrap();
    let config = env
        .config()
        .with_reconnect_backoff(vec![Duration::from_millis(40)]);
    let mut service = SshService::new(config).expect("service");

    let mut seen = Vec::new();
    assert!(service.connect(password_request("p-auth", port, PASSWORD)));
    expect_connected(&mut service, &mut seen).await;

    // Restart the server with the same host key but a different password: the
    // next reconnect attempt fails authentication and must not loop.
    server.stop().await;
    let rejecting_state = Arc::new(ServerState::new(USER, "different-password", Vec::new()));
    let restarted = test_server::start_on(host_key, rejecting_state, sftp_root, port)
        .await
        .expect("restart server");

    let mut after = Vec::new();
    let failure = expect_connect_failed(&mut service, &mut after).await;
    assert_eq!(failure.profile_id, ProfileId::from("p-auth"));
    assert_eq!(failure.error, ConnectError::AuthFailedPassword);
    assert!(service.active_sftp().is_none());
    // No reconnect wait/attempt follows a terminal failure.
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert!(!matches!(
        service.try_recv_event(),
        Some(Event::Reconnect(_) | Event::Connected(_))
    ));
    let log_text = env.log_text();
    assert!(log_text.contains("reason=terminal_error"), "{log_text}");
    restarted.stop().await;
}

#[test]
fn reconnect_delay_sequence_caps_at_the_last_backoff() {
    let backoff = vec![
        Duration::from_millis(500),
        Duration::from_secs(1),
        Duration::from_secs(2),
        Duration::from_secs(5),
        Duration::from_secs(10),
    ];
    assert_eq!(
        super::service::reconnect_delay(&backoff, 1),
        Duration::from_millis(500)
    );
    assert_eq!(
        super::service::reconnect_delay(&backoff, 2),
        Duration::from_secs(1)
    );
    assert_eq!(
        super::service::reconnect_delay(&backoff, 3),
        Duration::from_secs(2)
    );
    assert_eq!(
        super::service::reconnect_delay(&backoff, 4),
        Duration::from_secs(5)
    );
    assert_eq!(
        super::service::reconnect_delay(&backoff, 5),
        Duration::from_secs(10)
    );
    assert_eq!(
        super::service::reconnect_delay(&backoff, 99),
        Duration::from_secs(10)
    );
    assert_eq!(
        super::service::reconnect_delay(&[], 1),
        Duration::from_secs(10)
    );
    assert!(ConnectError::ConnectionRefused.is_reconnect_retryable());
    assert!(ConnectError::Transport("x".into()).is_reconnect_retryable());
    assert!(!ConnectError::AuthFailedPassword.is_reconnect_retryable());
    assert!(
        !ConnectError::HostKeyChangedRejected {
            saved_algorithm: "ssh-ed25519".into(),
            saved_fingerprint: "SHA256:old".into(),
            current_algorithm: "ssh-ed25519".into(),
            current_fingerprint: "SHA256:new".into(),
        }
        .is_reconnect_retryable()
    );
}

// ---------------------------------------------------------------------------
// Config store + credentials + engine roundtrip
// ---------------------------------------------------------------------------

#[tokio::test]
async fn profile_store_credentials_and_engine_work_together() {
    let env = TestEnv::new("store-engine");
    let server = TestServer::start(&env, Vec::new()).await;
    known_hosts::learn(
        &env.known_hosts,
        "127.0.0.1",
        server.port(),
        &server.host_key_pub(),
    )
    .unwrap();

    let creds = Arc::new(MemoryCredentialStore::new());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock(FIXED_SECS));
    let profiles_path = env.dir.path().join("profiles.json");
    let (mut store, notice) = ProfileStore::open(&profiles_path, creds.clone(), clock.clone());
    assert!(notice.is_none());

    let draft = ProfileDraft {
        name: String::new(),
        host: "127.0.0.1".to_string(),
        port: server.port().to_string(),
        username: USER.to_string(),
        auth_method: AuthMethodKind::Password,
        key_path: String::new(),
        remember_password: true,
        remember_passphrase: false,
    };
    let profile = store.create(draft.validate().unwrap()).unwrap();
    assert_eq!(profile.display_name(), format!("{USER}@127.0.0.1"));
    assert_eq!(profile.endpoint(), format!("127.0.0.1:{}", server.port()));
    store
        .sync_credentials(
            &profile,
            &SecretInput {
                password: Some(PASSWORD.to_string()),
                passphrase: None,
            },
        )
        .unwrap();
    assert_eq!(
        creds.get_password(&profile.id).unwrap().as_deref(),
        Some(PASSWORD)
    );
    let json = std::fs::read_to_string(&profiles_path).unwrap();
    assert!(!json.contains(PASSWORD), "{json}");

    let mut config = env.config();
    config.credentials = Some(creds.clone());
    let mut service = SshService::new(config).expect("service");
    let mut seen = Vec::new();
    assert!(service.connect(ConnectRequest::from_profile(
        &profile,
        ConnectCredential::Saved
    )));
    let info = expect_connected(&mut service, &mut seen).await;
    assert_eq!(info.profile_id, profile.id);

    // Record the successful connection time and reload the store.
    let used = store.record_last_used(&profile.id).unwrap();
    assert_eq!(used.last_used_at.as_deref(), Some(FIXED_RFC3339));
    let (reloaded, _) = ProfileStore::open(&profiles_path, creds.clone(), clock);
    assert_eq!(
        reloaded.get(&profile.id).unwrap().last_used_at.as_deref(),
        Some(FIXED_RFC3339)
    );

    // Deleting the profile also deletes its saved password (US-106 AC2).
    let outcome = store.delete(&profile.id).unwrap();
    assert!(outcome.credential_warnings.is_empty());
    assert_eq!(creds.get_password(&profile.id).unwrap(), None);
    assert!(
        !std::fs::read_to_string(&profiles_path)
            .unwrap()
            .contains("127.0.0.1")
    );

    service.disconnect();
    let _ = expect_disconnected(&mut service, &mut Vec::new()).await;
    server.stop().await;
}

#[tokio::test]
async fn exec_command_is_not_logged_without_an_active_session() {
    let env = TestEnv::new("exec-log-disconnected");
    let service = env.service();
    let receiver = service
        .open_exec(
            "find --version 2>/dev/null".to_string(),
            Duration::from_millis(200),
        )
        .expect("worker command channel");
    let result = receiver.await.expect("exec reply");
    assert!(
        matches!(result, Err(ExecError::NotConnected)),
        "expected NotConnected, got {result:?}"
    );
    let log = env.log_text();
    assert!(!log.contains("exec_command"), "log: {log}");
    assert!(!log.contains("exec_failed"), "log: {log}");
}
