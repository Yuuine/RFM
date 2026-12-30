//! Command/event service for remote directory listing and file operations.
//!
//! Runs on the shared `rfm-ssh` runtime (one background thread, never the UI
//! thread). The UI attaches the live SFTP session after `Connected`, issues
//! commands with caller-chosen `request_id`s and drains events on its timer.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::sync::{mpsc, oneshot, watch};

use crate::config::ProfileId;
use crate::logging::{AppLog, LogLevel, raw_event};
use crate::sftp::entry::{EntryKind, FsEntry};
use crate::sftp::error::{FsError, FsErrorKind};
use crate::sftp::path::{join_remote, normalize_remote, resolve_link_target, validate_entry_name};
use crate::sftp::search::{
    ExecFallback, ExecSearchOutcome, ExecTimeouts, ProbeOutcome, SearchHit, SearchLimits,
    SearchOptions, SearchSnapshot, probe_gnu_find, scan_exec, scan_recursive,
};
use crate::ssh::{ActiveSftp, ExecError, ExecStream, SshExecHandle, runtime_handle};

/// Caller-chosen request identifier echoed on the completion event.
pub type RequestId = u64;

/// Source of one-shot remote `exec` streams used by the search engine.
///
/// Production wires it to [`SshExecHandle`]; tests may inject another
/// implementation.
pub trait ExecOpener: Send + Sync {
    /// Requests a one-shot remote command stream on the active connection.
    fn open_exec(
        &self,
        command: String,
        timeout: Duration,
    ) -> Option<oneshot::Receiver<Result<ExecStream, ExecError>>>;
}

impl ExecOpener for SshExecHandle {
    fn open_exec(
        &self,
        command: String,
        timeout: Duration,
    ) -> Option<oneshot::Receiver<Result<ExecStream, ExecError>>> {
        SshExecHandle::open_exec(self, command, timeout)
    }
}

/// Live control SFTP session handed to the service after `Connected`.
#[derive(Clone)]
pub struct FsSession {
    /// Profile that owns the session.
    pub profile_id: ProfileId,
    /// Home directory from SFTP `realpath(".")` (normalized).
    pub home_dir: String,
    /// The live russh-sftp session of the control connection.
    pub sftp: Arc<SftpSession>,
}

impl fmt::Debug for FsSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FsSession")
            .field("profile_id", &self.profile_id)
            .field("home_dir", &self.home_dir)
            .finish_non_exhaustive()
    }
}

impl From<ActiveSftp> for FsSession {
    fn from(active: ActiveSftp) -> Self {
        Self {
            profile_id: active.profile_id,
            home_dir: normalize_remote(&active.home_dir),
            sftp: active.sftp,
        }
    }
}

/// Commands accepted by [`FsService`].
#[derive(Debug, Clone)]
pub enum FsCommand {
    /// Bind the live control SFTP session (sent right after `Connected`).
    Attach(FsSession),
    /// Clear the session (sent at disconnect); later operations fail fast
    /// with `NotConnected`.
    Detach,
    /// List a directory (`path` is a normalized absolute remote path).
    ListDir { request_id: RequestId, path: String },
    /// Create a folder under `parent`; `新建文件夹`-style names get a numeric
    /// suffix (`<name> (2)`, …) when the name is already taken.
    CreateFolder {
        request_id: RequestId,
        parent: String,
        name: String,
    },
    /// Create an empty file under `parent`; taken names get a numeric suffix
    /// (`<name> (2)`, …) and an existing file is never truncated.
    CreateFile {
        request_id: RequestId,
        parent: String,
        name: String,
    },
    /// Rename `from` to `to` (both absolute remote paths in the same directory).
    Rename {
        request_id: RequestId,
        from: String,
        to: String,
    },
    /// Delete each path (files and symlinks directly, directories recursively);
    /// one `DeleteItem` event per path is sent, then `DeleteFinished`.
    Delete {
        request_id: RequestId,
        paths: Vec<String>,
    },
    /// Recursively search entries below `root` whose names match `query`;
    /// throttled top-K `SearchSnapshot` events arrive while scanning followed
    /// by `SearchFinished` (or `SearchFailed`). A new `StartSearch` cancels
    /// the previous search.
    StartSearch {
        request_id: RequestId,
        root: String,
        show_hidden: bool,
        query: String,
    },
    /// Cancels the in-flight search when `request_id` matches it.
    CancelSearch { request_id: RequestId },
}

