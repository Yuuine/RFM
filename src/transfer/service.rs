//! Per-tab transfer worker: FIFO serial file scheduling, conflict prompts,
//! transient retries, waiting-for-reconnect state, throttled snapshots and
//! raw transfer log events.
//!
//! One worker task runs on the shared `rfm-ssh` tokio runtime. The UI thread
//! only sends non-blocking commands and drains snapshot events from the 25 ms
//! poll timer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh_sftp::client::RawSftpSession;
use tokio::sync::{mpsc, oneshot};

use crate::config::ProfileId;
use crate::logging::{AppLog, LogLevel, raw_event};
use crate::sftp::{file_name_remote, normalize_remote};
use crate::ssh::{TransferChannelError, runtime_handle};
use crate::transfer::error::{ErrorCategory, TransferError, TransferStage};
use crate::transfer::model::{
    ConflictChoice, ConflictPrompt, TransferDirection, TransferItem, TransferSnapshot,
    TransferStatus, TransferTask, eta_secs,
};
use crate::transfer::pipeline::{
    CancelToken, ConflictPolicy, ExecOutcome, ExecSpec, PipelineMsg, ScanResult, ScannedFile,
    cleanup_temp, execute_file, scan_download_with_progress, scan_upload_with_progress,
};
use crate::transfer::speed::SpeedMeter;

const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(100);
const SPEED_SAMPLE_INTERVAL: Duration = Duration::from_millis(500);
const TICK_INTERVAL: Duration = Duration::from_millis(100);
const RETRY_DELAYS_MS: [u64; 2] = [1000, 3000];

/// Events emitted by a tab's transfer service for the UI poll loop.
#[derive(Clone, Debug)]
pub enum TransferEvent {
    /// Latest task list / conflict prompt / channel readiness.
    Snapshot(TransferSnapshot),
    /// An upload folder/file finished writing into this remote directory
    /// (the tab's remote view should refresh when it is showing that path).
    UploadCompleted { remote_dir: String },
}

enum TransferCommand {
    EnqueueUpload {
        paths: Vec<PathBuf>,
        remote_dir: String,
    },
    EnqueueDownload {
        paths: Vec<String>,
        local_dir: PathBuf,
    },
    SessionLost,
    SessionClosed,
    CancelRoot {
        root_id: u64,
    },
    CancelItem {
        root_id: u64,
        item_id: u64,
    },
    RetryRoot {
        root_id: u64,
    },
    RetryItem {
        root_id: u64,
        item_id: u64,
    },
    RemoveRoot {
        root_id: u64,
    },
    ClearFinished,
    ResolveConflict {
        root_id: u64,
        item_id: u64,
        choice: ConflictChoice,
        apply_to_all: bool,
    },
}

enum WorkerMsg {
    Command(TransferCommand),
    Pipeline {
        root_id: u64,
        item_id: u64,
        msg: PipelineMsg,
    },
    ItemFinished {
        root_id: u64,
        item_id: u64,
        outcome: ExecOutcome,
    },
    ScanProgress {
        root_id: u64,
        items: usize,
        bytes: u64,
    },
    ScanFinished {
        root_id: u64,
        result: Result<ScanResult, TransferError>,
    },
    ChannelResult {
        profile_id: ProfileId,
        result: Result<Arc<RawSftpSession>, TransferChannelError>,
    },
    Shutdown,
}

#[derive(Clone)]
enum RootContext {
    Upload {
        local_root: PathBuf,
        remote_dir: String,
    },
    Download {
        remote_root: String,
        local_dir: PathBuf,
    },
}

struct ItemRuntime {
    scanned: ScannedFile,
    attempts: u8,
    retry_at: Option<Instant>,
    policy: ConflictPolicy,
}

struct RootEntry {
    task: TransferTask,
    batch_id: u64,
    context: RootContext,
    item_runtimes: Vec<ItemRuntime>,
    prepared: bool,
    scanning: bool,
    scan_handle: Option<tokio::task::JoinHandle<()>>,
    active_item: Option<u64>,
    active_cancel: Option<CancelToken>,
    cancel_requested: bool,
    cancelled_logged: bool,
    started_logged: bool,
    started_at: Option<Instant>,
    finished_at: Option<Instant>,
    queued_logged: bool,
}

/// Handle to one tab's transfer worker.
pub struct TransferService {
    tx: mpsc::UnboundedSender<WorkerMsg>,
    event_rx: mpsc::UnboundedReceiver<TransferEvent>,
    runtime: tokio::runtime::Handle,
}

impl Drop for TransferService {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
    }
}

impl TransferService {
    /// Creates a transfer service (starts one worker task on the shared SSH
    /// runtime). `log` is the global app log or `None` in tests.
    pub fn new(log: Option<AppLog>) -> Result<Self, String> {
        let runtime = runtime_handle().map_err(|error| error.user_message())?;
        let (tx, rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let worker = Worker::new(tx.clone(), rx, event_tx, log, runtime.clone());
        runtime.spawn(worker.run());
        Ok(Self {
            tx,
            event_rx,
            runtime,
        })
    }

    fn send(&self, command: TransferCommand) {
        let _ = self.tx.send(WorkerMsg::Command(command));
    }

    /// Queues one root task per local path, target fixed to `remote_dir`.
    pub fn enqueue_uploads(&self, paths: Vec<PathBuf>, remote_dir: String) {
        if !paths.is_empty() {
            self.send(TransferCommand::EnqueueUpload { paths, remote_dir });
        }
    }

    /// Queues one root task per remote path, target fixed to `local_dir`.
    pub fn enqueue_downloads(&self, paths: Vec<String>, local_dir: PathBuf) {
        if !paths.is_empty() {
            self.send(TransferCommand::EnqueueDownload { paths, local_dir });
        }
    }

    /// Delivers the result of an extra SFTP channel request issued by the UI
    /// when the tab's SSH session becomes connected.
    pub fn open_channel(
        &self,
        profile_id: ProfileId,
        receiver: oneshot::Receiver<Result<Arc<RawSftpSession>, TransferChannelError>>,
    ) {
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = receiver
                .await
                .unwrap_or(Err(TransferChannelError::NotConnected));
            let _ = tx.send(WorkerMsg::ChannelResult { profile_id, result });
        });
    }

    /// Tells the worker the tab's SSH session ended unexpectedly; unfinished
    /// tasks wait for automatic reconnect.
    pub fn session_lost(&self) {
        self.send(TransferCommand::SessionLost);
    }

    /// Tells the worker the tab's SSH session was closed deliberately (user
    /// disconnect, reconnect terminated): unfinished tasks fail with
    /// "连接已断开" and keep their `.rfmpart` files for a manual retry.
    pub fn session_closed(&self) {
        self.send(TransferCommand::SessionClosed);
    }

    pub fn cancel_root(&self, root_id: u64) {
        self.send(TransferCommand::CancelRoot { root_id });
    }

    pub fn cancel_item(&self, root_id: u64, item_id: u64) {
        self.send(TransferCommand::CancelItem { root_id, item_id });
    }

    pub fn retry_root(&self, root_id: u64) {
        self.send(TransferCommand::RetryRoot { root_id });
    }

    pub fn retry_item(&self, root_id: u64, item_id: u64) {
        self.send(TransferCommand::RetryItem { root_id, item_id });
    }

    pub fn remove_root(&self, root_id: u64) {
        self.send(TransferCommand::RemoveRoot { root_id });
    }

    pub fn clear_finished(&self) {
        self.send(TransferCommand::ClearFinished);
    }

    pub fn resolve_conflict(
        &self,
        root_id: u64,
        item_id: u64,
        choice: ConflictChoice,
        apply_to_all: bool,
    ) {
        self.send(TransferCommand::ResolveConflict {
            root_id,
            item_id,
            choice,
            apply_to_all,
        });
    }

    /// Pops the next event without blocking (UI poll timer).
    pub fn try_recv_event(&mut self) -> Option<TransferEvent> {
        self.event_rx.try_recv().ok()
    }
}

