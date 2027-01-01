//! In-process SSH + SFTP server on 127.0.0.1 for the M1a engine tests.
//!
//! Adapted from the technical spike S-6 test server (itself adapted from
//! Spike S-5). It lets the engine tests exercise host key prompts,
//! authentication, SFTP `realpath(".")` and server-side disconnects on
//! loopback only, without network access, credentials or an sshd.
//!
//! Only compiled under `#[cfg(test)]`.
//!
//! The SFTP side is a small sandbox rooted at a temporary directory.
//!
//! The server answers client keepalive global requests
//! (`keepalive@openssh.com`) with `SSH_MSG_REQUEST_FAILURE`, the same way
//! OpenSSH does, and its own `inactivity_timeout` is disabled so that idle
//! connections are only governed by the client's keepalive settings.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use russh::keys::PrivateKey;
use russh::keys::key::safe_rng;
use russh::keys::ssh_key::{Algorithm, PublicKey};
use russh::server::{Auth, ChannelOpenHandle, Msg, Server as _, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode, Version,
};
use russh_sftp::server::Handler as SftpHandler;
use tokio::sync::oneshot;

/// Records one authentication attempt seen by the test server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthRecord {
    pub method: String,
    pub ok: bool,
    pub algorithm: Option<String>,
}

/// How the in-process test server answers remote `exec` requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecBehavior {
    /// `find --version` reports GNU findutils; `find` streams synthetic GNU
    /// `-printf` records from the SFTP sandbox tree.
    GnuFind,
    /// `find --version` fails with a BSD-style error (no GNU marker).
    NonGnuFind,
    /// Every exec request is rejected with `CHANNEL_FAILURE`.
    RejectExec,
    /// Probe succeeds as GNU; the `find` command exits with status 127 and
    /// no output.
    FindExit127,
    /// Probe succeeds as GNU; the `find` command prints an invalid record
    /// and exits 0.
    FindInvalidFirst,
    /// Probe succeeds as GNU; the `find` command streams valid records but
    /// exits with status 1 (e.g. unreadable subdirectory).
    FindExit1Partial,
    /// Exec requests are accepted but produce no output and never exit.
    HangProbe,
    /// Probe succeeds as GNU; the `find` command produces no output and
    /// never exits.
    HangFind,
}

/// Authentication policy and audit log shared by all connections.
pub struct ServerState {
    pub user: String,
    pub password: String,
    pub allowed_keys: Vec<PublicKey>,
    pub log: Mutex<Vec<AuthRecord>>,
    /// TCP sessions accepted by the test server (counts reconnect attempts).
    pub sessions: AtomicU64,
    /// Subsystem requests answered with SFTP (one per open SFTP session).
    pub sftp_sessions: AtomicU64,
    exec_behavior: Mutex<ExecBehavior>,
    exec_chunk_size: AtomicUsize,
    exec_chunk_delay_ms: AtomicU64,
    exec_requests: AtomicU64,
    exec_find_requests: AtomicU64,
    exec_early_closes: AtomicU64,
    exec_active: Mutex<HashSet<ChannelId>>,
    exec_cancels: Mutex<HashMap<ChannelId, oneshot::Sender<()>>>,
    pty_requests: Mutex<Vec<(String, u32, u32)>>,
    reject_pty: AtomicBool,
    console_commands: Mutex<Vec<String>>,
    console_channels: Mutex<HashSet<ChannelId>>,
    console_input: Mutex<Vec<u8>>,
    window_changes: Mutex<Vec<(u32, u32)>>,
}

