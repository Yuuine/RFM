//! Command/event service for remote directory listing and file operations.
//!
//! Runs on the shared `rfm-ssh` runtime (one background thread, never the UI
//! thread). The UI attaches the live SFTP session after `Connected`, issues
//! commands with caller-chosen `request_id`s and drains events on its timer.

use std::fmt;
use std::sync::Arc;

use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::sync::mpsc;

use crate::config::ProfileId;
use crate::logging::{AppLog, LogLevel, raw_event};
use crate::sftp::entry::{EntryKind, FsEntry};
use crate::sftp::error::{FsError, FsErrorKind};
use crate::sftp::path::{join_remote, normalize_remote, resolve_link_target, validate_entry_name};
use crate::ssh::{ActiveSftp, runtime_handle};

/// Caller-chosen request identifier echoed on the completion event.
pub type RequestId = u64;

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

    /// Creates the service on an explicit runtime (tests).
    pub(crate) fn with_runtime_handle(handle: tokio::runtime::Handle, log: Option<AppLog>) -> Self {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        handle.spawn(run_worker(command_rx, event_tx, log));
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

async fn run_worker(
    mut command_rx: mpsc::UnboundedReceiver<FsCommand>,
    event_tx: mpsc::UnboundedSender<FsEvent>,
    log: Option<AppLog>,
) {
    let mut session: Option<FsSession> = None;
    while let Some(command) = command_rx.recv().await {
        match command {
            FsCommand::Attach(attached) => session = Some(attached),
            FsCommand::Detach => session = None,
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
        FsCommand::Attach(_) | FsCommand::Detach => {}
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