/// Events emitted by [`FsService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsEvent {
    /// Directory listing succeeded.
    Listed {
        request_id: RequestId,
        path: String,
        entries: Vec<FsEntry>,
    },
    /// Directory listing failed.
    ListFailed {
        request_id: RequestId,
        path: String,
        error: FsError,
    },
    /// Folder created (with the final, possibly suffixed name).
    FolderCreated {
        request_id: RequestId,
        parent: String,
        path: String,
        name: String,
    },
    /// Folder creation failed; `requested_name` is the base name the UI asked for.
    FolderCreateFailed {
        request_id: RequestId,
        parent: String,
        requested_name: String,
        error: FsError,
    },
    /// Empty file created (with the final, possibly suffixed name).
    FileCreated {
        request_id: RequestId,
        parent: String,
        path: String,
        name: String,
    },
    /// Empty file creation failed; `requested_name` is the base name the UI asked for.
    FileCreateFailed {
        request_id: RequestId,
        parent: String,
        requested_name: String,
        error: FsError,
    },
    /// Rename succeeded.
    Renamed {
        request_id: RequestId,
        from: String,
        to: String,
    },
    /// Rename failed.
    RenameFailed {
        request_id: RequestId,
        from: String,
        to: String,
        error: FsError,
    },
    /// Result for one top-level item of a delete request.
    DeleteItem {
        request_id: RequestId,
        path: String,
        result: Result<(), FsError>,
    },
    /// All top-level items of a delete request have been processed.
    DeleteFinished { request_id: RequestId },
    /// Throttled top-K snapshot of a recursive search, replacing the UI list.
    SearchSnapshot {
        request_id: RequestId,
        hits: Arc<[SearchHit]>,
        matched: usize,
        scanned: usize,
        truncated: bool,
    },
    /// A recursive search finished normally (after its final snapshot).
    SearchFinished {
        request_id: RequestId,
        matched: usize,
        scanned: usize,
        truncated: bool,
    },
    /// A recursive search could not start or its root directory was unreadable.
    SearchFailed {
        request_id: RequestId,
        root: String,
        error: FsError,
    },
}

/// Why the service could not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FsServiceError {
    /// The shared `rfm-ssh` runtime is unavailable.
    Runtime(String),
}

impl FsServiceError {
    /// Simplified Chinese message.
    pub fn user_message(&self) -> String {
        match self {
            FsServiceError::Runtime(detail) => format!("无法启动文件操作服务：{detail}"),
        }
    }
}

impl fmt::Display for FsServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for FsServiceError {}

/// Handle to the background SFTP operations worker.
pub struct FsService {
    command_tx: mpsc::UnboundedSender<FsCommand>,
    event_rx: mpsc::UnboundedReceiver<FsEvent>,
}

impl FsService {
    /// Creates the service on the shared `rfm-ssh` runtime.
    pub fn new(log: Option<AppLog>) -> Result<Self, FsServiceError> {
        let handle =
            runtime_handle().map_err(|error| FsServiceError::Runtime(error.to_string()))?;
        Ok(Self::with_runtime_handle(handle, log))
    }

    /// Creates the service with a remote `exec` opener (recursive searches
    /// use the server-side find engine when available and fall back to SFTP).
    pub fn with_exec_opener(
        log: Option<AppLog>,
        opener: Arc<dyn ExecOpener>,
    ) -> Result<Self, FsServiceError> {
        let handle =
            runtime_handle().map_err(|error| FsServiceError::Runtime(error.to_string()))?;
        Ok(Self::with_runtime_handle_and_opener(
            handle,
            log,
            Some(opener),
        ))
    }

    /// Creates the service on an explicit runtime (tests).
    pub(crate) fn with_runtime_handle(handle: tokio::runtime::Handle, log: Option<AppLog>) -> Self {
        Self::with_runtime_handle_and_opener(handle, log, None)
    }

    fn with_runtime_handle_and_opener(
        handle: tokio::runtime::Handle,
        log: Option<AppLog>,
        exec_opener: Option<Arc<dyn ExecOpener>>,
    ) -> Self {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        handle.spawn(run_worker(command_rx, event_tx, log, exec_opener));
        Self {
            command_tx,
            event_rx,
        }
    }

