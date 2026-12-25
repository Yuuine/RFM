//! File-transfer pipeline on a dedicated `RawSftpSession` SFTP channel.
//!
//! Uploads use an ordered `write_nowait` window; downloads use concurrent read
//! requests with contiguous-prefix reordering. Both write a same-directory
//! `<name>.rfmpart` temp file, resume from its size, and rename it to the final
//! target when complete. Local/remote metadata checks drive conflict detection
//! and source-change validation.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::future::Future;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::rawsession::RawSftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::sftp::{file_name_remote, join_remote, normalize_remote, parent_remote};
use crate::transfer::error::{TransferError, TransferErrorKind, TransferStage};
use crate::transfer::model::{
    ConflictPrompt, TransferDirection, auto_rename_candidate, join_local,
};

/// 128 KiB chunks (OpenSSH accepts up to 256 KiB; 128 KiB keeps in-flight
/// bytes conservative and cancellation quick).
const CHUNK: usize = 128 * 1024;
/// At most this many bytes (or chunks) in flight for uploads.
const MAX_INFLIGHT_BYTES: usize = 1024 * 1024;
const MAX_UPLOAD_CHUNKS: usize = 8;
/// Concurrent read requests for downloads.
const MAX_DOWNLOAD_READS: usize = 8;
/// Close-handle budget on cancellation.
const CANCEL_CLOSE_BUDGET: Duration = Duration::from_millis(250);
/// Concurrent directory listings while scanning a remote folder for download.
const MAX_SCAN_CONCURRENCY: usize = 8;

type ReadChunkResult = (u64, u64, usize, Result<Vec<u8>, SftpError>);

/// Cooperative cancellation token (watch channel so a late cancel is never missed).
#[derive(Clone)]
pub struct CancelToken {
    tx: Arc<watch::Sender<bool>>,
}

impl CancelToken {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        Self { tx: Arc::new(tx) }
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.tx.subscribe()
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

/// Runs `future` unless cancellation fires first.
pub async fn select_cancel<T, F: Future<Output = T>>(
    cancel: &CancelToken,
    future: F,
) -> Result<T, ()> {
    let mut rx = cancel.subscribe();
    if *rx.borrow() {
        return Err(());
    }
    tokio::select! {
        biased;
        _ = wait_cancelled(&mut rx) => Err(()),
        value = future => Ok(value),
    }
}

/// Metadata returned by preflight checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetaInfo {
    pub size: u64,
    pub mtime: Option<u64>,
    pub is_dir: bool,
}

impl MetaInfo {
    fn from_remote(attrs: &FileAttributes) -> Self {
        Self {
            size: attrs.len(),
            mtime: attrs.mtime.map(u64::from),
            is_dir: attrs.is_dir(),
        }
    }

    fn from_local(meta: &fs::Metadata) -> Self {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        Self {
            size: meta.len(),
            mtime,
            is_dir: meta.is_dir(),
        }
    }
}

/// One file scanned from a root folder (or the root file itself).
#[derive(Clone, Debug)]
pub struct ScannedFile {
    /// Display name relative to the root folder (empty for a single file root).
    pub rel_name: String,
    /// Upload: local source path.
    pub local_source: Option<PathBuf>,
    /// Download: remote source path.
    pub remote_source: Option<String>,
    /// Upload: remote target path.
    pub remote_target: Option<String>,
    /// Download: local target path.
    pub local_target: Option<PathBuf>,
    pub size: u64,
    pub mtime: Option<u64>,
    pub target_label: String,
}

/// Result of preparing a root task.
#[derive(Clone, Debug)]
pub struct ScanResult {
    pub name: String,
    pub is_folder: bool,
    pub total_bytes: u64,
    pub files: Vec<ScannedFile>,
    pub skipped: u32,
}

/// Policy passed to a file execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Check target before transferring; if it exists return `Conflict`.
    Detect,
    Overwrite,
    Rename,
    Skip,
}

/// Conflict details returned to the scheduler.
#[derive(Clone, Debug)]
pub struct ConflictInfo {
    pub source_size: u64,
    pub source_mtime: Option<u64>,
    pub target_size: u64,
    pub target_mtime: Option<u64>,
    pub target_is_dir: bool,
}

impl ConflictInfo {
    pub fn warning_type_mismatch(&self) -> bool {
        self.target_is_dir
    }

    pub fn into_prompt(self, root_id: u64, item_id: u64, name: String) -> ConflictPrompt {
        ConflictPrompt {
            root_id,
            item_id,
            name,
            source_size: self.source_size,
            source_mtime: self.source_mtime,
            target_size: self.target_size,
            target_mtime: self.target_mtime,
            source_is_dir: false,
            target_is_dir: self.target_is_dir,
            warning_type_mismatch: self.target_is_dir,
        }
    }
}

/// Result of executing one file item.
#[derive(Clone, Debug)]
pub enum ExecOutcome {
    Done {
        transferred: u64,
        final_target_label: Option<String>,
        note: Option<String>,
        source_changed: bool,
    },
    Skipped,
    Conflict(ConflictInfo),
    Canceled,
    Failed(TransferError),
}