impl ServerState {
    pub fn new(user: &str, password: &str, allowed_keys: Vec<PublicKey>) -> Self {
        Self {
            user: user.to_string(),
            password: password.to_string(),
            allowed_keys,
            log: Mutex::new(Vec::new()),
            sessions: AtomicU64::new(0),
            sftp_sessions: AtomicU64::new(0),
            exec_behavior: Mutex::new(ExecBehavior::GnuFind),
            exec_chunk_size: AtomicUsize::new(16),
            exec_chunk_delay_ms: AtomicU64::new(0),
            exec_requests: AtomicU64::new(0),
            exec_find_requests: AtomicU64::new(0),
            exec_early_closes: AtomicU64::new(0),
            exec_active: Mutex::new(HashSet::new()),
            exec_cancels: Mutex::new(HashMap::new()),
            pty_requests: Mutex::new(Vec::new()),
            reject_pty: AtomicBool::new(false),
            console_commands: Mutex::new(Vec::new()),
            console_channels: Mutex::new(HashSet::new()),
            console_input: Mutex::new(Vec::new()),
            window_changes: Mutex::new(Vec::new()),
        }
    }

    /// Sets how remote `exec` requests are answered.
    pub fn set_exec_behavior(&self, behavior: ExecBehavior) {
        *self.exec_behavior.lock().expect("exec behavior poisoned") = behavior;
    }

    /// Configures chunk size and inter-chunk delay for synthetic `find`
    /// output (tests cancellation and NUL-boundary splitting).
    pub fn set_exec_streaming(&self, chunk_size: usize, delay: Duration) {
        self.exec_chunk_size
            .store(chunk_size.max(1), Ordering::SeqCst);
        self.exec_chunk_delay_ms
            .store(delay.as_millis() as u64, Ordering::SeqCst);
    }

    /// Total remote `exec` requests seen (probe commands included).
    pub fn exec_requests(&self) -> u64 {
        self.exec_requests.load(Ordering::SeqCst)
    }

    /// Remote `find` search commands seen (excludes the version probe).
    pub fn exec_find_requests(&self) -> u64 {
        self.exec_find_requests.load(Ordering::SeqCst)
    }

    /// Exec channels closed by the client while the synthetic command was
    /// still streaming (cancel / early truncation).
    pub fn exec_early_closes(&self) -> u64 {
        self.exec_early_closes.load(Ordering::SeqCst)
    }

    fn exec_behavior(&self) -> ExecBehavior {
        *self.exec_behavior.lock().expect("exec behavior poisoned")
    }

    fn finish_exec_channel(&self, channel: ChannelId) {
        self.exec_active
            .lock()
            .expect("exec active poisoned")
            .remove(&channel);
        self.exec_cancels
            .lock()
            .expect("exec cancels poisoned")
            .remove(&channel);
    }