    /// Sends a command; returns `false` when the worker has exited.
    pub fn send(&self, command: FsCommand) -> bool {
        self.command_tx.send(command).is_ok()
    }

    /// Binds the live control SFTP session.
    pub fn attach(&self, active: ActiveSftp) -> bool {
        self.send(FsCommand::Attach(active.into()))
    }

    /// Clears the bound session.
    pub fn detach(&self) -> bool {
        self.send(FsCommand::Detach)
    }

    /// Pops the next event without blocking (UI timer polling).
    pub fn try_recv_event(&mut self) -> Option<FsEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Awaits the next event (tests / async consumers).
    pub async fn recv_event(&mut self) -> Option<FsEvent> {
        self.event_rx.recv().await
    }
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

/// Cached result of the per-session GNU find capability probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExecMode {
    GnuFind,
    Unsupported,
}

struct ExecCapability {
    generation: u64,
    mode: Option<ExecMode>,
}

fn reset_capability(capability: &Mutex<ExecCapability>) {
    let mut guard = capability.lock().unwrap_or_else(|e| e.into_inner());
    guard.generation = guard.generation.wrapping_add(1);
    guard.mode = None;
}

fn set_capability(capability: &Mutex<ExecCapability>, generation: u64, mode: ExecMode) {
    let mut guard = capability.lock().unwrap_or_else(|e| e.into_inner());
    if guard.generation == generation {
        guard.mode = Some(mode);
    }
}

async fn run_worker(
    mut command_rx: mpsc::UnboundedReceiver<FsCommand>,
    event_tx: mpsc::UnboundedSender<FsEvent>,
    log: Option<AppLog>,
    exec_opener: Option<Arc<dyn ExecOpener>>,
) {
    let mut session: Option<FsSession> = None;
    let mut active_search: Option<(RequestId, watch::Sender<bool>)> = None;
    let capability = Arc::new(Mutex::new(ExecCapability {
        generation: 0,
        mode: None,
    }));
    while let Some(command) = command_rx.recv().await {
        match command {
            FsCommand::Attach(attached) => {
                session = Some(attached);
                reset_capability(&capability);
            }
            FsCommand::Detach => {
                cancel_search(&mut active_search);
                session = None;
                reset_capability(&capability);
            }
            FsCommand::CancelSearch { request_id } => {
                if active_search
                    .as_ref()
                    .is_some_and(|(active_id, _)| *active_id == request_id)
                {
                    cancel_search(&mut active_search);
                }
            }
            FsCommand::StartSearch {
                request_id,
                root,
                show_hidden,
                query,
            } => {
                cancel_search(&mut active_search);
                let root = normalize_remote(&root);
                let Some(active) = session.clone() else {
                    let error = FsError::new(FsErrorKind::NotConnected);
                    log_failure(&log, "search", &root, &error);
                    let _ = event_tx.send(FsEvent::SearchFailed {
                        request_id,
                        root,
                        error,
                    });
                    continue;
                };
                let (cancel_tx, cancel_rx) = watch::channel(false);
                active_search = Some((request_id, cancel_tx));
                let generation = capability
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .generation;
                tokio::spawn(run_search_task(
                    request_id,
                    root,
                    show_hidden,
                    query,
                    active,
                    exec_opener.clone(),
                    capability.clone(),
                    generation,
                    cancel_rx,
                    event_tx.clone(),
                    log.clone(),
                ));
            }
            other => {
                let Some(active) = session.clone() else {
                    send_not_connected(&event_tx, other, &log);
                    continue;
                };
                let tx = event_tx.clone();
                let log = log.clone();
                tokio::spawn(async move {
                    handle_command(active, other, tx, log).await;
                });
            }
        }
    }
    cancel_search(&mut active_search);
}