/// Progress messages sent from a pipeline task to the worker.
#[derive(Clone, Debug)]
pub enum PipelineMsg {
    Progress(u64),
    Resumed(u64),
}

/// Source metadata used for resume validation.
#[derive(Clone, Debug)]
pub struct ExecSpec {
    pub direction: TransferDirection,
    pub name: String,
    pub local_source: Option<PathBuf>,
    pub remote_source: Option<String>,
    pub remote_target: Option<String>,
    pub local_target: Option<PathBuf>,
    pub target_label: String,
    pub expected_size: u64,
    pub expected_mtime: Option<u64>,
    pub policy: ConflictPolicy,
}

fn parent_local(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

fn temp_local(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(".rfmpart");
    PathBuf::from(name)
}

fn temp_remote(target: &str) -> String {
    format!("{target}.rfmpart")
}

fn sftp_err(error: &SftpError, stage: TransferStage) -> TransferError {
    TransferError::from_sftp(error, stage)
}

fn is_no_such_file(error: &SftpError) -> bool {
    matches!(
        error,
        SftpError::Status(status) if status.status_code == StatusCode::NoSuchFile
    )
}

fn is_eof(error: &SftpError) -> bool {
    matches!(error, SftpError::Status(status) if status.status_code == StatusCode::Eof)
}

async fn remote_meta(sftp: &RawSftpSession, path: &str) -> Result<Option<MetaInfo>, TransferError> {
    match sftp.lstat(path).await {
        Ok(attrs) => Ok(Some(MetaInfo::from_remote(&attrs.attrs))),
        Err(error) if is_no_such_file(&error) => Ok(None),
        Err(error) => Err(sftp_err(&error, TransferStage::Prepare)),
    }
}

fn local_meta(path: &Path) -> Result<Option<MetaInfo>, TransferError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(MetaInfo::from_local(&meta))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(TransferError::from_local_io(&error, TransferStage::Prepare)),
    }
}

fn local_source_meta(path: &Path) -> Result<MetaInfo, TransferError> {
    match fs::metadata(path) {
        Ok(meta) => Ok(MetaInfo::from_local(&meta)),
        Err(error) => Err(TransferError::from_local_io(&error, TransferStage::Prepare)),
    }
}

async fn remote_source_meta(sftp: &RawSftpSession, path: &str) -> Result<MetaInfo, TransferError> {
    match sftp.stat(path).await {
        Ok(attrs) => Ok(MetaInfo::from_remote(&attrs.attrs)),
        Err(error) => Err(sftp_err(&error, TransferStage::Prepare)),
    }
}

async fn ensure_remote_dir(sftp: &RawSftpSession, path: &str) -> Result<(), TransferError> {
    let path = normalize_remote(path);
    if path == "/" {
        return Ok(());
    }
    let mut current = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        current.push('/');
        current.push_str(part);
        match sftp.mkdir(&current, FileAttributes::default()).await {
            Ok(_) => {}
            Err(error) => {
                // Already exists (servers often answer FAILURE/NoSuchFile status codes).
                if matches!(
                    &error,
                    SftpError::Status(status)
                        if matches!(
                            status.status_code,
                            StatusCode::Failure
                        )
                ) && sftp
                    .stat(&current)
                    .await
                    .map(|attrs| attrs.attrs.is_dir())
                    .unwrap_or(false)
                {
                    continue;
                }
                return Err(sftp_err(&error, TransferStage::Prepare));
            }
        }
    }
    Ok(())
}

async fn remove_remote_tree(sftp: &RawSftpSession, path: &str) -> Result<(), TransferError> {
    let meta = remote_meta(sftp, path).await?;
    let Some(meta) = meta else {
        return Ok(());
    };
    if !meta.is_dir {
        return match sftp.remove(path).await {
            Ok(_) => Ok(()),
            Err(error) if is_no_such_file(&error) => Ok(()),
            Err(error) => Err(sftp_err(&error, TransferStage::RemoveTemp)),
        };
    }
    let dir = match sftp.opendir(path).await {
        Ok(handle) => handle.handle,
        Err(error) if is_no_such_file(&error) => return Ok(()),
        Err(error) => return Err(sftp_err(&error, TransferStage::RemoveTemp)),
    };
    let mut names = Vec::new();
    loop {
        match sftp.readdir(&dir).await {
            Ok(name) => {
                for file in name.files {
                    let fname = file.filename.as_str().to_string();
                    if fname != "." && fname != ".." {
                        names.push(fname);
                    }
                }
            }
            Err(error) if is_eof(&error) => break,
            Err(error) => {
                let _ = sftp.close(&dir).await;
                return Err(sftp_err(&error, TransferStage::RemoveTemp));
            }
        }
    }
    let _ = sftp.close(&dir).await;
    for fname in names {
        let child = join_remote(path, &fname);
        Box::pin(remove_remote_tree(sftp, &child)).await?;
    }
    match sftp.rmdir(path).await {
        Ok(_) => Ok(()),
        Err(error) if is_no_such_file(&error) => Ok(()),
        Err(error) => Err(sftp_err(&error, TransferStage::RemoveTemp)),
    }
}