    fn handle_channel_closed(&self, channel: ChannelId) {
        self.console_channels
            .lock()
            .expect("console channels poisoned")
            .remove(&channel);
        if let Some(cancel) = self
            .exec_cancels
            .lock()
            .expect("exec cancels poisoned")
            .remove(&channel)
        {
            let _ = cancel.send(());
        }
        if self
            .exec_active
            .lock()
            .expect("exec active poisoned")
            .remove(&channel)
        {
            self.exec_early_closes.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub fn sessions(&self) -> u64 {
        self.sessions.load(Ordering::SeqCst)
    }
    /// Terminal type and viewport size of each PTY request seen.
    pub fn pty_requests(&self) -> Vec<(String, u32, u32)> {
        self.pty_requests
            .lock()
            .expect("pty requests poisoned")
            .clone()
    }

    /// Makes `pty_request` answer with `CHANNEL_FAILURE`.
    pub fn set_reject_pty(&self, reject: bool) {
        self.reject_pty.store(reject, Ordering::SeqCst);
    }

    /// Commands received by the synthetic console shell (`cd -- ...`).
    pub fn console_commands(&self) -> Vec<String> {
        self.console_commands
            .lock()
            .expect("console commands poisoned")
            .clone()
    }

    /// Bytes received by synthetic console shell channels, in order.
    pub fn console_input(&self) -> Vec<u8> {
        self.console_input
            .lock()
            .expect("console input poisoned")
            .clone()
    }

    /// Window sizes reported via `window_change_request`.
    pub fn window_changes(&self) -> Vec<(u32, u32)> {
        self.window_changes
            .lock()
            .expect("window changes poisoned")
            .clone()
    }

    /// Number of console shell channels currently open on the server.
    pub fn console_channel_count(&self) -> usize {
        self.console_channels
            .lock()
            .expect("console channels poisoned")
            .len()
    }

    pub fn sftp_sessions(&self) -> u64 {
        self.sftp_sessions.load(Ordering::SeqCst)
    }

    /// Snapshot of the authentication attempts seen so far.
    pub fn auth_log(&self) -> Vec<AuthRecord> {
        self.log.lock().expect("auth log poisoned").clone()
    }

    /// Clears the authentication audit log (test helper).
    pub fn clear_auth_log(&self) {
        self.log.lock().expect("auth log poisoned").clear();
    }
}

/// Generates a fresh Ed25519 host key for the in-process server.
pub fn generate_host_key() -> PrivateKey {
    PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).expect("host key generation failed")
}

/// Handle to a running in-process SSH server.
pub struct ServerHandle {
    pub addr: SocketAddr,
    stop_tx: Option<oneshot::Sender<()>>,
    join: Option<tokio::task::JoinHandle<()>>,
}

impl ServerHandle {
    /// Returns the local port the server listens on.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Gracefully stops the server: every connected session receives
    /// `SSH_MSG_DISCONNECT` (reason `ByApplication`) and the listener port is
    /// released once this returns. Other sessions keep running until then.
    pub async fn stop(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

struct TestServer {
    state: Arc<ServerState>,
    clients: Arc<tokio::sync::Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    sftp_root: PathBuf,
}

impl russh::server::Server for TestServer {
    type Handler = TestSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
        self.state.sessions.fetch_add(1, Ordering::SeqCst);
        TestSession {
            state: self.state.clone(),
            clients: self.clients.clone(),
            sftp_root: self.sftp_root.clone(),
        }
    }
}

struct TestSession {
    state: Arc<ServerState>,
    clients: Arc<tokio::sync::Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    sftp_root: PathBuf,
}

impl russh::server::Handler for TestSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let ok = user == self.state.user && password == self.state.password;
        self.state
            .log
            .lock()
            .expect("auth log poisoned")
            .push(AuthRecord {
                method: "password".to_string(),
                ok,
                algorithm: None,
            });
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let ok = user == self.state.user
            && self
                .state
                .allowed_keys
                .iter()
                .any(|k| k.key_data() == key.public_key.key_data());
        self.state
            .log
            .lock()
            .expect("auth log poisoned")
            .push(AuthRecord {
                method: "publickey".to_string(),
                ok,
                algorithm: Some(key.algorithm.to_string()),
            });
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.clients.lock().await.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel_id: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        let behavior = self.state.exec_behavior();
        self.state.exec_requests.fetch_add(1, Ordering::SeqCst);
        if behavior == ExecBehavior::RejectExec {
            session.channel_failure(channel_id)?;
            return Ok(());
        }
        if command.starts_with("cd -- ") {
            self.state
                .console_commands
                .lock()
                .expect("console commands poisoned")
                .push(command);
            self.state
                .console_channels
                .lock()
                .expect("console channels poisoned")
                .insert(channel_id);
            session.channel_success(channel_id)?;
            return Ok(());
        }
        if !command.starts_with("find --version") {
            self.state.exec_find_requests.fetch_add(1, Ordering::SeqCst);
        }
        session.channel_success(channel_id)?;
        let (cancel_tx, cancel_rx) = oneshot::channel();
        self.state
            .exec_active
            .lock()
            .expect("exec active poisoned")
            .insert(channel_id);
        self.state
            .exec_cancels
            .lock()
            .expect("exec cancels poisoned")
            .insert(channel_id, cancel_tx);
        let handle = session.handle();
        let state = self.state.clone();
        let sftp_root = self.sftp_root.clone();
        tokio::spawn(async move {
            run_test_exec(
                handle, state, sftp_root, channel_id, command, behavior, cancel_rx,
            )
            .await;
        });
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.state.reject_pty.load(Ordering::SeqCst) {
            session.channel_failure(channel)?;
            return Ok(());
        }
        self.state
            .pty_requests
            .lock()
            .expect("pty requests poisoned")
            .push((term.to_string(), col_width, row_height));
        session.channel_success(channel)?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let is_console = self
            .state
            .console_channels
            .lock()
            .expect("console channels poisoned")
            .contains(&channel);
        if is_console {
            self.state
                .console_input
                .lock()
                .expect("console input poisoned")
                .extend_from_slice(data);
            let _ = session.handle().data(channel, data.to_vec()).await;
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.state
            .window_changes
            .lock()
            .expect("window changes poisoned")
            .push((col_width, row_height));
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.state.handle_channel_closed(channel);
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name == "sftp" {
            let channel = self.clients.lock().await.remove(&channel_id);
            if let Some(channel) = channel {
                session.channel_success(channel_id)?;
                self.state.sftp_sessions.fetch_add(1, Ordering::SeqCst);
                let handler = InProcessSftp::new(self.sftp_root.clone());
                russh_sftp::server::run(channel.into_stream(), handler).await;
            } else {
                session.channel_failure(channel_id)?;
            }
        } else {
            session.channel_failure(channel_id)?;
        }
        Ok(())
    }
}

/// Runs one synthetic remote `exec` command for the test server.
async fn run_test_exec(
    handle: russh::server::Handle,
    state: Arc<ServerState>,
    sftp_root: PathBuf,
    channel: ChannelId,
    command: String,
    behavior: ExecBehavior,
    mut cancel_rx: oneshot::Receiver<()>,
) {
    if command.starts_with("find --version") {
        match behavior {
            ExecBehavior::HangProbe => {
                let _ = cancel_rx.await;
                state.finish_exec_channel(channel);
                return;
            }
            ExecBehavior::NonGnuFind => {
                send_exec_bytes(
                    &handle,
                    &state,
                    channel,
                    b"find: illegal option -- -\n",
                    &mut cancel_rx,
                )
                .await;
                finish_exec(&handle, &state, channel, 1).await;
                return;
            }
            _ => {
                send_exec_bytes(
                    &handle,
                    &state,
                    channel,
                    b"find (GNU findutils) 4.10.0\n",
                    &mut cancel_rx,
                )
                .await;
                finish_exec(&handle, &state, channel, 0).await;
                return;
            }
        }
    }

    match behavior {
        ExecBehavior::HangFind => {
            let _ = cancel_rx.await;
            state.finish_exec_channel(channel);
            return;
        }
        ExecBehavior::FindExit127 => {
            send_exec_bytes(&handle, &state, channel, &[EXEC_ACK], &mut cancel_rx).await;
            finish_exec(&handle, &state, channel, 127).await;
            return;
        }
        ExecBehavior::FindInvalidFirst => {
            let mut bytes = vec![EXEC_ACK];
            bytes.extend_from_slice(b"\x00\x00\x00\x05\x01not-a-find-record\0");
            send_exec_bytes(&handle, &state, channel, &bytes, &mut cancel_rx).await;
            finish_exec(&handle, &state, channel, 0).await;
            return;
        }
        ExecBehavior::NonGnuFind => {
            finish_exec(&handle, &state, channel, 1).await;
            return;
        }
        _ => {}
    }

    let exit_code = if behavior == ExecBehavior::FindExit1Partial {
        1
    } else {
        0
    };
    let Some((root, pattern)) = parse_find_command(&command) else {
        finish_exec(&handle, &state, channel, 1).await;
        return;
    };
    // The real command starts with `printf '\036';` before `find`, so the
    // acknowledgment byte arrives even when the root does not exist.
    if !send_exec_bytes(&handle, &state, channel, &[EXEC_ACK], &mut cancel_rx).await {
        return;
    }
    let Some(local_root) = resolve_under(&sftp_root, &root) else {
        finish_exec(&handle, &state, channel, 1).await;
        return;
    };
    if !local_root.is_dir() {
        finish_exec(&handle, &state, channel, 1).await;
        return;
    }
    let prune_hidden = command.contains("-prune");
    let mut records: Vec<u8> = Vec::new();
    collect_find_records(&local_root, "", prune_hidden, &pattern, &mut records);
    if !send_exec_bytes(&handle, &state, channel, &records, &mut cancel_rx).await {
        return;
    }
    finish_exec(&handle, &state, channel, exit_code).await;
}

/// Streams bytes in configured chunks (optionally delayed) until the client
/// closes the channel. Returns `false` when the stream was cancelled.
async fn send_exec_bytes(
    handle: &russh::server::Handle,
    state: &ServerState,
    channel: ChannelId,
    bytes: &[u8],
    cancel_rx: &mut oneshot::Receiver<()>,
) -> bool {
    let chunk_size = state.exec_chunk_size.load(Ordering::SeqCst).max(1);
    let delay = Duration::from_millis(state.exec_chunk_delay_ms.load(Ordering::SeqCst));
    for chunk in bytes.chunks(chunk_size) {
        if !delay.is_zero() {
            tokio::select! {
                biased;
                _ = &mut *cancel_rx => {
                    state.finish_exec_channel(channel);
                    return false;
                }
                _ = tokio::time::sleep(delay) => {}
            }
        }
        tokio::select! {
            biased;
            _ = &mut *cancel_rx => {
                state.finish_exec_channel(channel);
                return false;
            }
            sent = handle.data(channel, chunk.to_vec()) => {
                if sent.is_err() {
                    state.finish_exec_channel(channel);
                    return false;
                }
            }
        }
    }
    true
}

async fn finish_exec(
    handle: &russh::server::Handle,
    state: &ServerState,
    channel: ChannelId,
    exit_code: u32,
) {
    state.finish_exec_channel(channel);
    let _ = handle.exit_status_request(channel, exit_code).await;
    let _ = handle.eof(channel).await;
    let _ = handle.close(channel).await;
}

/// Acknowledgment byte emitted by the command's `printf '\036';` prefix.
const EXEC_ACK: u8 = 0x1e;

/// Parses one shell single-quoted word starting at `input[0] == '\''`.
/// Returns the decoded word and the remainder after the closing quote
/// (handles shell `'\''` escapes).
fn parse_single_quoted(input: &str) -> Option<(String, &str)> {
    let mut rest = input.strip_prefix('\'')?;
    let mut out = String::new();
    loop {
        let end = rest.find('\'')?;
        out.push_str(&rest[..end]);
        rest = &rest[end + 1..];
        if let Some(after) = rest.strip_prefix("\\''") {
            out.push('\'');
            rest = after;
        } else {
            return Some((out, rest));
        }
    }
}

/// Extracts the quoted root and `-iname` glob pattern from the fixed command
/// generated by the search engine.
fn parse_find_command(command: &str) -> Option<(String, String)> {
    let rest = command.strip_prefix("printf '\\036'; find ")?;
    let (root, rest) = parse_single_quoted(rest)?;
    let rest = rest.trim_start().strip_prefix("-mindepth 1")?;
    let pattern_at = rest.find("-iname ")?;
    let after_flag = &rest[pattern_at + "-iname ".len()..];
    let (pattern, rest) = parse_single_quoted(after_flag)?;
    if !rest.trim_start().starts_with("-printf ") {
        return None;
    }
    Some((root, pattern))
}

/// Case-insensitive GNU `-iname` glob matching for the patterns produced by
/// the search engine (`\` escapes, `*`, `?`; literal brackets never arrive
/// unescaped because the client escapes them in the query).
fn glob_matches(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy)]
    enum Token {
        Star,
        Any,
        Literal(char),
    }
    let lowered_pattern = pattern.to_lowercase();
    let mut tokens = Vec::new();
    let mut chars = lowered_pattern.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(escaped) => tokens.push(Token::Literal(escaped)),
                None => tokens.push(Token::Literal('\\')),
            },
            '*' => tokens.push(Token::Star),
            '?' => tokens.push(Token::Any),
            other => tokens.push(Token::Literal(other)),
        }
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut previous = vec![false; text.len() + 1];
    previous[0] = true;
    for token in tokens {
        let mut current = vec![false; text.len() + 1];
        match token {
            Token::Star => {
                current[0] = previous[0];
                for index in 1..=text.len() {
                    current[index] = previous[index] || current[index - 1];
                }
            }
            Token::Any => {
                if !text.is_empty() {
                    current[1..].copy_from_slice(&previous[..text.len()]);
                }
            }
            Token::Literal(expected) => {
                for index in 1..=text.len() {
                    current[index] = previous[index - 1] && text[index - 1] == expected;
                }
            }
        }
        previous = current;
    }
    previous[text.len()]
}