#[allow(clippy::too_many_arguments)]
async fn run_search_task(
    request_id: RequestId,
    root: String,
    show_hidden: bool,
    query: String,
    active: FsSession,
    exec_opener: Option<Arc<dyn ExecOpener>>,
    capability: Arc<Mutex<ExecCapability>>,
    generation: u64,
    mut cancel_rx: watch::Receiver<bool>,
    event_tx: mpsc::UnboundedSender<FsEvent>,
    log: Option<AppLog>,
) {
    let options = SearchOptions {
        show_hidden,
        limits: SearchLimits::default(),
    };

    if let Some(opener) = exec_opener {
        let mut mode = {
            let guard = capability.lock().unwrap_or_else(|e| e.into_inner());
            if guard.generation == generation {
                guard.mode
            } else {
                None
            }
        };
        if mode.is_none() {
            match probe_gnu_find(
                opener.as_ref(),
                ExecTimeouts::default().probe,
                &mut cancel_rx,
            )
            .await
            {
                ProbeOutcome::Cancelled => return,
                ProbeOutcome::Gnu => {
                    set_capability(&capability, generation, ExecMode::GnuFind);
                    mode = Some(ExecMode::GnuFind);
                    record_event(&log, LogLevel::Info, "exec_probe", &[("ok", "1")]);
                }
                ProbeOutcome::Unsupported => {
                    set_capability(&capability, generation, ExecMode::Unsupported);
                    mode = Some(ExecMode::Unsupported);
                    record_event(&log, LogLevel::Info, "exec_probe", &[("ok", "0")]);
                }
            }
        }
        if mode == Some(ExecMode::GnuFind) {
            let emit_tx = event_tx.clone();
            let outcome = scan_exec(
                opener.as_ref(),
                &root,
                &query,
                options,
                &mut cancel_rx,
                ExecTimeouts::default(),
                |snapshot| {
                    send_search_snapshot(&emit_tx, request_id, snapshot);
                },
            )
            .await;
            match outcome {
                ExecSearchOutcome::Finished(summary) => {
                    log_search_finished(
                        &log,
                        "exec",
                        summary.scanned,
                        summary.matched,
                        summary.truncated,
                    );
                    let _ = event_tx.send(FsEvent::SearchFinished {
                        request_id,
                        matched: summary.matched,
                        scanned: summary.scanned,
                        truncated: summary.truncated,
                    });
                    return;
                }
                ExecSearchOutcome::Cancelled => return,
                ExecSearchOutcome::Fallback(reason) => {
                    record_fallback(&log, reason);
                    set_capability(&capability, generation, ExecMode::Unsupported);
                }
                ExecSearchOutcome::Failed(error) => {
                    log_failure(&log, "search", &root, &error);
                    let _ = event_tx.send(FsEvent::SearchFailed {
                        request_id,
                        root,
                        error,
                    });
                    return;
                }
            }
        }
    }

    let emit_tx = event_tx.clone();
    let result = scan_recursive(
        active.sftp.clone(),
        &root,
        &query,
        options,
        &mut cancel_rx,
        |snapshot| {
            send_search_snapshot(&emit_tx, request_id, snapshot);
        },
    )
    .await;
    match result {
        Ok(summary) if summary.cancelled => {}
        Ok(summary) => {
            log_search_finished(
                &log,
                "sftp",
                summary.scanned,
                summary.matched,
                summary.truncated,
            );
            let _ = event_tx.send(FsEvent::SearchFinished {
                request_id,
                matched: summary.matched,
                scanned: summary.scanned,
                truncated: summary.truncated,
            });
        }
        Err(error) => {
            log_failure(&log, "search", &root, &error);
            let _ = event_tx.send(FsEvent::SearchFailed {
                request_id,
                root,
                error,
            });
        }
    }
}

fn send_search_snapshot(
    event_tx: &mpsc::UnboundedSender<FsEvent>,
    request_id: RequestId,
    snapshot: SearchSnapshot,
) {
    let _ = event_tx.send(FsEvent::SearchSnapshot {
        request_id,
        hits: snapshot.hits,
        matched: snapshot.matched,
        scanned: snapshot.scanned,
        truncated: snapshot.truncated,
    });
}

fn log_search_finished(
    log: &Option<AppLog>,
    engine: &str,
    scanned: usize,
    matched: usize,
    truncated: bool,
) {
    let scanned = scanned.to_string();
    let matched = matched.to_string();
    let truncated = if truncated { "1" } else { "0" };
    record_event(
        log,
        LogLevel::Info,
        "search_finished",
        &[
            ("engine", engine),
            ("scanned", &scanned),
            ("matched", &matched),
            ("truncated", truncated),
        ],
    );
}

fn record_fallback(log: &Option<AppLog>, reason: ExecFallback) {
    record_event(
        log,
        LogLevel::Info,
        "exec_fallback",
        &[("reason", reason.reason())],
    );
}