fn remove_local_temp(path: &Path) -> Result<(), TransferError> {
    match fs::remove_file(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(TransferError::from_local_io(
            &error,
            TransferStage::RemoveTemp,
        )),
    }
}

/// Recursively scans a local folder for upload and creates remote directories.
pub async fn scan_upload(
    sftp: &Arc<RawSftpSession>,
    root: &Path,
    target_dir: &str,
) -> Result<ScanResult, TransferError> {
    scan_upload_with_progress(sftp, root, target_dir, |_, _| {}).await
}

/// Like [`scan_upload`], reporting discovered file count and bytes while
/// scanning so the UI can show preparation progress.
pub async fn scan_upload_with_progress<F>(
    sftp: &Arc<RawSftpSession>,
    root: &Path,
    target_dir: &str,
    mut on_progress: F,
) -> Result<ScanResult, TransferError>
where
    F: FnMut(usize, u64) + Send,
{
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "upload".to_string());
    let meta = local_source_meta(root)?;
    let target_dir = normalize_remote(target_dir);
    if !meta.is_dir {
        ensure_remote_dir(sftp, &target_dir).await?;
        let target = join_remote(&target_dir, &name);
        return Ok(ScanResult {
            name: name.clone(),
            is_folder: false,
            total_bytes: meta.size,
            files: vec![ScannedFile {
                rel_name: String::new(),
                local_source: Some(root.to_path_buf()),
                remote_source: None,
                remote_target: Some(target.clone()),
                local_target: None,
                size: meta.size,
                mtime: meta.mtime,
                target_label: target_dir,
            }],
            skipped: 0,
        });
    }

    let remote_base = join_remote(&target_dir, &name);
    ensure_remote_dir(sftp, &remote_base).await?;
    on_progress(0, 0);
    let mut files = Vec::new();
    let mut skipped = 0u32;
    let mut discovered_items = 0usize;
    let mut discovered_bytes = 0u64;
    let mut stack: Vec<(PathBuf, String, bool)> = vec![(root.to_path_buf(), String::new(), true)];
    while let Some((local_dir, rel_dir, is_root)) = stack.pop() {
        let mut entries: Vec<_> = match fs::read_dir(&local_dir) {
            Ok(read) => read.filter_map(Result::ok).collect(),
            Err(error) => {
                return Err(TransferError::from_local_io(&error, TransferStage::Prepare));
            }
        };
        entries.sort_by_key(|e| e.file_name());
        let mut subdirs = Vec::new();
        for entry in entries {
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            let entry_path = entry.path();
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(error) => {
                    return Err(TransferError::from_local_io(&error, TransferStage::Prepare));
                }
            };
            if file_type.is_symlink() {
                skipped += 1;
                continue;
            }
            let rel = if rel_dir.is_empty() {
                entry_name.clone()
            } else {
                format!("{rel_dir}/{entry_name}")
            };
            if file_type.is_dir() {
                let remote_dir = join_remote(&remote_base, &rel);
                ensure_remote_dir(sftp, &remote_dir).await?;
                subdirs.push((entry_path, rel));
            } else if file_type.is_file() {
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(error) => {
                        return Err(TransferError::from_local_io(&error, TransferStage::Prepare));
                    }
                };
                let remote_target = join_remote(&remote_base, &rel);
                let target_label = parent_remote(&remote_target).unwrap_or_else(|| "/".to_string());
                let size = meta.len();
                discovered_items += 1;
                discovered_bytes = discovered_bytes.saturating_add(size);
                files.push(ScannedFile {
                    rel_name: rel,
                    local_source: Some(entry_path),
                    remote_source: None,
                    remote_target: Some(remote_target),
                    local_target: None,
                    size,
                    mtime: MetaInfo::from_local(&meta).mtime,
                    target_label,
                });
            } else {
                skipped += 1;
            }
        }
        // Keep deterministic depth-first order: push in reverse so the
        // sorted first entry is processed first.
        for item in subdirs.into_iter().rev() {
            stack.push((item.0, item.1, false));
        }
        let _ = is_root;
        on_progress(discovered_items, discovered_bytes);
    }
    let total_bytes = files.iter().map(|f| f.size).sum();
    Ok(ScanResult {
        name,
        is_folder: true,
        total_bytes,
        files,
        skipped,
    })
}