/// Appends GNU `-printf '%y\t%s\t%T@\t%m\t%P\0'` records for matching
/// entries and `S\0` progress markers for non-matching entries of the sandbox
/// directory tree rooted at `dir` (root itself excluded); directories are
/// still descended even when their own name does not match.
fn collect_find_records(
    dir: &Path,
    rel_prefix: &str,
    prune_hidden: bool,
    pattern: &str,
    out: &mut Vec<u8>,
) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(String, PathBuf)> = read_dir
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path) in items {
        if prune_hidden && name.starts_with('.') {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        let kind = if file_type.is_symlink() {
            'l'
        } else if file_type.is_dir() {
            'd'
        } else if file_type.is_file() {
            'f'
        } else {
            'p'
        };
        let rel = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        if glob_matches(pattern, &name) {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            let mode = file_mode(&meta, kind == 'd');
            let size = meta.len();
            let line = format!("{kind}\t{size}\t{mtime}.0000000000\t{mode:o}\t{rel}\0");
            out.extend_from_slice(line.as_bytes());
        } else {
            out.extend_from_slice(b"S\0");
        }
        if kind == 'd' {
            collect_find_records(&path, &rel, prune_hidden, pattern, out);
        }
    }
}

#[cfg(unix)]
fn file_mode(meta: &std::fs::Metadata, _is_dir: bool) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn file_mode(_meta: &std::fs::Metadata, is_dir: bool) -> u32 {
    if is_dir { 0o755 } else { 0o644 }
}