fn cancel_search(active: &mut Option<(RequestId, watch::Sender<bool>)>) {
    if let Some((_, cancel)) = active.take() {
        let _ = cancel.send(true);
    }
}

fn send_not_connected(
    event_tx: &mpsc::UnboundedSender<FsEvent>,
    command: FsCommand,
    log: &Option<AppLog>,
) {
    let error = || FsError::new(FsErrorKind::NotConnected);
    match command {
        FsCommand::ListDir { request_id, path } => {
            let error = error();
            log_failure(log, "list_dir", &path, &error);
            let _ = event_tx.send(FsEvent::ListFailed {
                request_id,
                path,
                error,
            });
        }
        FsCommand::CreateFolder {
            request_id,
            parent,
            name,
        } => {
            let error = error();
            log_failure(log, "create_folder", &parent, &error);
            let _ = event_tx.send(FsEvent::FolderCreateFailed {
                request_id,
                parent,
                requested_name: name,
                error,
            });
        }
        FsCommand::CreateFile {
            request_id,
            parent,
            name,
        } => {
            let error = error();
            log_failure(log, "create_file", &parent, &error);
            let _ = event_tx.send(FsEvent::FileCreateFailed {
                request_id,
                parent,
                requested_name: name,
                error,
            });
        }
        FsCommand::Rename {
            request_id,
            from,
            to,
        } => {
            let error = error();
            log_failure(log, "rename", &from, &error);
            let _ = event_tx.send(FsEvent::RenameFailed {
                request_id,
                from,
                to,
                error,
            });
        }
        FsCommand::Delete { request_id, paths } => {
            let failed = paths.len().to_string();
            for path in paths {
                let error = error();
                log_failure(log, "delete", &path, &error);
                let _ = event_tx.send(FsEvent::DeleteItem {
                    request_id,
                    path,
                    result: Err(error),
                });
            }
            record_event(
                log,
                LogLevel::Error,
                "delete_finished",
                &[("deleted", "0"), ("failed", &failed)],
            );
            let _ = event_tx.send(FsEvent::DeleteFinished { request_id });
        }
        FsCommand::StartSearch {
            request_id, root, ..
        } => {
            let error = error();
            let root = normalize_remote(&root);
            log_failure(log, "search", &root, &error);
            let _ = event_tx.send(FsEvent::SearchFailed {
                request_id,
                root,
                error,
            });
        }
        FsCommand::CancelSearch { .. } => {}
        FsCommand::Attach(_) | FsCommand::Detach => {}
    }
}

fn log_failure(log: &Option<AppLog>, operation: &str, path: &str, error: &FsError) {
    record_event(
        log,
        LogLevel::Error,
        "op_failed",
        &[
            ("op", operation),
            ("path", path),
            ("kind", error.kind_name()),
        ],
    );
}

/// Records a raw FS event for both `app.log` and the in-app log console.
fn record_event(log: &Option<AppLog>, level: LogLevel, event: &str, fields: &[(&str, &str)]) {
    if let Some(log) = log {
        let _ = log.record(level, "fs", &raw_event(event, fields));
    }
}