async fn read_remote_dir(
    sftp: &RawSftpSession,
    path: &str,
) -> Result<Vec<(String, FileAttributes)>, TransferError> {
    let dir = match sftp.opendir(path).await {
        Ok(handle) => handle.handle,
        Err(error) => return Err(sftp_err(&error, TransferStage::Prepare)),
    };
    let mut out = Vec::new();
    loop {
        match sftp.readdir(&dir).await {
            Ok(name) => {
                let mut got_entry = false;
                for file in name.files {
                    let fname = file.filename.as_str().to_string();
                    if fname != "." && fname != ".." {
                        out.push((fname, file.attrs));
                        got_entry = true;
                    }
                }
                if !got_entry {
                    // Defensive: some servers signal the end of a directory
                    // with an empty (or dot-only) Name packet instead of
                    // SSH_FX_EOF; stop instead of looping forever.
                    break;
                }
            }
            Err(error) if is_eof(&error) => break,
            Err(error) => {
                let _ = sftp.close(&dir).await;
                return Err(sftp_err(&error, TransferStage::Prepare));
            }
        }
    }
    let _ = sftp.close(&dir).await;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn local_dir_all(path: &Path) -> Result<(), TransferError> {
    fs::create_dir_all(path).map_err(|e| TransferError::from_local_io(&e, TransferStage::Prepare))
}

/// Recursively scans a remote folder (or file) for download and creates local directories.
pub async fn scan_download(
    sftp: &Arc<RawSftpSession>,
    remote_root: &str,
    local_target_dir: &Path,
) -> Result<ScanResult, TransferError> {
    scan_download_with_progress(sftp, remote_root, local_target_dir, |_, _| {}).await
}

/// Like [`scan_download`], reporting discovered file count and bytes while
/// scanning. Remote directories are listed concurrently (bounded) so folders
/// with many subdirectories do not stall on one round trip per directory.
pub async fn scan_download_with_progress<F>(
    sftp: &Arc<RawSftpSession>,
    remote_root: &str,
    local_target_dir: &Path,
    mut on_progress: F,
) -> Result<ScanResult, TransferError>
where
    F: FnMut(usize, u64) + Send,
{
    let remote_root = normalize_remote(remote_root);
    let name = file_name_remote(&remote_root);
    let attrs = remote_source_meta(sftp, &remote_root).await?;
    if !attrs.is_dir {
        let target = local_target_dir.join(&name);
        return Ok(ScanResult {
            name: name.clone(),
            is_folder: false,
            total_bytes: attrs.size,
            files: vec![ScannedFile {
                rel_name: String::new(),
                local_source: None,
                remote_source: Some(remote_root),
                remote_target: None,
                local_target: Some(target),
                size: attrs.size,
                mtime: attrs.mtime,
                target_label: local_target_dir.display().to_string(),
            }],
            skipped: 0,
        });
    }

    let local_base = local_target_dir.join(&name);
    local_dir_all(&local_base)?;
    on_progress(0, 0);
    let mut files = Vec::new();
    let mut skipped = 0u32;
    let mut discovered_items = 0usize;
    let mut discovered_bytes = 0u64;
    let mut pending_dirs: Vec<(String, String)> = vec![(remote_root, String::new())];
    let mut tasks = JoinSet::new();
    let mut in_flight = 0usize;
    loop {
        while in_flight < MAX_SCAN_CONCURRENCY {
            let Some((remote_dir, rel_dir)) = pending_dirs.pop() else {
                break;
            };
            let sftp = sftp.clone();
            in_flight += 1;
            tasks.spawn(async move {
                let entries = read_remote_dir(&sftp, &remote_dir).await;
                (rel_dir, remote_dir, entries)
            });
        }
        let Some(joined) = tasks.join_next().await else {
            break;
        };
        in_flight -= 1;
        let (rel_dir, remote_dir, entries) = match joined {
            Ok((rel_dir, remote_dir, Ok(entries))) => (rel_dir, remote_dir, entries),
            Ok((_, _, Err(error))) => {
                tasks.abort_all();
                return Err(error);
            }
            Err(_) => {
                tasks.abort_all();
                return Err(TransferError::with_detail(
                    TransferErrorKind::Other,
                    TransferStage::Prepare,
                    "directory scan task failed",
                ));
            }
        };
        for (fname, attrs) in entries {
            let rel = if rel_dir.is_empty() {
                fname.clone()
            } else {
                format!("{rel_dir}/{fname}")
            };
            if attrs.is_symlink() {
                skipped += 1;
                continue;
            }
            if attrs.is_dir() {
                let child_remote = join_remote(&remote_dir, &fname);
                let child_local = join_local(&local_base, &rel);
                local_dir_all(&child_local)?;
                pending_dirs.push((child_remote, rel));
            } else if attrs.is_regular() {
                let child_remote = join_remote(&remote_dir, &fname);
                let child_local = join_local(&local_base, &rel);
                let target_label = parent_local(&child_local).display().to_string();
                let size = attrs.size.unwrap_or(0);
                discovered_items += 1;
                discovered_bytes = discovered_bytes.saturating_add(size);
                files.push(ScannedFile {
                    rel_name: rel,
                    local_source: None,
                    remote_source: Some(child_remote),
                    remote_target: None,
                    local_target: Some(child_local),
                    size,
                    mtime: attrs.mtime.map(u64::from),
                    target_label,
                });
            } else {
                skipped += 1;
            }
        }
        on_progress(discovered_items, discovered_bytes);
    }
    files.sort_by(|a, b| a.rel_name.cmp(&b.rel_name));
    let total_bytes = files.iter().map(|f| f.size).sum();
    Ok(ScanResult {
        name,
        is_folder: true,
        total_bytes,
        files,
        skipped,
    })
}

/// Removes a task's temp file (best effort, logs safe detail in the error).
pub async fn cleanup_temp(
    sftp: Option<&Arc<RawSftpSession>>,
    spec: &ExecSpec,
) -> Result<(), TransferError> {
    match spec.direction {
        TransferDirection::Upload => {
            if let (Some(sftp), Some(target)) = (sftp, spec.remote_target.as_deref()) {
                let temp = temp_remote(target);
                match sftp.remove(&temp).await {
                    Ok(_) => Ok(()),
                    Err(error) if is_no_such_file(&error) => Ok(()),
                    Err(error) => Err(sftp_err(&error, TransferStage::RemoveTemp)),
                }
            } else {
                Ok(())
            }
        }
        TransferDirection::Download => {
            if let Some(target) = spec.local_target.as_deref() {
                remove_local_temp(&temp_local(target))
            } else {
                Ok(())
            }
        }
    }
}

async fn choose_renamed_target(
    sftp: &Arc<RawSftpSession>,
    spec: &ExecSpec,
) -> Result<(Option<String>, Option<PathBuf>, String), TransferError> {
    let base_name = match spec.direction {
        TransferDirection::Upload => spec
            .remote_target
            .as_deref()
            .map(file_name_remote)
            .unwrap_or_else(|| spec.name.clone()),
        TransferDirection::Download => spec
            .local_target
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| spec.name.clone()),
    };
    for index in 1..=9999u32 {
        let candidate = auto_rename_candidate(&base_name, index);
        match spec.direction {
            TransferDirection::Upload => {
                let parent = spec
                    .remote_target
                    .as_deref()
                    .and_then(parent_remote)
                    .unwrap_or_else(|| "/".to_string());
                let target = join_remote(&parent, &candidate);
                if remote_meta(sftp, &target).await?.is_none() {
                    let label = parent;
                    return Ok((Some(target), None, label));
                }
            }
            TransferDirection::Download => {
                let parent = spec
                    .local_target
                    .as_ref()
                    .map(|p| parent_local(p))
                    .unwrap_or_default();
                let target = parent.join(&candidate);
                if local_meta(&target)?.is_none() {
                    let label = parent.display().to_string();
                    return Ok((None, Some(target), label));
                }
            }
        }
    }
    Err(TransferError::new(
        TransferErrorKind::AlreadyExists,
        TransferStage::Prepare,
    ))
}

