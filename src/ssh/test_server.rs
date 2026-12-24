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

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
        }
    }

    pub fn sessions(&self) -> u64 {
        self.sessions.load(Ordering::SeqCst)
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