async fn handle_command(
    session: FsSession,
    command: FsCommand,
    event_tx: mpsc::UnboundedSender<FsEvent>,
    log: Option<AppLog>,
) {
    match command {
        FsCommand::ListDir { request_id, path } => {
            let normalized = normalize_remote(&path);
            match list_dir(&session, &normalized).await {
                Ok(entries) => {
                    let _ = event_tx.send(FsEvent::Listed {
                        request_id,
                        path: normalized,
                        entries,
                    });
                }
                Err(error) => {
                    log_failure(&log, "list_dir", &normalized, &error);
                    let _ = event_tx.send(FsEvent::ListFailed {
                        request_id,
                        path: normalized,
                        error,
                    });
                }
            }
        }
        FsCommand::CreateFolder {
            request_id,
            parent,
            name,
        } => {
            let parent = normalize_remote(&parent);
            match create_folder(&session, &parent, &name).await {
                Ok((path, final_name)) => {
                    record_event(&log, LogLevel::Info, "folder_created", &[("path", &path)]);
                    let _ = event_tx.send(FsEvent::FolderCreated {
                        request_id,
                        parent,
                        path,
                        name: final_name,
                    });
                }
                Err(error) => {
                    log_failure(&log, "create_folder", &parent, &error);
                    let _ = event_tx.send(FsEvent::FolderCreateFailed {
                        request_id,
                        parent,
                        requested_name: name,
                        error,
                    });
                }
            }
        }
        FsCommand::CreateFile {
            request_id,
            parent,
            name,
        } => {
            let parent = normalize_remote(&parent);
            match create_file(&session, &parent, &name).await {
                Ok((path, final_name)) => {
                    record_event(&log, LogLevel::Info, "file_created", &[("path", &path)]);
                    let _ = event_tx.send(FsEvent::FileCreated {
                        request_id,
                        parent,
                        path,
                        name: final_name,
                    });
                }
                Err(error) => {
                    log_failure(&log, "create_file", &parent, &error);
                    let _ = event_tx.send(FsEvent::FileCreateFailed {
                        request_id,
                        parent,
                        requested_name: name,
                        error,
                    });
                }
            }
        }
        FsCommand::Rename {
            request_id,
            from,
            to,
        } => {
            let from = normalize_remote(&from);
            let to = normalize_remote(&to);
            match rename(&session, &from, &to).await {
                Ok(()) => {
                    record_event(
                        &log,
                        LogLevel::Info,
                        "renamed",
                        &[("from", &from), ("to", &to)],
                    );
                    let _ = event_tx.send(FsEvent::Renamed {
                        request_id,
                        from,
                        to,
                    });
                }
                Err(error) => {
                    log_failure(&log, "rename", &from, &error);
                    let _ = event_tx.send(FsEvent::RenameFailed {
                        request_id,
                        from,
                        to,
                        error,
                    });
                }
            }
        }
        FsCommand::Delete { request_id, paths } => {
            let mut deleted = 0u32;
            let mut failed = 0u32;
            for path in paths {
                let normalized = normalize_remote(&path);
                let result = delete_item(&session, &normalized).await;
                match &result {
                    Ok(()) => deleted += 1,
                    Err(error) => {
                        failed += 1;
                        log_failure(&log, "delete", &normalized, error);
                    }
                }
                let _ = event_tx.send(FsEvent::DeleteItem {
                    request_id,
                    path: normalized,
                    result,
                });
            }
            if deleted > 0 || failed > 0 {
                let deleted_text = deleted.to_string();
                let failed_text = failed.to_string();
                record_event(
                    &log,
                    if failed == 0 {
                        LogLevel::Info
                    } else {
                        LogLevel::Error
                    },
                    "delete_finished",
                    &[("deleted", &deleted_text), ("failed", &failed_text)],
                );
            }
            let _ = event_tx.send(FsEvent::DeleteFinished { request_id });
        }
        FsCommand::Attach(_)
        | FsCommand::Detach
        | FsCommand::StartSearch { .. }
        | FsCommand::CancelSearch { .. } => {}
    }
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

async fn list_dir(session: &FsSession, path: &str) -> Result<Vec<FsEntry>, FsError> {
    let read_dir = session.sftp.read_dir(path).await.map_err(FsError::from)?;
    let mut entries = Vec::new();
    for entry in read_dir {
        let name = entry.file_name();
        let entry_path = join_remote(path, &name);
        let metadata = entry.metadata();
        let mut item = FsEntry::from_attributes(&name, &entry_path, &metadata);
        if item.kind == EntryKind::Symlink {
            resolve_symlink(session, &mut item).await;
        }
        entries.push(item);
    }
    Ok(entries)
}

/// Best-effort symlink target + "points to a directory" resolution (US-201
/// AC4); failures leave the entry as a plain non-enterable symlink.
async fn resolve_symlink(session: &FsSession, entry: &mut FsEntry) {
    let Ok(target) = session.sftp.read_link(&entry.path).await else {
        return;
    };
    let resolved = resolve_link_target(&entry.path, &target);
    let is_dir = session
        .sftp
        .metadata(&resolved)
        .await
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);
    entry.symlink_target = Some(target);
    entry.symlink_resolved = Some(resolved);
    entry.symlink_is_dir = is_dir;
}

async fn remote_exists(session: &FsSession, path: &str) -> Result<bool, FsError> {
    session.sftp.try_exists(path).await.map_err(FsError::from)
}