/// Executes one file item (preflight, conflict check, resume, transfer, rename).
pub async fn execute_file(
    sftp: Arc<RawSftpSession>,
    spec: ExecSpec,
    cancel: CancelToken,
    progress: mpsc::UnboundedSender<PipelineMsg>,
) -> ExecOutcome {
    let mut final_target_label = spec.target_label.clone();
    let mut final_remote = spec.remote_target.clone();
    let mut final_local = spec.local_target.clone();
    let mut note: Option<String> = None;

    // 1. Target conflict / rename policy.
    let target_meta = match spec.direction {
        TransferDirection::Upload => match spec.remote_target.as_deref() {
            Some(path) => match remote_meta(&sftp, path).await {
                Ok(meta) => meta,
                Err(error) => return ExecOutcome::Failed(error),
            },
            None => None,
        },
        TransferDirection::Download => match spec.local_target.as_deref() {
            Some(path) => match local_meta(path) {
                Ok(meta) => meta,
                Err(error) => return ExecOutcome::Failed(error),
            },
            None => None,
        },
    };
    if let Some(meta) = target_meta {
        match spec.policy {
            ConflictPolicy::Detect => {
                return ExecOutcome::Conflict(ConflictInfo {
                    source_size: spec.expected_size,
                    source_mtime: spec.expected_mtime,
                    target_size: meta.size,
                    target_mtime: meta.mtime,
                    target_is_dir: meta.is_dir,
                });
            }
            ConflictPolicy::Skip => return ExecOutcome::Skipped,
            ConflictPolicy::Overwrite => {}
            ConflictPolicy::Rename => match choose_renamed_target(&sftp, &spec).await {
                Ok((remote, local, label)) => {
                    final_remote = remote;
                    final_local = local;
                    final_target_label = label;
                }
                Err(error) => return ExecOutcome::Failed(error),
            },
        }
    }

    // 2. Source snapshot / resume validation.
    let mut changed_spec = spec.clone();
    changed_spec.remote_target = final_remote.clone();
    changed_spec.local_target = final_local.clone();
    let current_meta = match spec.direction {
        TransferDirection::Upload => match spec.local_source.as_deref() {
            Some(path) => local_source_meta(path),
            None => Err(TransferError::not_connected(TransferStage::Prepare)),
        },
        TransferDirection::Download => match spec.remote_source.as_deref() {
            Some(path) => remote_source_meta(&sftp, path).await,
            None => Err(TransferError::not_connected(TransferStage::Prepare)),
        },
    };
    let current_meta = match current_meta {
        Ok(meta) => meta,
        Err(error) => return ExecOutcome::Failed(error),
    };
    let mut offset = 0u64;
    let temp_size = match spec.direction {
        TransferDirection::Upload => {
            let path = final_remote.as_deref().unwrap_or_default();
            match remote_meta(&sftp, &temp_remote(path)).await {
                Ok(meta) => meta.map(|m| m.size),
                Err(error) => return ExecOutcome::Failed(error),
            }
        }
        TransferDirection::Download => {
            let path = final_local.clone().unwrap_or_default();
            match local_meta(&temp_local(&path)) {
                Ok(meta) => meta.map(|m| m.size),
                Err(error) => return ExecOutcome::Failed(error),
            }
        }
    };
    let source_changed = current_meta.size != spec.expected_size
        || match (spec.expected_mtime, current_meta.mtime) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
    if source_changed {
        let _ = cleanup_temp(Some(&sftp), &changed_spec).await;
        note = Some("源文件已变化，已重新传输".to_string());
    } else if let Some(temp_size) = temp_size {
        if temp_size > current_meta.size {
            let _ = cleanup_temp(Some(&sftp), &changed_spec).await;
        } else {
            offset = temp_size;
        }
    }
    let total_size = current_meta.size;
    if offset > 0 {
        let _ = progress.send(PipelineMsg::Resumed(offset));
    }

    // 3. Transfer (empty files still create an empty temp file).
    if total_size > 0 && offset < total_size {
        match spec.direction {
            TransferDirection::Upload => {
                let source = match spec.local_source.clone() {
                    Some(path) => path,
                    None => {
                        return ExecOutcome::Failed(TransferError::not_connected(
                            TransferStage::Prepare,
                        ));
                    }
                };
                let target = match final_remote.clone() {
                    Some(path) => path,
                    None => {
                        return ExecOutcome::Failed(TransferError::not_connected(
                            TransferStage::Prepare,
                        ));
                    }
                };
                match upload_file(
                    &sftp, &source, &target, total_size, offset, &cancel, &progress,
                )
                .await
                {
                    UploadResult::Done => {}
                    UploadResult::Canceled => return ExecOutcome::Canceled,
                    UploadResult::Failed(error) => return ExecOutcome::Failed(error),
                }
            }
            TransferDirection::Download => {
                let source = match spec.remote_source.clone() {
                    Some(path) => path,
                    None => {
                        return ExecOutcome::Failed(TransferError::not_connected(
                            TransferStage::Prepare,
                        ));
                    }
                };
                let target = match final_local.clone() {
                    Some(path) => path,
                    None => {
                        return ExecOutcome::Failed(TransferError::not_connected(
                            TransferStage::Prepare,
                        ));
                    }
                };
                match download_file(
                    &sftp, &source, &target, total_size, offset, &cancel, &progress,
                )
                .await
                {
                    UploadResult::Done => {}
                    UploadResult::Canceled => return ExecOutcome::Canceled,
                    UploadResult::Failed(error) => return ExecOutcome::Failed(error),
                }
            }
        }
    } else if total_size == 0 {
        // Create an empty temp file so rename semantics stay uniform.
        match spec.direction {
            TransferDirection::Upload => {
                if let Some(target) = final_remote.clone() {
                    let temp = temp_remote(&target);
                    match sftp
                        .open(
                            &temp,
                            OpenFlags::WRITE | OpenFlags::CREATE,
                            FileAttributes::default(),
                        )
                        .await
                    {
                        Ok(handle) => {
                            let _ = sftp.close(&handle.handle).await;
                        }
                        Err(error) => {
                            return ExecOutcome::Failed(sftp_err(&error, TransferStage::Open));
                        }
                    }
                }
            }
            TransferDirection::Download => {
                if let Some(target) = final_local.clone() {
                    let temp = temp_local(&target);
                    if let Err(error) = OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(false)
                        .open(&temp)
                    {
                        return ExecOutcome::Failed(TransferError::from_local_io(
                            &error,
                            TransferStage::Open,
                        ));
                    }
                }
            }
        }
    }

    if cancel.is_cancelled() {
        return ExecOutcome::Canceled;
    }

    // 4. Finalize: rename temp file to the final target.
    match spec.direction {
        TransferDirection::Upload => {
            let Some(target) = final_remote.clone() else {
                return ExecOutcome::Failed(TransferError::not_connected(TransferStage::Rename));
            };
            let temp = temp_remote(&target);
            if let Err(error) = rename_remote_final(&sftp, &temp, &target).await {
                return ExecOutcome::Failed(error);
            }
        }
        TransferDirection::Download => {
            let Some(target) = final_local.clone() else {
                return ExecOutcome::Failed(TransferError::not_connected(TransferStage::Rename));
            };
            let temp = temp_local(&target);
            if let Err(error) = rename_local_final(&temp, &target) {
                return ExecOutcome::Failed(error);
            }
        }
    }
    ExecOutcome::Done {
        transferred: total_size,
        final_target_label: Some(final_target_label),
        note,
        source_changed,
    }
}