/// Starts an in-process SSH server on an ephemeral 127.0.0.1 port.
pub async fn start(
    host_key: PrivateKey,
    state: Arc<ServerState>,
    sftp_root: PathBuf,
) -> Result<ServerHandle, String> {
    start_on(host_key, state, sftp_root, 0).await
}

/// Starts an in-process SSH server on `127.0.0.1:<port>` (`0` = ephemeral).
///
/// Passing an explicit port lets a caller stop the server and start a new one
/// on the same port to simulate "server restart".
pub async fn start_on(
    host_key: PrivateKey,
    state: Arc<ServerState>,
    sftp_root: PathBuf,
    port: u16,
) -> Result<ServerHandle, String> {
    // SO_REUSEADDR lets a restart bind the same port while connections from
    // the previous server instance are still in TIME_WAIT.
    let socket = tokio::net::TcpSocket::new_v4().map_err(|e| format!("socket() failed: {e}"))?;
    socket
        .set_reuseaddr(true)
        .map_err(|e| format!("set_reuseaddr failed: {e}"))?;
    socket
        .bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .map_err(|e| format!("bind 127.0.0.1:{port} failed: {e}"))?;
    let listener = socket
        .listen(1024)
        .map_err(|e| format!("listen failed: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?;

    let mut config = russh::server::Config::default();
    config.keys = vec![host_key];
    config.auth_rejection_time = Duration::from_millis(20);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    // Idle connections must only be governed by the client's keepalive
    // settings while a test runs; the S-5 test server used 60 s here.
    config.inactivity_timeout = None;
    config.keepalive_interval = None;
    let config = Arc::new(config);

    let state_for_task = state.clone();
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        let mut server = TestServer {
            state: state_for_task,
            clients: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            sftp_root,
        };
        let mut running = server.run_on_socket(config, &listener);
        let shutdown = running.handle();
        tokio::select! {
            _ = stop_rx => {
                // Stops the accept loop and tells every connection task to send
                // SSH_MSG_DISCONNECT and close its socket.
                shutdown.shutdown("rfm-s6 test server stopping".to_string());
                let _ = (&mut running).await;
            }
            _ = &mut running => {}
        }
    });

    Ok(ServerHandle {
        addr,
        stop_tx: Some(stop_tx),
        join: Some(join),
    })
}