/// Creates `parent/name`; if taken, tries `name (2)`, `name (3)`, …
async fn create_folder(
    session: &FsSession,
    parent: &str,
    name: &str,
) -> Result<(String, String), FsError> {
    validate_entry_name(name)?;
    let normalized_parent = normalize_remote(parent);
    for attempt in 1..=10_000u32 {
        let candidate = if attempt == 1 {
            name.to_string()
        } else {
            format!("{name} ({attempt})")
        };
        let path = join_remote(&normalized_parent, &candidate);
        match session.sftp.create_dir(&path).await {
            Ok(()) => return Ok((path, candidate)),
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Failure => {
                // OpenSSH reports an existing name as generic FAILURE; re-check
                // and move on to the next suffix when it is a name clash.
                if remote_exists(session, &path).await.unwrap_or(false) {
                    continue;
                }
                return Err(FsError::from(SftpError::Status(status)));
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                // Missing parent; report as-is.
                return Err(FsError::from(SftpError::Status(status)));
            }
            Err(error) => return Err(FsError::from(error)),
        }
    }
    Err(FsError::new(FsErrorKind::AlreadyExists))
}

/// Creates an empty file `parent/name`; if taken, tries `name (2)`, … and never
/// truncates or opens an existing entry (CREATE | EXCLUDE).
async fn create_file(
    session: &FsSession,
    parent: &str,
    name: &str,
) -> Result<(String, String), FsError> {
    validate_entry_name(name)?;
    let normalized_parent = normalize_remote(parent);
    for attempt in 1..=10_000u32 {
        let candidate = if attempt == 1 {
            name.to_string()
        } else {
            format!("{name} ({attempt})")
        };
        let path = join_remote(&normalized_parent, &candidate);
        // Servers report an existing file/directory differently on create
        // (FAILURE, permission denied, …), so check existence up front and
        // only rely on EXCLUDE to avoid racing with another creator.
        if remote_exists(session, &path).await.unwrap_or(false) {
            continue;
        }
        match session
            .sftp
            .open_with_flags(
                &path,
                OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
            )
            .await
        {
            Ok(file) => {
                file.close()
                    .await
                    .map_err(|error| FsError::from(SftpError::from(error)))?;
                return Ok((path, candidate));
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Failure => {
                // OpenSSH reports an existing name as generic FAILURE; re-check
                // and move on to the next suffix when it is a name clash.
                if remote_exists(session, &path).await.unwrap_or(false) {
                    continue;
                }
                return Err(FsError::from(SftpError::Status(status)));
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                // Missing parent; report as-is.
                return Err(FsError::from(SftpError::Status(status)));
            }
            Err(error) => return Err(FsError::from(error)),
        }
    }
    Err(FsError::new(FsErrorKind::AlreadyExists))
}

async fn rename(session: &FsSession, from: &str, to: &str) -> Result<(), FsError> {
    if from == "/" || to == "/" {
        return Err(FsError::new(FsErrorKind::InvalidPath));
    }
    let target_name = to.rsplit('/').next().unwrap_or("");
    validate_entry_name(target_name)?;
    if from == to {
        return Ok(());
    }
    if !remote_exists(session, from).await? {
        return Err(FsError::new(FsErrorKind::NotFound));
    }
    if remote_exists(session, to).await? {
        return Err(FsError::new(FsErrorKind::AlreadyExists));
    }
    match session.sftp.rename(from, to).await {
        Ok(()) => Ok(()),
        Err(error) => Err(FsError::from(error)),
    }
}

/// Deletes a file, symlink or directory tree without following symlinks.
async fn delete_item(session: &FsSession, root: &str) -> Result<(), FsError> {
    if root == "/" {
        return Err(FsError::new(FsErrorKind::InvalidPath));
    }
    let mut stack: Vec<(String, bool)> = vec![(root.to_string(), false)];
    while let Some((path, children_pushed)) = stack.pop() {
        let metadata = session
            .sftp
            .symlink_metadata(&path)
            .await
            .map_err(FsError::from)?;
        if metadata.is_dir() && !children_pushed {
            stack.push((path.clone(), true));
            let read_dir = session.sftp.read_dir(&path).await.map_err(FsError::from)?;
            for entry in read_dir {
                let name = entry.file_name();
                stack.push((join_remote(&path, &name), false));
            }
        } else if metadata.is_dir() {
            session
                .sftp
                .remove_dir(&path)
                .await
                .map_err(FsError::from)?;
        } else {
            session
                .sftp
                .remove_file(&path)
                .await
                .map_err(FsError::from)?;
        }
    }
    Ok(())
}