async fn rename_remote_final(
    sftp: &RawSftpSession,
    temp: &str,
    target: &str,
) -> Result<(), TransferError> {
    if let Ok(meta) = sftp.lstat(target).await {
        let is_dir = meta.attrs.is_dir();
        // Try an atomic POSIX rename first when replacing an existing file.
        match sftp.posix_rename(temp, target).await {
            Ok(_) => return Ok(()),
            Err(_) => {
                if is_dir {
                    remove_remote_tree(sftp, target).await?;
                } else {
                    if let Err(error) = sftp.remove(target).await
                        && !is_no_such_file(&error)
                    {
                        return Err(sftp_err(&error, TransferStage::Rename));
                    }
                }
            }
        }
    }
    match sftp.rename(temp, target).await {
        Ok(_) => Ok(()),
        Err(error) => Err(sftp_err(&error, TransferStage::Rename)),
    }
}

fn rename_local_final(temp: &Path, target: &Path) -> Result<(), TransferError> {
    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.is_dir() {
            if let Err(error) = fs::remove_dir_all(target) {
                return Err(TransferError::from_local_io(&error, TransferStage::Rename));
            }
        } else if let Err(error) = fs::remove_file(target)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(TransferError::from_local_io(&error, TransferStage::Rename));
        }
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| TransferError::from_local_io(&e, TransferStage::Rename))?;
    }
    fs::rename(temp, target).map_err(|e| TransferError::from_local_io(&e, TransferStage::Rename))
}