/// Maps an SFTP path to a path under `root`; `..` may not escape the root.
pub fn resolve_under(root: &Path, sftp_path: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in sftp_path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
                if !out.starts_with(root) {
                    return None;
                }
            }
            other => out.push(other),
        }
    }
    Some(out)
}

fn io_status(err: &std::io::Error) -> StatusCode {
    match err.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

fn ok_status(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

fn text(sftp: &SftpString) -> Result<&str, StatusCode> {
    std::str::from_utf8(sftp.as_bytes()).map_err(|_| StatusCode::BadMessage)
}

struct DirSlot {
    entries: Vec<File>,
    sent: bool,
}

struct InProcessSftp {
    root: PathBuf,
    next_handle: u32,
    dirs: HashMap<Vec<u8>, DirSlot>,
    files: HashMap<Vec<u8>, std::fs::File>,
}

impl InProcessSftp {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            next_handle: 1,
            dirs: HashMap::new(),
            files: HashMap::new(),
        }
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, StatusCode> {
        resolve_under(&self.root, path).ok_or(StatusCode::PermissionDenied)
    }

    fn handle_bytes(&mut self, tag: char) -> Vec<u8> {
        let id = self.next_handle;
        self.next_handle += 1;
        format!("{tag}{id}").into_bytes()
    }

    fn virtual_path(&self, local: &Path) -> Result<String, StatusCode> {
        let rel = local
            .strip_prefix(&self.root)
            .map_err(|_| StatusCode::Failure)?;
        let mut out = String::from("/");
        out.push_str(&rel.to_string_lossy().replace('\\', "/"));
        Ok(out)
    }
}

impl SftpHandler for InProcessSftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        // A real sftp-server answers NO_SUCH_FILE for a missing path.
        if std::fs::metadata(&local).is_err() {
            return Err(StatusCode::NoSuchFile);
        }
        let virtual_path = self.virtual_path(&local)?;
        Ok(Name {
            id,
            files: vec![File::dummy(virtual_path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        let meta = std::fs::metadata(&local).map_err(|e| io_status(&e))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&meta),
        })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        let meta = std::fs::symlink_metadata(&local).map_err(|e| io_status(&e))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&meta),
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        let read_dir = std::fs::read_dir(&local).map_err(|e| io_status(&e))?;
        let mut entries = Vec::new();
        for entry in read_dir {
            let entry = entry.map_err(|e| io_status(&e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| io_status(&e))?;
            entries.push(File::new(name, FileAttributes::from(&meta)));
        }
        entries.sort_by(|a, b| a.filename.as_bytes().cmp(b.filename.as_bytes()));
        let handle = self.handle_bytes('d');
        self.dirs.insert(
            handle.clone(),
            DirSlot {
                entries,
                sent: false,
            },
        );
        Ok(Handle {
            id,
            handle: SftpHandle::from(handle),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        let slot = self
            .dirs
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::Failure)?;
        if slot.sent {
            return Err(StatusCode::Eof);
        }
        slot.sent = true;
        Ok(Name {
            id,
            files: std::mem::take(&mut slot.entries),
        })
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let local = self.resolve(text(&filename)?)?;
        let options: std::fs::OpenOptions = pflags.into();
        let file = options.open(&local).map_err(|e| io_status(&e))?;
        let handle = self.handle_bytes('f');
        self.files.insert(handle.clone(), file);
        Ok(Handle {
            id,
            handle: SftpHandle::from(handle),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let file = self
            .files
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::Failure)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| io_status(&e))?;
        let cap = (len as usize).min(256 * 1024);
        let mut buf = vec![0u8; cap];
        let mut filled = 0;
        while filled < buf.len() {
            let n = file.read(&mut buf[filled..]).map_err(|e| io_status(&e))?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(filled);
        Ok(Data { id, data: buf })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let file = self
            .files
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::Failure)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| io_status(&e))?;
        file.write_all(&data).map_err(|e| io_status(&e))?;
        Ok(ok_status(id))
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let file = self
            .files
            .get(handle.as_bytes())
            .ok_or(StatusCode::Failure)?;
        let meta = file.metadata().map_err(|e| io_status(&e))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&meta),
        })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.dirs.remove(handle.as_bytes());
        self.files.remove(handle.as_bytes());
        Ok(ok_status(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        std::fs::create_dir(&local).map_err(|e| io_status(&e))?;
        Ok(ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        let local = self.resolve(text(&path)?)?;
        std::fs::remove_dir(&local).map_err(|e| io_status(&e))?;
        Ok(ok_status(id))
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        let local = self.resolve(text(&filename)?)?;
        std::fs::remove_file(&local).map_err(|e| io_status(&e))?;
        Ok(ok_status(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        let old_local = self.resolve(text(&oldpath)?)?;
        let new_local = self.resolve(text(&newpath)?)?;
        std::fs::rename(&old_local, &new_local).map_err(|e| io_status(&e))?;
        Ok(ok_status(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_under_keeps_paths_inside_root() {
        let root = Path::new("/sandbox/root");
        assert_eq!(resolve_under(root, "/"), Some(root.to_path_buf()));
        assert_eq!(
            resolve_under(root, "/a/b.txt"),
            Some(root.join("a").join("b.txt"))
        );
        assert_eq!(
            resolve_under(root, "/a/./b"),
            Some(root.join("a").join("b"))
        );
        assert_eq!(resolve_under(root, "/a/../b"), Some(root.join("b")));
        assert_eq!(resolve_under(root, "/a/../../etc/passwd"), None);
        assert_eq!(resolve_under(root, "../../outside"), None);
        // Absolute-looking paths are always relative to the sandbox root.
        assert_eq!(resolve_under(root, "/../../etc/passwd"), None);
    }

    #[test]
    fn new_state_starts_empty() {
        let state = ServerState::new("tester", "pw", Vec::new());
        assert_eq!(state.sessions(), 0);
        assert_eq!(state.sftp_sessions(), 0);
    }

    #[test]
    fn resolve_under_handles_nested_paths() {
        let root = Path::new("/sandbox/root");
        assert_eq!(
            resolve_under(root, "/a/b/../c/./d.txt"),
            Some(root.join("a").join("c").join("d.txt"))
        );
        assert_eq!(resolve_under(root, "/a/.."), Some(root.to_path_buf()));
        assert_eq!(resolve_under(root, "/.."), None);
        assert_eq!(resolve_under(root, "a/b"), Some(root.join("a").join("b")));
    }
}