fn log_event(log: &Option<AppLog>, level: LogLevel, name: &str, fields: &[(&str, &str)]) {
    if let Some(log) = log {
        let _ = log.record(level, "transfer", &raw_event(name, fields));
    }
}

struct Worker {
    tx: mpsc::UnboundedSender<WorkerMsg>,
    rx: mpsc::UnboundedReceiver<WorkerMsg>,
    events_tx: mpsc::UnboundedSender<TransferEvent>,
    log: Option<AppLog>,
    runtime: tokio::runtime::Handle,
    roots: Vec<RootEntry>,
    channel: Option<Arc<RawSftpSession>>,
    session_profile: Option<ProfileId>,
    pending_conflict: Option<ConflictPrompt>,
    batch_policies: HashMap<u64, ConflictChoice>,
    next_root_id: u64,
    next_item_id: u64,
    next_batch_id: u64,
    meter: SpeedMeter,
    last_sample: Option<Instant>,
    last_snapshot: Option<Instant>,
    dirty: bool,
    shutdown: bool,
}

impl Worker {
    fn new(
        tx: mpsc::UnboundedSender<WorkerMsg>,
        rx: mpsc::UnboundedReceiver<WorkerMsg>,
        events_tx: mpsc::UnboundedSender<TransferEvent>,
        log: Option<AppLog>,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            tx,
            rx,
            events_tx,
            log,
            runtime,
            roots: Vec::new(),
            channel: None,
            session_profile: None,
            pending_conflict: None,
            batch_policies: HashMap::new(),
            next_root_id: 1,
            next_item_id: 1,
            next_batch_id: 1,
            meter: SpeedMeter::new(),
            last_sample: None,
            last_snapshot: None,
            dirty: false,
            shutdown: false,
        }
    }

    async fn run(mut self) {
        let mut tick = tokio::time::interval(TICK_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                msg = self.rx.recv() => {
                    match msg {
                        Some(msg) => self.on_msg(msg),
                        None => break,
                    }
                }
                _ = tick.tick() => {
                    self.on_tick();
                }
            }
            if self.shutdown {
                break;
            }
        }
        // Stop any scan tasks; active pipelines see a dropped channel or cancel.
        for root in &mut self.roots {
            if let Some(handle) = root.scan_handle.take() {
                handle.abort();
            }
            if let Some(cancel) = root.active_cancel.take() {
                cancel.cancel();
            }
        }
        self.channel = None;
    }

    fn on_msg(&mut self, msg: WorkerMsg) {
        let now = Instant::now();
        match msg {
            WorkerMsg::Command(command) => {
                self.handle_command(command, now);
                self.schedule(now);
            }
            WorkerMsg::Pipeline {
                root_id,
                item_id,
                msg,
            } => self.handle_pipeline(root_id, item_id, msg),
            WorkerMsg::ItemFinished {
                root_id,
                item_id,
                outcome,
            } => {
                self.handle_item_finished(root_id, item_id, outcome, now);
                self.schedule(now);
            }
            WorkerMsg::ScanProgress {
                root_id,
                items,
                bytes,
            } => {
                self.handle_scan_progress(root_id, items, bytes);
            }
            WorkerMsg::ScanFinished { root_id, result } => {
                self.handle_scan_finished(root_id, result, now);
                self.schedule(now);
            }
            WorkerMsg::ChannelResult { profile_id, result } => {
                self.handle_channel_result(profile_id, result, now);
                self.schedule(now);
            }
            WorkerMsg::Shutdown => {
                self.shutdown = true;
            }
        }
        self.maybe_emit(now, false);
    }

    fn maybe_emit(&mut self, now: Instant, force: bool) {
        if !self.dirty && !force {
            return;
        }
        if !force
            && self
                .last_snapshot
                .is_some_and(|last| now.duration_since(last) < SNAPSHOT_INTERVAL)
        {
            return;
        }
        let snapshot = TransferSnapshot {
            tasks: self.roots.iter().map(|root| root.task.clone()).collect(),
            pending_conflict: self.pending_conflict.clone(),
            channel_ready: self.channel.is_some(),
        };
        let _ = self.events_tx.send(TransferEvent::Snapshot(snapshot));
        self.last_snapshot = Some(now);
        self.dirty = false;
    }

    fn on_tick(&mut self) {
        let now = Instant::now();
        if let Some((root_idx, item_idx)) = self.active_indices() {
            let due = self
                .last_sample
                .is_none_or(|last| now.duration_since(last) >= SPEED_SAMPLE_INTERVAL);
            if due {
                let cumulative = self.roots[root_idx].task.items[item_idx].transferred;
                let bps = self.meter.update(now, cumulative);
                self.last_sample = Some(now);
                let root = &mut self.roots[root_idx];
                root.task.items[item_idx].speed_bps = bps;
                root.task.speed_bps = bps;
                let remaining = root
                    .task
                    .total_bytes
                    .saturating_sub(root.task.transferred_bytes);
                root.task.eta_secs = eta_secs(remaining, bps);
                self.dirty = true;
            }
        } else if self.meter.bps() != 0.0 {
            self.meter.reset();
            self.last_sample = None;
        }
        self.schedule(now);
        self.maybe_emit(now, false);
    }

    fn active_indices(&self) -> Option<(usize, usize)> {
        for (ri, root) in self.roots.iter().enumerate() {
            let Some(active_id) = root.active_item else {
                continue;
            };
            if let Some(ii) = root.task.items.iter().position(|it| it.id == active_id)
                && root.task.items[ii].status == TransferStatus::Running
            {
                return Some((ri, ii));
            }
        }
        None
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    fn handle_command(&mut self, command: TransferCommand, now: Instant) {
        match command {
            TransferCommand::EnqueueUpload { paths, remote_dir } => {
                let batch_id = self.next_batch_id;
                self.next_batch_id += 1;
                let remote_dir = normalize_remote(&remote_dir);
                for path in paths {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| "upload".to_string());
                    let meta = std::fs::metadata(&path).ok();
                    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                    let size = meta.as_ref().map_or(0, |m| m.len());
                    let id = self.alloc_root_id();
                    let task = TransferTask {
                        id,
                        direction: TransferDirection::Upload,
                        name: name.clone(),
                        is_folder: is_dir,
                        source_label: path.display().to_string(),
                        target_label: remote_dir.clone(),
                        status: TransferStatus::Queued,
                        total_bytes: if is_dir { 0 } else { size },
                        transferred_bytes: 0,
                        speed_bps: 0.0,
                        eta_secs: None,
                        items: Vec::new(),
                        skipped: 0,
                        failed_items: 0,
                        finished_items: 0,
                        scan_items: 0,
                        error: None,
                        note: None,
                        current_name: None,
                    };
                    if !is_dir && let Some(log) = &self.log {
                        let id_s = id.to_string();
                        let size_s = size.to_string();
                        let _ = log.record(
                            LogLevel::Info,
                            "transfer",
                            &raw_event(
                                "transfer_queued",
                                &[
                                    ("task", &id_s),
                                    ("dir", "upload"),
                                    ("kind", "file"),
                                    ("items", "1"),
                                    ("bytes", &size_s),
                                ],
                            ),
                        );
                    }
                    self.roots.push(RootEntry {
                        task,
                        batch_id,
                        context: RootContext::Upload {
                            local_root: path,
                            remote_dir: remote_dir.clone(),
                        },
                        item_runtimes: Vec::new(),
                        prepared: false,
                        scanning: false,
                        scan_handle: None,
                        active_item: None,
                        active_cancel: None,
                        cancel_requested: false,
                        cancelled_logged: false,
                        started_logged: false,
                        started_at: None,
                        finished_at: None,
                        queued_logged: !is_dir,
                    });
                }
                self.dirty = true;
            }
            TransferCommand::EnqueueDownload { paths, local_dir } => {
                let batch_id = self.next_batch_id;
                self.next_batch_id += 1;
                let target_label = local_dir.display().to_string();
                for path in paths {
                    let remote_root = normalize_remote(&path);
                    let name = file_name_remote(&remote_root);
                    let id = self.alloc_root_id();
                    let task = TransferTask {
                        id,
                        direction: TransferDirection::Download,
                        name,
                        is_folder: false,
                        source_label: remote_root.clone(),
                        target_label: target_label.clone(),
                        status: TransferStatus::Queued,
                        total_bytes: 0,
                        transferred_bytes: 0,
                        speed_bps: 0.0,
                        eta_secs: None,
                        items: Vec::new(),
                        skipped: 0,
                        failed_items: 0,
                        finished_items: 0,
                        scan_items: 0,
                        error: None,
                        note: None,
                        current_name: None,
                    };
                    self.roots.push(RootEntry {
                        task,
                        batch_id,
                        context: RootContext::Download {
                            remote_root,
                            local_dir: local_dir.clone(),
                        },
                        item_runtimes: Vec::new(),
                        prepared: false,
                        scanning: false,
                        scan_handle: None,
                        active_item: None,
                        active_cancel: None,
                        cancel_requested: false,
                        cancelled_logged: false,
                        started_logged: false,
                        started_at: None,
                        finished_at: None,
                        queued_logged: false,
                    });
                }
                self.dirty = true;
            }
            TransferCommand::SessionLost => self.handle_session_lost(now),
            TransferCommand::SessionClosed => self.handle_session_closed(now),
            TransferCommand::CancelRoot { root_id } => self.cancel_root(root_id, now),
            TransferCommand::CancelItem { root_id, item_id } => {
                self.cancel_item(root_id, item_id, now)
            }
            TransferCommand::RetryRoot { root_id } => self.retry_root(root_id),
            TransferCommand::RetryItem { root_id, item_id } => self.retry_item(root_id, item_id),
            TransferCommand::RemoveRoot { root_id } => self.remove_root(root_id),
            TransferCommand::ClearFinished => self.clear_finished(),
            TransferCommand::ResolveConflict {
                root_id,
                item_id,
                choice,
                apply_to_all,
            } => self.resolve_conflict(root_id, item_id, choice, apply_to_all),
        }
    }

    fn alloc_root_id(&mut self) -> u64 {
        let id = self.next_root_id;
        self.next_root_id += 1;
        id
    }

    fn alloc_item_id(&mut self) -> u64 {
        let id = self.next_item_id;
        self.next_item_id += 1;
        id
    }

    fn handle_session_closed(&mut self, now: Instant) {
        self.channel = None;
        self.pending_conflict = None;
        self.dirty = true;
        let log = self.log.clone();
        for root in &mut self.roots {
            if root.task.status.is_finished() {
                continue;
            }
            if let Some(handle) = root.scan_handle.take() {
                handle.abort();
            }
            root.scanning = false;
            root.prepared = false;
            if let Some(cancel) = root.active_cancel.take() {
                cancel.cancel();
            }
            // Drop the active item id so late pipeline messages are ignored.
            root.active_item = None;
            let error = TransferError::new(
                crate::transfer::error::TransferErrorKind::ConnectionLost,
                TransferStage::Prepare,
            );
            root.task.status = TransferStatus::Failed;
            root.task.error = Some(error.clone());
            root.task.note = None;
            root.task.current_name = None;
            root.task.speed_bps = 0.0;
            root.task.eta_secs = None;
            root.finished_at = Some(now);
            for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                rt.retry_at = None;
                let item = &mut root.task.items[j];
                if !item.status.is_finished() {
                    item.status = TransferStatus::Failed;
                    item.error = Some(error.clone());
                    item.speed_bps = 0.0;
                    item.note = None;
                }
            }
            log_event(
                &log,
                LogLevel::Error,
                "transfer_failed",
                &[
                    ("task", &root.task.id.to_string()),
                    ("stage", error.stage_name()),
                    ("kind", error.kind_name()),
                ],
            );
        }
    }

    fn handle_session_lost(&mut self, _now: Instant) {
        self.channel = None;
        self.dirty = true;
        let log = self.log.clone();
        for root in &mut self.roots {
            if root.task.status.is_finished() || root.task.status == TransferStatus::ConflictPending
            {
                continue;
            }
            if root.scanning {
                if let Some(handle) = root.scan_handle.take() {
                    handle.abort();
                }
                root.scanning = false;
                root.prepared = false;
            }
            if root.task.status == TransferStatus::Running && root.active_item.is_some() {
                // Let the pipeline report ConnectionLost (it closes quickly).
                continue;
            }
            let mut logged_waiting = false;
            if root.task.status == TransferStatus::Running && root.active_item.is_none() {
                for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                    if root.task.items[j].status == TransferStatus::Running && rt.retry_at.is_some()
                    {
                        rt.retry_at = None;
                        root.task.items[j].status = TransferStatus::WaitingReconnect;
                        root.task.items[j].speed_bps = 0.0;
                        logged_waiting = true;
                    }
                }
            }
            if root.task.status != TransferStatus::WaitingReconnect {
                root.task.status = TransferStatus::WaitingReconnect;
                root.task.note = None;
                root.task.current_name = None;
                root.task.speed_bps = 0.0;
                root.task.eta_secs = None;
            }
            if logged_waiting {
                log_event(
                    &log,
                    LogLevel::Warn,
                    "transfer_waiting_reconnect",
                    &[("task", &root.task.id.to_string())],
                );
            }
        }
    }

    fn cancel_root(&mut self, root_id: u64, now: Instant) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if self.roots[idx].task.status.is_finished() {
            return;
        }
        self.roots[idx].cancel_requested = true;
        self.roots[idx].task.note = None;
        if self
            .pending_conflict
            .as_ref()
            .is_some_and(|p| p.root_id == root_id)
        {
            self.pending_conflict = None;
        }
        if self.roots[idx].scanning {
            if let Some(handle) = self.roots[idx].scan_handle.take() {
                handle.abort();
            }
            self.roots[idx].scanning = false;
            self.roots[idx].prepared = false;
        }
        if let Some(cancel) = self.roots[idx].active_cancel.take() {
            cancel.cancel();
        }
        // Items that have not started (queued or waiting for a retry timer)
        // are canceled immediately; the active item reports back via cancel.
        let active_id = self.roots[idx].active_item;
        {
            let root = &mut self.roots[idx];
            for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                let item = &mut root.task.items[j];
                if Some(item.id) == active_id && item.status == TransferStatus::Running {
                    continue;
                }
                if !item.status.is_finished() {
                    rt.retry_at = None;
                    item.status = TransferStatus::Canceled;
                    item.error = None;
                    item.speed_bps = 0.0;
                    item.note = None;
                }
            }
        }
        if self.roots[idx].active_item.is_none() {
            // Nothing is executing right now: finalize immediately.
            self.roots[idx].prepared =
                self.roots[idx].prepared && !self.roots[idx].task.items.is_empty();
            self.finalize_root(idx, now);
        }
        self.dirty = true;
    }

    fn cancel_item(&mut self, root_id: u64, item_id: u64, _now: Instant) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        let Some(item_idx) = self.item_index(idx, item_id) else {
            return;
        };
        if self.roots[idx].task.items[item_idx].status.is_finished() {
            return;
        }
        if self
            .pending_conflict
            .as_ref()
            .is_some_and(|p| p.root_id == root_id && p.item_id == item_id)
        {
            self.pending_conflict = None;
        }
        if self.roots[idx].active_item == Some(item_id) {
            if let Some(cancel) = self.roots[idx].active_cancel.take() {
                cancel.cancel();
            }
            self.dirty = true;
            return;
        }
        {
            let root = &mut self.roots[idx];
            let rt = &mut root.item_runtimes[item_idx];
            rt.retry_at = None;
            let item = &mut root.task.items[item_idx];
            item.status = TransferStatus::Canceled;
            item.error = None;
            item.speed_bps = 0.0;
            item.note = None;
        }
        let log = self.log.clone();
        log_event(
            &log,
            LogLevel::Info,
            "transfer_cancelled",
            &[("task", &root_id.to_string())],
        );
        self.dirty = true;
    }

    fn retry_root(&mut self, root_id: u64) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if self.roots[idx].task.status != TransferStatus::Failed {
            return;
        }
        let root = &mut self.roots[idx];
        root.task.error = None;
        root.task.note = None;
        root.task.status = TransferStatus::Queued;
        root.cancel_requested = false;
        root.cancelled_logged = false;
        if root.prepared {
            for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                if root.task.items[j].status == TransferStatus::Failed {
                    rt.attempts = 0;
                    rt.retry_at = None;
                    root.task.items[j].status = TransferStatus::Queued;
                    root.task.items[j].error = None;
                    root.task.items[j].speed_bps = 0.0;
                    root.task.items[j].note = None;
                }
            }
        }
        self.dirty = true;
    }

    fn retry_item(&mut self, root_id: u64, item_id: u64) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        let Some(item_idx) = self.item_index(idx, item_id) else {
            return;
        };
        if self.roots[idx].task.items[item_idx].status != TransferStatus::Failed {
            return;
        }
        {
            let root = &mut self.roots[idx];
            let rt = &mut root.item_runtimes[item_idx];
            rt.attempts = 0;
            rt.retry_at = None;
            let item = &mut root.task.items[item_idx];
            item.status = TransferStatus::Queued;
            item.error = None;
            item.speed_bps = 0.0;
            item.note = None;
            root.task.error = None;
            root.task.note = None;
            root.task.status = TransferStatus::Queued;
            root.cancel_requested = false;
            root.cancelled_logged = false;
        }
        self.dirty = true;
    }

    fn remove_root(&mut self, root_id: u64) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if !self.roots[idx].task.status.is_finished() {
            return;
        }
        if self
            .pending_conflict
            .as_ref()
            .is_some_and(|p| p.root_id == root_id)
        {
            self.pending_conflict = None;
        }
        let root = self.roots.remove(idx);
        let specs = self.cleanup_specs(&root);
        self.spawn_cleanup(root.task.id, specs, true);
        self.dirty = true;
    }

    fn clear_finished(&mut self) {
        let mut removed = Vec::new();
        let mut keep = Vec::new();
        for root in self.roots.drain(..) {
            if root.task.status.is_finished() {
                removed.push(root);
            } else {
                keep.push(root);
            }
        }
        self.roots = keep;
        for root in removed {
            let specs = self.cleanup_specs(&root);
            self.spawn_cleanup(root.task.id, specs, true);
        }
        self.dirty = true;
    }

    fn cleanup_specs(&self, root: &RootEntry) -> Vec<ExecSpec> {
        let mut specs = Vec::new();
        for (j, rt) in root.item_runtimes.iter().enumerate() {
            if root.task.items[j].status.is_finished()
                && root.task.items[j].status != TransferStatus::Done
            {
                specs.push(build_spec(
                    root.task.direction,
                    &root.task.name,
                    &root.item_runtimes[j],
                    rt.policy,
                ));
            }
        }
        specs
    }

    fn spawn_cleanup(&self, root_id: u64, specs: Vec<ExecSpec>, log_removed: bool) {
        if specs.is_empty() {
            if log_removed {
                log_event(
                    &self.log,
                    LogLevel::Info,
                    "transfer_removed",
                    &[("task", &root_id.to_string()), ("cleanup", "ok")],
                );
            }
            return;
        }
        let log = self.log.clone();
        let channel = self.channel.clone();
        self.runtime.spawn(async move {
            let mut ok = true;
            for spec in specs {
                let result = match spec.direction {
                    TransferDirection::Upload => match channel.as_ref() {
                        Some(sftp) => cleanup_temp(Some(sftp), &spec).await,
                        None => Err(TransferError::new(
                            crate::transfer::error::TransferErrorKind::ConnectionLost,
                            TransferStage::RemoveTemp,
                        )),
                    },
                    TransferDirection::Download => cleanup_temp(None, &spec).await,
                };
                if result.is_err() {
                    ok = false;
                }
            }
            if log_removed {
                log_event(
                    &log,
                    LogLevel::Info,
                    "transfer_removed",
                    &[
                        ("task", &root_id.to_string()),
                        ("cleanup", if ok { "ok" } else { "failed" }),
                    ],
                );
            }
        });
    }

    fn resolve_conflict(
        &mut self,
        root_id: u64,
        item_id: u64,
        choice: ConflictChoice,
        apply_to_all: bool,
    ) {
        let Some(prompt) = self.pending_conflict.clone() else {
            return;
        };
        if prompt.root_id != root_id || prompt.item_id != item_id {
            return;
        }
        self.pending_conflict = None;
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        let Some(item_idx) = self.item_index(idx, item_id) else {
            return;
        };
        let batch_id = self.roots[idx].batch_id;
        if apply_to_all {
            self.batch_policies.insert(batch_id, choice);
        }
        let log = self.log.clone();
        log_event(
            &log,
            LogLevel::Info,
            "transfer_conflict",
            &[
                ("task", &root_id.to_string()),
                ("choice", choice.key()),
                ("apply_all", if apply_to_all { "true" } else { "false" }),
            ],
        );
        let mut cleanup_specs = Vec::new();
        let mut cancelled_log = false;
        {
            let root = &mut self.roots[idx];
            let direction = root.task.direction;
            let root_name = root.task.name.clone();
            let rt = &mut root.item_runtimes[item_idx];
            let item = &mut root.task.items[item_idx];
            match choice {
                ConflictChoice::Overwrite => {
                    rt.policy = ConflictPolicy::Overwrite;
                    rt.retry_at = None;
                    item.status = TransferStatus::Queued;
                    item.error = None;
                    item.note = None;
                    root.task.status = TransferStatus::Running;
                }
                ConflictChoice::Rename => {
                    rt.policy = ConflictPolicy::Rename;
                    rt.retry_at = None;
                    item.status = TransferStatus::Queued;
                    item.error = None;
                    item.note = None;
                    root.task.status = TransferStatus::Running;
                }
                ConflictChoice::Skip => {
                    let spec = build_spec(direction, &root_name, rt, rt.policy);
                    cleanup_specs.push(spec);
                    item.status = TransferStatus::Done;
                    item.transferred = 0;
                    item.note = Some("已跳过".to_string());
                    item.error = None;
                    root.task.skipped = root.task.skipped.saturating_add(1);
                    root.task.note = Some("已跳过同名项目".to_string());
                    root.task.status = TransferStatus::Running;
                }
                ConflictChoice::Cancel => {
                    item.status = TransferStatus::Canceled;
                    item.error = None;
                    item.speed_bps = 0.0;
                    item.note = None;
                    for (j, rtj) in root.item_runtimes.iter_mut().enumerate() {
                        if j == item_idx {
                            continue;
                        }
                        let other = &mut root.task.items[j];
                        if matches!(
                            other.status,
                            TransferStatus::Queued
                                | TransferStatus::ConflictPending
                                | TransferStatus::WaitingReconnect
                        ) || (other.status == TransferStatus::Running && rtj.retry_at.is_some())
                        {
                            rtj.retry_at = None;
                            other.status = TransferStatus::Canceled;
                            other.error = None;
                            other.speed_bps = 0.0;
                            other.note = None;
                        }
                    }
                    root.task.status = TransferStatus::Running;
                    cancelled_log = true;
                }
            }
            if self.channel.is_none()
                && matches!(choice, ConflictChoice::Overwrite | ConflictChoice::Rename)
            {
                root.task.status = TransferStatus::WaitingReconnect;
            }
        }
        if !cleanup_specs.is_empty() {
            self.spawn_cleanup(root_id, cleanup_specs, false);
        }
        if cancelled_log {
            log_event(
                &log,
                LogLevel::Info,
                "transfer_cancelled",
                &[("task", &root_id.to_string())],
            );
        }
        self.dirty = true;
    }

    fn handle_channel_result(
        &mut self,
        profile_id: ProfileId,
        result: Result<Arc<RawSftpSession>, TransferChannelError>,
        now: Instant,
    ) {
        match result {
            Ok(sftp) => {
                let previous = self.session_profile.replace(profile_id.clone());
                self.channel = Some(sftp);
                let same_profile = previous.as_ref().is_none_or(|old| old == &profile_id);
                let log = self.log.clone();
                if same_profile {
                    for root in &mut self.roots {
                        if root.task.status.is_finished() {
                            continue;
                        }
                        if root.task.status == TransferStatus::WaitingReconnect {
                            root.task.note = None;
                            if root.prepared {
                                for (j, item) in root.task.items.iter_mut().enumerate() {
                                    if item.status == TransferStatus::WaitingReconnect {
                                        item.status = TransferStatus::Queued;
                                        item.error = None;
                                        item.speed_bps = 0.0;
                                        item.note = None;
                                        root.item_runtimes[j].retry_at = None;
                                    }
                                }
                                root.task.status = TransferStatus::Running;
                            } else {
                                if let Some(handle) = root.scan_handle.take() {
                                    handle.abort();
                                }
                                root.scanning = false;
                                root.task.status = TransferStatus::Queued;
                            }
                        } else if root.task.status == TransferStatus::Queued {
                            root.task.note = None;
                        }
                    }
                } else {
                    // Old session was replaced by a different profile: tasks
                    // waiting for the old connection cannot resume.
                    for root in &mut self.roots {
                        if root.task.status != TransferStatus::WaitingReconnect {
                            continue;
                        }
                        if let Some(handle) = root.scan_handle.take() {
                            handle.abort();
                        }
                        root.scanning = false;
                        let error = TransferError::new(
                            crate::transfer::error::TransferErrorKind::ConnectionLost,
                            TransferStage::Prepare,
                        );
                        for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                            rt.retry_at = None;
                            if !root.task.items[j].status.is_finished() {
                                root.task.items[j].status = TransferStatus::Failed;
                                root.task.items[j].error = Some(error.clone());
                                root.task.items[j].speed_bps = 0.0;
                            }
                        }
                        root.task.status = TransferStatus::Failed;
                        root.task.error = Some(error.clone());
                        root.task.current_name = None;
                        root.task.speed_bps = 0.0;
                        root.task.eta_secs = None;
                        root.finished_at = Some(now);
                        log_event(
                            &log,
                            LogLevel::Error,
                            "transfer_failed",
                            &[
                                ("task", &root.task.id.to_string()),
                                ("stage", error.stage_name()),
                                ("kind", error.kind_name()),
                            ],
                        );
                    }
                    if let Some(prompt) = self.pending_conflict.clone() {
                        let root_id = prompt.root_id;
                        let item_id = prompt.item_id;
                        self.pending_conflict = None;
                        if let Some(idx) = self.root_index(root_id)
                            && let Some(item_idx) = self.item_index(idx, item_id)
                        {
                            let root = &mut self.roots[idx];
                            root.task.items[item_idx].status = TransferStatus::Canceled;
                            root.task.status = TransferStatus::Running;
                        }
                    }
                }
                self.dirty = true;
            }
            Err(_) => {
                self.channel = None;
                self.dirty = true;
                for root in &mut self.roots {
                    if root.task.status == TransferStatus::Queued {
                        root.task.note = Some("等待连接".to_string());
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Pipeline events
    // ------------------------------------------------------------------

    fn handle_pipeline(&mut self, root_id: u64, item_id: u64, msg: PipelineMsg) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if self.roots[idx].active_item != Some(item_id) {
            return;
        }
        let Some(item_idx) = self.item_index(idx, item_id) else {
            return;
        };
        match msg {
            PipelineMsg::Progress(transferred) => {
                let root = &mut self.roots[idx];
                let item = &mut root.task.items[item_idx];
                let new = transferred.min(item.size);
                if new >= item.transferred {
                    root.task.transferred_bytes = root
                        .task
                        .transferred_bytes
                        .saturating_add(new - item.transferred);
                    item.transferred = new;
                }
                self.dirty = true;
            }
            PipelineMsg::Resumed(offset) => {
                let root = &mut self.roots[idx];
                let item = &mut root.task.items[item_idx];
                let new = offset.min(item.size);
                if new >= item.transferred {
                    root.task.transferred_bytes = root
                        .task
                        .transferred_bytes
                        .saturating_add(new - item.transferred);
                    item.transferred = new;
                }
                log_event(
                    &self.log,
                    LogLevel::Info,
                    "transfer_resumed",
                    &[
                        ("task", &root_id.to_string()),
                        ("offset", &offset.to_string()),
                    ],
                );
                self.dirty = true;
            }
        }
    }

    fn handle_item_finished(
        &mut self,
        root_id: u64,
        item_id: u64,
        outcome: ExecOutcome,
        now: Instant,
    ) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if self.roots[idx].active_item != Some(item_id) {
            return;
        }
        let Some(item_idx) = self.item_index(idx, item_id) else {
            return;
        };
        let log = self.log.clone();
        self.roots[idx].active_item = None;
        self.roots[idx].active_cancel = None;
        self.meter.reset();
        self.last_sample = None;
        let mut waiting_reconnect = false;
        let mut skipped_cleanup: Vec<ExecSpec> = Vec::new();
        {
            let root = &mut self.roots[idx];
            root.task.current_name = None;
            root.task.speed_bps = 0.0;
            root.task.eta_secs = None;
            root.task.items[item_idx].speed_bps = 0.0;
            let direction = root.task.direction;
            let root_name = root.task.name.clone();
            let rt = &mut root.item_runtimes[item_idx];
            let item = &mut root.task.items[item_idx];
            match outcome {
                ExecOutcome::Done {
                    transferred: _,
                    final_target_label,
                    note,
                    source_changed,
                } => {
                    let size = item.size;
                    let delta = size.saturating_sub(item.transferred);
                    item.status = TransferStatus::Done;
                    item.transferred = size;
                    item.error = None;
                    item.note = note.clone();
                    if let Some(label) = final_target_label {
                        item.target_label = label;
                    }
                    rt.attempts = 0;
                    rt.retry_at = None;
                    root.task.transferred_bytes = root.task.transferred_bytes.saturating_add(delta);
                    if let Some(note) = note {
                        root.task.note = Some(note);
                    }
                    if source_changed {
                        log_event(
                            &log,
                            LogLevel::Info,
                            "transfer_source_changed",
                            &[("task", &root_id.to_string())],
                        );
                    }
                }
                ExecOutcome::Skipped => {
                    let spec = build_spec(direction, &root_name, rt, ConflictPolicy::Skip);
                    skipped_cleanup.push(spec);
                    item.status = TransferStatus::Done;
                    item.error = None;
                    item.note = Some("已跳过".to_string());
                    root.task.skipped = root.task.skipped.saturating_add(1);
                    root.task.note = Some("已跳过同名项目".to_string());
                }
                ExecOutcome::Conflict(info) => {
                    if root.cancel_requested {
                        item.status = TransferStatus::Canceled;
                        item.note = None;
                    } else {
                        item.status = TransferStatus::ConflictPending;
                        item.note = None;
                        root.task.status = TransferStatus::ConflictPending;
                        let name = conflict_name(&rt.scanned, &item.name, root.task.direction);
                        self.pending_conflict = Some(info.into_prompt(root_id, item_id, name));
                    }
                }
                ExecOutcome::Canceled => {
                    item.status = TransferStatus::Canceled;
                    item.note = None;
                    if root.cancel_requested {
                        for (j, rtj) in root.item_runtimes.iter_mut().enumerate() {
                            let other = &mut root.task.items[j];
                            if !other.status.is_finished() {
                                rtj.retry_at = None;
                                other.status = TransferStatus::Canceled;
                                other.error = None;
                                other.speed_bps = 0.0;
                                other.note = None;
                            }
                        }
                    }
                }
                ExecOutcome::Failed(error) => match error.category() {
                    ErrorCategory::ConnectionLost => {
                        item.status = TransferStatus::WaitingReconnect;
                        item.error = None;
                        item.note = None;
                        rt.retry_at = None;
                        root.task.status = TransferStatus::WaitingReconnect;
                        root.task.note = None;
                        waiting_reconnect = true;
                        log_event(
                            &log,
                            LogLevel::Warn,
                            "transfer_waiting_reconnect",
                            &[("task", &root_id.to_string())],
                        );
                    }
                    ErrorCategory::Transient if rt.attempts < RETRY_DELAYS_MS.len() as u8 => {
                        let delay_ms = RETRY_DELAYS_MS[rt.attempts as usize];
                        rt.attempts += 1;
                        rt.retry_at = Some(now + Duration::from_millis(delay_ms));
                        item.status = TransferStatus::Running;
                        item.error = None;
                        item.note = Some("重试中…".to_string());
                        root.task.note = Some(format!("重试中（第 {} 次）…", rt.attempts));
                        log_event(
                            &log,
                            LogLevel::Warn,
                            "transfer_retry",
                            &[
                                ("task", &root_id.to_string()),
                                ("attempt", &rt.attempts.to_string()),
                                ("delay_ms", &delay_ms.to_string()),
                            ],
                        );
                    }
                    _ => {
                        item.status = TransferStatus::Failed;
                        item.error = Some(error.clone());
                        item.note = None;
                        rt.retry_at = None;
                        log_event(
                            &log,
                            LogLevel::Error,
                            "transfer_failed",
                            &[
                                ("task", &root_id.to_string()),
                                ("stage", error.stage_name()),
                                ("kind", error.kind_name()),
                            ],
                        );
                    }
                },
            }
        }
        if !skipped_cleanup.is_empty() {
            self.spawn_cleanup(root_id, skipped_cleanup, false);
        }
        if waiting_reconnect {
            self.channel = None;
            self.mark_others_waiting(idx, &log);
        }
        self.dirty = true;
    }

    fn mark_others_waiting(&mut self, active_idx: usize, log: &Option<AppLog>) {
        for (i, root) in self.roots.iter_mut().enumerate() {
            if i == active_idx
                || root.task.status.is_finished()
                || root.task.status == TransferStatus::WaitingReconnect
                || root.task.status == TransferStatus::ConflictPending
            {
                continue;
            }
            if root.scanning {
                if let Some(handle) = root.scan_handle.take() {
                    handle.abort();
                }
                root.scanning = false;
                root.prepared = false;
            }
            let mut logged = false;
            if root.task.status == TransferStatus::Running && root.active_item.is_none() {
                for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
                    if root.task.items[j].status == TransferStatus::Running && rt.retry_at.is_some()
                    {
                        rt.retry_at = None;
                        root.task.items[j].status = TransferStatus::WaitingReconnect;
                        root.task.items[j].speed_bps = 0.0;
                        logged = true;
                    }
                }
            }
            root.task.status = TransferStatus::WaitingReconnect;
            root.task.note = None;
            root.task.current_name = None;
            root.task.speed_bps = 0.0;
            root.task.eta_secs = None;
            if logged {
                log_event(
                    log,
                    LogLevel::Warn,
                    "transfer_waiting_reconnect",
                    &[("task", &root.task.id.to_string())],
                );
            }
        }
    }

    /// Updates the preparing folder task with files discovered so far so the
    /// panel shows live scan progress instead of a frozen "准备中…".
    fn handle_scan_progress(&mut self, root_id: u64, items: usize, bytes: u64) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        let root = &mut self.roots[idx];
        if !root.scanning || root.task.status.is_finished() {
            return;
        }
        root.task.is_folder = true;
        root.task.scan_items = items;
        root.task.total_bytes = bytes;
        self.dirty = true;
    }

    fn handle_scan_finished(
        &mut self,
        root_id: u64,
        result: Result<ScanResult, TransferError>,
        now: Instant,
    ) {
        let Some(idx) = self.root_index(root_id) else {
            return;
        };
        if !self.roots[idx].scanning {
            return;
        }
        self.roots[idx].scanning = false;
        self.roots[idx].scan_handle = None;
        if self.roots[idx].task.status.is_finished() {
            return;
        }
        let log = self.log.clone();
        self.dirty = true;
        match result {
            Err(error) => {
                let root = &mut self.roots[idx];
                let stage = error.stage_name();
                let kind = error.kind_name();
                root.task.status = TransferStatus::Failed;
                root.task.error = Some(error);
                root.task.total_bytes = 0;
                root.task.scan_items = 0;
                root.finished_at = Some(now);
                log_event(
                    &log,
                    LogLevel::Error,
                    "transfer_failed",
                    &[
                        ("task", &root_id.to_string()),
                        ("stage", stage),
                        ("kind", kind),
                    ],
                );
            }
            Ok(scan) => {
                let is_folder = scan.is_folder;
                let name = scan.name.clone();
                let total = scan.total_bytes;
                let skipped = scan.skipped;
                let files = scan.files;
                let mut items = Vec::with_capacity(files.len());
                let mut runtimes = Vec::with_capacity(files.len());
                for file in files {
                    let item_id = self.alloc_item_id();
                    let item_name = if is_folder {
                        file.rel_name.clone()
                    } else {
                        name.clone()
                    };
                    items.push(TransferItem {
                        id: item_id,
                        name: item_name,
                        size: file.size,
                        transferred: 0,
                        status: TransferStatus::Queued,
                        speed_bps: 0.0,
                        error: None,
                        note: None,
                        target_label: file.target_label.clone(),
                    });
                    runtimes.push(ItemRuntime {
                        scanned: file,
                        attempts: 0,
                        retry_at: None,
                        policy: ConflictPolicy::Detect,
                    });
                }
                let item_count = items.len();
                let root = &mut self.roots[idx];
                root.task.is_folder = is_folder;
                root.task.name = name;
                root.task.total_bytes = total;
                root.task.transferred_bytes = 0;
                root.task.skipped = skipped;
                root.task.scan_items = 0;
                root.task.items = items;
                root.item_runtimes = runtimes;
                root.prepared = true;
                root.task.status = TransferStatus::Preparing;
                if !root.queued_logged {
                    root.queued_logged = true;
                    let dir = root.task.direction.key();
                    let kind = if is_folder { "folder" } else { "file" };
                    log_event(
                        &log,
                        LogLevel::Info,
                        "transfer_queued",
                        &[
                            ("task", &root_id.to_string()),
                            ("dir", dir),
                            ("kind", kind),
                            ("items", &item_count.to_string()),
                            ("bytes", &total.to_string()),
                        ],
                    );
                }
                if root.task.items.is_empty() {
                    root.started_at = Some(now);
                    self.finalize_root(idx, now);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Scheduler / finalization
    // ------------------------------------------------------------------

    fn schedule(&mut self, now: Instant) {
        if self.pending_conflict.is_some() {
            return;
        }
        loop {
            let Some(idx) = self.roots.iter().position(|r| !r.task.status.is_finished()) else {
                return;
            };
            let status = self.roots[idx].task.status.clone();
            if status == TransferStatus::WaitingReconnect
                || status == TransferStatus::ConflictPending
            {
                return;
            }
            if self.roots[idx].active_item.is_some() {
                return;
            }
            // "Apply to all → Cancel" cancels every unfinished item without
            // prompting or scanning.
            if self.batch_policies.get(&self.roots[idx].batch_id) == Some(&ConflictChoice::Cancel) {
                if self.roots[idx].prepared {
                    let has_unfinished = self.roots[idx]
                        .task
                        .items
                        .iter()
                        .any(|item| !item.status.is_finished());
                    if has_unfinished || self.roots[idx].task.items.is_empty() {
                        self.cancel_root_items(idx);
                        self.finalize_root(idx, now);
                        continue;
                    }
                }
                if self.roots[idx].scanning {
                    return;
                }
                if !self.roots[idx].prepared {
                    self.cancel_root_items(idx);
                    self.finalize_root(idx, now);
                    continue;
                }
            }
            let Some(channel) = self.channel.clone() else {
                if self.roots[idx].task.status == TransferStatus::Queued {
                    self.roots[idx].task.note = Some("等待连接".to_string());
                    self.dirty = true;
                }
                return;
            };
            if !self.roots[idx].prepared {
                if !self.roots[idx].scanning {
                    let context = self.roots[idx].context.clone();
                    let root_id = self.roots[idx].task.id;
                    let tx = self.tx.clone();
                    self.roots[idx].scanning = true;
                    self.roots[idx].task.status = TransferStatus::Preparing;
                    self.roots[idx].task.note = None;
                    self.dirty = true;
                    let handle = self.runtime.spawn(async move {
                        let tx_progress = tx.clone();
                        let mut last_progress: Option<Instant> = None;
                        let report = move |items: usize, bytes: u64| {
                            let now = Instant::now();
                            let due = last_progress
                                .is_none_or(|last| now.duration_since(last) >= SNAPSHOT_INTERVAL);
                            if due {
                                last_progress = Some(now);
                                let _ = tx_progress.send(WorkerMsg::ScanProgress {
                                    root_id,
                                    items,
                                    bytes,
                                });
                            }
                        };
                        let result = match context {
                            RootContext::Upload {
                                local_root,
                                remote_dir,
                            } => {
                                scan_upload_with_progress(
                                    &channel,
                                    &local_root,
                                    &remote_dir,
                                    report,
                                )
                                .await
                            }
                            RootContext::Download {
                                remote_root,
                                local_dir,
                            } => {
                                scan_download_with_progress(
                                    &channel,
                                    &remote_root,
                                    &local_dir,
                                    report,
                                )
                                .await
                            }
                        };
                        let _ = tx.send(WorkerMsg::ScanFinished { root_id, result });
                    });
                    self.roots[idx].scan_handle = Some(handle);
                }
                return;
            }

            // Prepared root: run a retry-wait item when due, else the next queued item.
            let mut choose: Option<usize> = None;
            let mut waiting_future_retry = false;
            {
                let root = &self.roots[idx];
                for (j, rt) in root.item_runtimes.iter().enumerate() {
                    if root.task.items[j].status == TransferStatus::Running
                        && let Some(at) = rt.retry_at
                    {
                        if at <= now {
                            choose = Some(j);
                            break;
                        }
                        waiting_future_retry = true;
                    }
                }
                if choose.is_none() && !waiting_future_retry {
                    choose = root
                        .task
                        .items
                        .iter()
                        .position(|item| item.status == TransferStatus::Queued);
                }
            }
            if waiting_future_retry && choose.is_none() {
                return;
            }
            if let Some(item_idx) = choose {
                self.roots[idx].item_runtimes[item_idx].retry_at = None;
                self.start_item(idx, item_idx, channel, now);
                return;
            }
            if self.roots[idx]
                .task
                .items
                .iter()
                .any(|item| item.status == TransferStatus::WaitingReconnect)
            {
                self.roots[idx].task.status = TransferStatus::WaitingReconnect;
                self.dirty = true;
                return;
            }
            if self.roots[idx]
                .task
                .items
                .iter()
                .any(|item| item.status == TransferStatus::ConflictPending)
            {
                self.roots[idx].task.status = TransferStatus::ConflictPending;
                self.dirty = true;
                return;
            }
            self.finalize_root(idx, now);
        }
    }

    fn start_item(
        &mut self,
        idx: usize,
        item_idx: usize,
        channel: Arc<RawSftpSession>,
        now: Instant,
    ) {
        let policy = match self.batch_policies.get(&self.roots[idx].batch_id) {
            Some(ConflictChoice::Overwrite) => ConflictPolicy::Overwrite,
            Some(ConflictChoice::Rename) => ConflictPolicy::Rename,
            Some(ConflictChoice::Skip) => ConflictPolicy::Skip,
            _ => self.roots[idx].item_runtimes[item_idx].policy,
        };
        let spec = build_spec(
            self.roots[idx].task.direction,
            &self.roots[idx].task.name,
            &self.roots[idx].item_runtimes[item_idx],
            policy,
        );
        let cancel = CancelToken::new();
        let (root_id, item_id, first_start) = {
            let root = &mut self.roots[idx];
            let item = &mut root.task.items[item_idx];
            item.status = TransferStatus::Running;
            item.error = None;
            item.speed_bps = 0.0;
            item.note = None;
            let item_id = item.id;
            root.active_item = Some(item_id);
            root.active_cancel = Some(cancel.clone());
            root.task.status = TransferStatus::Running;
            root.task.error = None;
            root.task.current_name = Some(item.name.clone());
            let first_start = !root.started_logged;
            if first_start {
                root.started_logged = true;
                root.started_at = Some(now);
            }
            (root.task.id, item_id, first_start)
        };
        let log = self.log.clone();
        if first_start {
            log_event(
                &log,
                LogLevel::Info,
                "transfer_started",
                &[("task", &root_id.to_string())],
            );
        }
        log_event(
            &log,
            LogLevel::Debug,
            "transfer_child_started",
            &[
                ("task", &root_id.to_string()),
                ("child", &item_id.to_string()),
            ],
        );
        self.meter.reset();
        self.last_sample = Some(now);
        self.dirty = true;
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let (ptx, mut prx) = mpsc::unbounded_channel::<PipelineMsg>();
            let tx_fwd = tx.clone();
            let forward = tokio::spawn(async move {
                while let Some(msg) = prx.recv().await {
                    if tx_fwd
                        .send(WorkerMsg::Pipeline {
                            root_id,
                            item_id,
                            msg,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            let outcome = execute_file(channel, spec, cancel, ptx).await;
            let _ = tx.send(WorkerMsg::ItemFinished {
                root_id,
                item_id,
                outcome,
            });
            let _ = forward.await;
        });
    }

    fn cancel_root_items(&mut self, idx: usize) {
        let root = &mut self.roots[idx];
        if root.task.status != TransferStatus::ConflictPending {
            root.cancel_requested = true;
        }
        for (j, rt) in root.item_runtimes.iter_mut().enumerate() {
            rt.retry_at = None;
            if !root.task.items[j].status.is_finished() {
                root.task.items[j].status = TransferStatus::Canceled;
                root.task.items[j].error = None;
                root.task.items[j].speed_bps = 0.0;
                root.task.items[j].note = None;
            }
        }
        root.task.status = TransferStatus::Running;
        self.dirty = true;
    }

    fn finalize_root(&mut self, idx: usize, now: Instant) {
        let log = self.log.clone();
        let (
            root_id,
            direction,
            batch_id,
            bytes,
            duration_ms,
            status,
            error,
            cancelled_log,
            note_override,
            upload_remote_dir,
        ) = {
            let root = &mut self.roots[idx];
            if root.task.status.is_finished() {
                return;
            }
            let mut failed = 0u32;
            let mut done = 0u32;
            let mut canceled = 0u32;
            let mut first_error: Option<TransferError> = None;
            for item in &root.task.items {
                match item.status {
                    TransferStatus::Failed => {
                        failed += 1;
                        if first_error.is_none() {
                            first_error = item.error.clone();
                        }
                    }
                    TransferStatus::Canceled => canceled += 1,
                    TransferStatus::Done => done += 1,
                    _ => {}
                }
            }
            let transferred: u64 = root
                .task
                .items
                .iter()
                .map(|item| {
                    if item.status == TransferStatus::Done {
                        item.size
                    } else {
                        item.transferred.min(item.size)
                    }
                })
                .sum();
            root.task.transferred_bytes = transferred;
            root.task.failed_items = failed;
            root.task.finished_items = done + canceled;
            root.task.speed_bps = 0.0;
            root.task.eta_secs = None;
            root.task.current_name = None;
            let (status, error) = if failed > 0 {
                let error = first_error.or_else(|| root.task.error.clone());
                root.task.error = error.clone();
                (TransferStatus::Failed, error)
            } else if root.cancel_requested || (done == 0 && canceled > 0) {
                (TransferStatus::Canceled, None)
            } else {
                (TransferStatus::Done, None)
            };
            if status == TransferStatus::Done && canceled > 0 {
                root.task.note = Some(format!("已取消 {canceled} 项"));
            }
            root.task.status = status.clone();
            root.finished_at = Some(now);
            let started = root.started_at.unwrap_or(now);
            let duration_ms = now.duration_since(started).as_millis();
            let cancelled_log = status == TransferStatus::Canceled && !root.cancelled_logged;
            if cancelled_log {
                root.cancelled_logged = true;
            }
            let note_override = if status == TransferStatus::Done {
                None
            } else {
                root.task.note.clone()
            };
            let upload_remote_dir = if status == TransferStatus::Done
                && root.task.direction == TransferDirection::Upload
            {
                Some(root.task.target_label.clone())
            } else {
                None
            };
            (
                root.task.id,
                root.task.direction,
                root.batch_id,
                transferred,
                duration_ms,
                status,
                error,
                cancelled_log,
                note_override,
                upload_remote_dir,
            )
        };
        let _ = direction;
        let _ = note_override;
        if status == TransferStatus::Done {
            log_event(
                &log,
                LogLevel::Info,
                "transfer_finished",
                &[
                    ("task", &root_id.to_string()),
                    ("bytes", &bytes.to_string()),
                    ("duration_ms", &duration_ms.to_string()),
                ],
            );
            if let Some(remote_dir) = upload_remote_dir {
                let _ = self
                    .events_tx
                    .send(TransferEvent::UploadCompleted { remote_dir });
            }
        } else if status == TransferStatus::Failed {
            if let Some(error) = error {
                log_event(
                    &log,
                    LogLevel::Error,
                    "transfer_failed",
                    &[
                        ("task", &root_id.to_string()),
                        ("stage", error.stage_name()),
                        ("kind", error.kind_name()),
                    ],
                );
            }
        } else if cancelled_log {
            log_event(
                &log,
                LogLevel::Info,
                "transfer_cancelled",
                &[("task", &root_id.to_string())],
            );
        }
        if !self
            .roots
            .iter()
            .any(|root| root.batch_id == batch_id && !root.task.status.is_finished())
        {
            self.batch_policies.remove(&batch_id);
        }
        self.dirty = true;
    }

    fn root_index(&self, root_id: u64) -> Option<usize> {
        self.roots.iter().position(|root| root.task.id == root_id)
    }

    fn item_index(&self, root_idx: usize, item_id: u64) -> Option<usize> {
        self.roots[root_idx]
            .task
            .items
            .iter()
            .position(|item| item.id == item_id)
    }
}

fn build_spec(
    direction: TransferDirection,
    name: &str,
    rt: &ItemRuntime,
    policy: ConflictPolicy,
) -> ExecSpec {
    let scanned = &rt.scanned;
    ExecSpec {
        direction,
        name: name.to_string(),
        local_source: scanned.local_source.clone(),
        remote_source: scanned.remote_source.clone(),
        remote_target: scanned.remote_target.clone(),
        local_target: scanned.local_target.clone(),
        target_label: scanned.target_label.clone(),
        expected_size: scanned.size,
        expected_mtime: scanned.mtime,
        policy,
    }
}

fn conflict_name(scanned: &ScannedFile, fallback: &str, direction: TransferDirection) -> String {
    match direction {
        TransferDirection::Upload => scanned
            .remote_target
            .as_deref()
            .map(file_name_remote)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| fallback.to_string()),
        TransferDirection::Download => scanned
            .local_target
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| fallback.to_string()),
    }
}