enum UploadResult {
    Done,
    Canceled,
    Failed(TransferError),
}

async fn upload_file(
    sftp: &Arc<RawSftpSession>,
    source: &Path,
    target: &str,
    total_size: u64,
    offset: u64,
    cancel: &CancelToken,
    progress: &mpsc::UnboundedSender<PipelineMsg>,
) -> UploadResult {
    let temp = temp_remote(target);
    let mut file = match File::open(source) {
        Ok(f) => f,
        Err(error) => {
            return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Open));
        }
    };
    if offset > 0
        && let Err(error) = file.seek(SeekFrom::Start(offset))
    {
        return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Open));
    }
    let handle = match sftp
        .open(
            &temp,
            OpenFlags::WRITE | OpenFlags::CREATE,
            FileAttributes::default(),
        )
        .await
    {
        Ok(handle) => handle.handle,
        Err(error) => return UploadResult::Failed(sftp_err(&error, TransferStage::Open)),
    };
    let mut pending: VecDeque<(usize, russh_sftp::client::rawsession::PendingWrite)> =
        VecDeque::new();
    let mut inflight_bytes = 0usize;
    let mut position = offset;
    let mut transferred = offset;
    if transferred > 0 {
        let _ = progress.send(PipelineMsg::Progress(transferred));
    }
    let mut canceled = false;
    while position < total_size {
        if cancel.is_cancelled() {
            canceled = true;
            break;
        }
        let remaining = (total_size - position) as usize;
        let len = remaining.min(CHUNK);
        let mut buf = vec![0u8; len];
        if let Err(error) = file.read_exact(&mut buf) {
            let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
            return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Read));
        }
        let write = match sftp.write_nowait(&handle, position, &buf) {
            Ok(write) => write,
            Err(error) => {
                let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
                return UploadResult::Failed(sftp_err(&error, TransferStage::Write));
            }
        };
        pending.push_back((len, write));
        inflight_bytes += len;
        position += len as u64;
        while inflight_bytes > MAX_INFLIGHT_BYTES || pending.len() >= MAX_UPLOAD_CHUNKS {
            match drain_one(pending.pop_front().unwrap(), cancel).await {
                Drain::Done(bytes) => {
                    inflight_bytes = inflight_bytes.saturating_sub(bytes);
                    transferred += bytes as u64;
                    let _ = progress.send(PipelineMsg::Progress(transferred));
                }
                Drain::Canceled => {
                    canceled = true;
                    break;
                }
                Drain::Failed(error) => {
                    let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
                    return UploadResult::Failed(error);
                }
            }
        }
        if canceled {
            break;
        }
    }
    if !canceled {
        while let Some(item) = pending.pop_front() {
            match drain_one(item, cancel).await {
                Drain::Done(bytes) => {
                    inflight_bytes = inflight_bytes.saturating_sub(bytes);
                    transferred += bytes as u64;
                    let _ = progress.send(PipelineMsg::Progress(transferred));
                }
                Drain::Canceled => {
                    canceled = true;
                    break;
                }
                Drain::Failed(error) => {
                    let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
                    return UploadResult::Failed(error);
                }
            }
        }
    }
    drop(file);
    let close = if canceled {
        tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle))
            .await
            .ok()
    } else {
        Some(sftp.close(&handle).await)
    };
    if canceled {
        return UploadResult::Canceled;
    }
    if let Some(Err(error)) = close {
        return UploadResult::Failed(sftp_err(&error, TransferStage::Close));
    }
    UploadResult::Done
}

enum Drain {
    Done(usize),
    Canceled,
    Failed(TransferError),
}

async fn drain_one(
    item: (usize, russh_sftp::client::rawsession::PendingWrite),
    cancel: &CancelToken,
) -> Drain {
    let (bytes, future) = item;
    match select_cancel(cancel, future).await {
        Err(()) => Drain::Canceled,
        Ok(Err(error)) => Drain::Failed(sftp_err(&error, TransferStage::Write)),
        Ok(Ok(_)) => Drain::Done(bytes),
    }
}

async fn download_file(
    sftp: &Arc<RawSftpSession>,
    source: &str,
    target: &Path,
    total_size: u64,
    offset: u64,
    cancel: &CancelToken,
    progress: &mpsc::UnboundedSender<PipelineMsg>,
) -> UploadResult {
    let temp = temp_local(target);
    if let Some(parent) = temp.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Open));
    }
    let mut file = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&temp)
    {
        Ok(f) => f,
        Err(error) => {
            return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Open));
        }
    };
    let handle = match sftp
        .open(source, OpenFlags::READ, FileAttributes::default())
        .await
    {
        Ok(handle) => handle.handle,
        Err(error) => return UploadResult::Failed(sftp_err(&error, TransferStage::Open)),
    };
    if offset > 0 {
        if let Err(error) = file.seek(SeekFrom::Start(offset)) {
            let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
            return UploadResult::Failed(TransferError::from_local_io(&error, TransferStage::Open));
        }
        let _ = progress.send(PipelineMsg::Progress(offset));
    }

    let (result_tx, mut result_rx) = mpsc::unbounded_channel::<ReadChunkResult>();
    let mut tasks: JoinSet<()> = JoinSet::new();
    let mut next_index = 0u64;
    let mut next_offset = offset;
    let mut inflight = 0usize;
    let mut write_index = 0u64;
    let mut buffer: BTreeMap<u64, (u64, Vec<u8>)> = BTreeMap::new();
    let mut transferred = offset;
    let mut canceled = false;

    let spawn_read = |session: Arc<RawSftpSession>,
                      file_handle: russh_sftp::protocol::SftpHandle,
                      index: u64,
                      offset: u64,
                      len: usize,
                      tasks: &mut JoinSet<()>,
                      tx: &mpsc::UnboundedSender<ReadChunkResult>| {
        let tx = tx.clone();
        tasks.spawn(async move {
            let result = session
                .read(&file_handle, offset, len as u32)
                .await
                .map(|data| data.data);
            let _ = tx.send((index, offset, len, result));
        });
    };

    while next_offset < total_size && inflight < MAX_DOWNLOAD_READS {
        if cancel.is_cancelled() {
            canceled = true;
            break;
        }
        let len = ((total_size - next_offset) as usize).min(CHUNK);
        spawn_read(
            sftp.clone(),
            handle.clone(),
            next_index,
            next_offset,
            len,
            &mut tasks,
            &result_tx,
        );
        next_offset += len as u64;
        next_index += 1;
        inflight += 1;
    }

    while inflight > 0 {
        let received = match select_cancel(cancel, result_rx.recv()).await {
            Err(()) => {
                canceled = true;
                break;
            }
            Ok(None) => break,
            Ok(Some(msg)) => msg,
        };
        inflight -= 1;
        let (index, chunk_offset, _len, result) = received;
        match result {
            Ok(data) => {
                buffer.insert(index, (chunk_offset, data));
            }
            Err(error) => {
                let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
                tasks.abort_all();
                drop(file);
                return UploadResult::Failed(sftp_err(&error, TransferStage::Read));
            }
        }
        while let Some((chunk_offset, data)) = buffer.remove(&write_index) {
            if let Err(error) = file
                .seek(SeekFrom::Start(chunk_offset))
                .and_then(|_| file.write_all(&data))
            {
                let _ = tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle)).await;
                tasks.abort_all();
                drop(file);
                return UploadResult::Failed(TransferError::from_local_io(
                    &error,
                    TransferStage::Write,
                ));
            }
            transferred += data.len() as u64;
            let _ = progress.send(PipelineMsg::Progress(transferred));
            write_index += 1;
            if next_offset < total_size && inflight < MAX_DOWNLOAD_READS && !cancel.is_cancelled() {
                let len = ((total_size - next_offset) as usize).min(CHUNK);
                spawn_read(
                    sftp.clone(),
                    handle.clone(),
                    next_index,
                    next_offset,
                    len,
                    &mut tasks,
                    &result_tx,
                );
                next_offset += len as u64;
                next_index += 1;
                inflight += 1;
            }
        }
    }

    drop(file);
    let close = if canceled {
        tasks.abort_all();
        tokio::time::timeout(CANCEL_CLOSE_BUDGET, sftp.close(&handle))
            .await
            .ok()
    } else {
        Some(sftp.close(&handle).await)
    };
    while tasks.join_next().await.is_some() {}
    if canceled {
        return UploadResult::Canceled;
    }
    if let Some(Err(error)) = close {
        return UploadResult::Failed(sftp_err(&error, TransferStage::Close));
    }
    UploadResult::Done
}
