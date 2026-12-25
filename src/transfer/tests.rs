//! Transfer pipeline and worker integration tests against the in-process
//! loopback SSH/SFTP test server (temporary directories, test-only literals).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::model::{ConflictChoice, TransferDirection, TransferStatus};
use super::pipeline::CancelToken;
use super::pipeline::{
    ConflictPolicy, ExecOutcome, ExecSpec, PipelineMsg, execute_file, scan_download,
    scan_download_with_progress, scan_upload,
};
use super::service::{TransferEvent, TransferService};
use crate::config::{ProfileId, system_clock};
use crate::logging::AppLog;
use crate::ssh::test_server::{self, ServerState};
use crate::ssh::{
    ConnectAuth, ConnectCredential, ConnectRequest, Event, HostKeyDecision, SshService,
    SshServiceConfig,
};

const USER: &str = "rfm-transfer-test-user";
/// Test-only literal; not a real credential.
const PASSWORD: &str = "rfm-transfer-test-only-password";
const EVENT_TIMEOUT: Duration = Duration::from_secs(15);

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "rfm-transfer-test-{}-{tag}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Ctx {
    dir: TempDir,
    sftp_root: PathBuf,
    server: test_server::ServerHandle,
    ssh: SshService,
    state: Arc<ServerState>,
    profile_id: ProfileId,
    log: AppLog,
}

async fn recv_ssh<F: Fn(&Event) -> bool>(ssh: &mut SshService, pred: F) -> Event {
    let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, ssh.recv_event()).await {
            Ok(Some(event)) if pred(&event) => return event,
            Ok(Some(_)) => continue,
            Ok(None) => panic!("ssh event channel closed"),
            Err(_) => panic!("timed out waiting for ssh event"),
        }
    }
}

async fn setup(tag: &str) -> Ctx {
    let dir = TempDir::new(tag);
    let known_hosts = dir.path().join("known_hosts");
    let log_path = dir.path().join("logs").join("app.log");
    let sftp_root = dir.path().join("sftp-root");
    fs::create_dir_all(&sftp_root).unwrap();

    let host_key = test_server::generate_host_key();
    let state = Arc::new(ServerState::new(USER, PASSWORD, Vec::new()));
    let server = test_server::start(host_key, state.clone(), sftp_root.clone())
        .await
        .expect("in-process test server");
    let port = server.port();
    let clock = system_clock();
    let mut ssh = SshService::new(
        SshServiceConfig::new(&known_hosts, Some(log_path.clone())).with_clock(clock.clone()),
    )
    .expect("ssh service");
    let profile_id = ProfileId::from_string("transfer-test");
    assert!(ssh.connect(ConnectRequest {
        profile_id: profile_id.clone(),
        host: "127.0.0.1".to_string(),
        port,
        username: USER.to_string(),
        auth: ConnectAuth::Password,
        credential: ConnectCredential::Password(PASSWORD.to_string()),
    }));
    recv_ssh(&mut ssh, |event| matches!(event, Event::HostKeyPrompt(_))).await;
    assert!(ssh.respond_host_key(HostKeyDecision::TrustAndSave));
    recv_ssh(&mut ssh, |event| matches!(event, Event::Connected(_))).await;
    let log = AppLog::new(log_path, clock);
    Ctx {
        dir,
        sftp_root,
        server,
        ssh,
        state,
        profile_id,
        log,
    }
}

impl Ctx {
    fn local(&self, remote: &str) -> PathBuf {
        self.sftp_root.join(remote.trim_start_matches('/'))
    }
    async fn shutdown(self) {
        self.server.stop().await;
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i % 251) as u8))
        .collect()
}

async fn open_transfer(ctx: &mut Ctx) -> Arc<russh_sftp::client::RawSftpSession> {
    let rx = ctx
        .ssh
        .open_transfer_sftp(Duration::from_secs(10))
        .expect("channel request sent");
    tokio::time::timeout(EVENT_TIMEOUT, rx)
        .await
        .expect("channel timeout")
        .expect("channel reply")
        .expect("transfer channel opened")
}

#[tokio::test]
async fn transfer_channel_upload_download_resume_and_conflicts() {
    let mut ctx = setup("pipeline").await;
    let sftp = open_transfer(&mut ctx).await;
    assert_eq!(
        ctx.state.sftp_sessions(),
        2,
        "control browsing SFTP session + dedicated transfer channel"
    );

    // Upload a 300 KiB file through the pipeline.
    let src_dir = ctx.dir.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let source = src_dir.join("payload.bin");
    let data = pattern(300 * 1024, 7);
    fs::write(&source, &data).unwrap();
    let scan = scan_upload(&sftp, &source, "/uploads").await.unwrap();
    assert_eq!(scan.files.len(), 1);
    let scanned = scan.files[0].clone();
    let spec = ExecSpec {
        direction: TransferDirection::Upload,
        name: scan.name.clone(),
        local_source: scanned.local_source.clone(),
        remote_source: scanned.remote_source.clone(),
        remote_target: scanned.remote_target.clone(),
        local_target: scanned.local_target.clone(),
        target_label: scanned.target_label.clone(),
        expected_size: scanned.size,
        expected_mtime: scanned.mtime,
        policy: ConflictPolicy::Detect,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PipelineMsg>();
    let outcome = execute_file(sftp.clone(), spec.clone(), CancelToken::new(), tx).await;
    assert!(
        matches!(outcome, ExecOutcome::Done { .. }),
        "upload failed: {outcome:?}"
    );
    let mut progress = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        if let PipelineMsg::Progress(bytes) = msg {
            progress.push(bytes);
        }
    }
    assert_eq!(fs::read(ctx.local("/uploads/payload.bin")).unwrap(), data);
    assert!(!ctx.local("/uploads/payload.bin.rfmpart").exists());
    assert!(progress.windows(2).all(|w| w[0] <= w[1]));

    // Conflict detection, then overwrite.
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let conflict = execute_file(sftp.clone(), spec.clone(), CancelToken::new(), tx).await;
    assert!(
        matches!(conflict, ExecOutcome::Conflict(_)),
        "expected conflict: {conflict:?}"
    );
    let mut overwrite = spec.clone();
    overwrite.policy = ConflictPolicy::Overwrite;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    assert!(matches!(
        execute_file(sftp.clone(), overwrite, CancelToken::new(), tx).await,
        ExecOutcome::Done { .. }
    ));

    // Resume from an existing .rfmpart (first 128 KiB already present).
    let resume_data = pattern(260 * 1024, 11);
    let resume_source = src_dir.join("resume.bin");
    fs::write(&resume_source, &resume_data).unwrap();
    let meta = fs::metadata(&resume_source).unwrap();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    fs::write(
        ctx.local("/uploads/resume.bin.rfmpart"),
        &resume_data[..128 * 1024],
    )
    .unwrap();
    let resume_spec = ExecSpec {
        direction: TransferDirection::Upload,
        name: "resume.bin".to_string(),
        local_source: Some(resume_source.clone()),
        remote_source: None,
        remote_target: Some("/uploads/resume.bin".to_string()),
        local_target: None,
        target_label: "/uploads".to_string(),
        expected_size: meta.len(),
        expected_mtime: mtime,
        policy: ConflictPolicy::Overwrite,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = execute_file(sftp.clone(), resume_spec, CancelToken::new(), tx).await;
    assert!(
        matches!(outcome, ExecOutcome::Done { .. }),
        "resume failed: {outcome:?}"
    );
    let mut resumed = None;
    while let Ok(msg) = rx.try_recv() {
        if let PipelineMsg::Resumed(offset) = msg {
            resumed = Some(offset);
        }
    }
    assert_eq!(resumed, Some(128 * 1024));
    assert_eq!(
        fs::read(ctx.local("/uploads/resume.bin")).unwrap(),
        resume_data
    );

    // Source changed → discard temp and restart from zero.
    let changed_spec = ExecSpec {
        direction: TransferDirection::Upload,
        name: "resume.bin".to_string(),
        local_source: Some(resume_source),
        remote_source: None,
        remote_target: Some("/uploads/resume.bin".to_string()),
        local_target: None,
        target_label: "/uploads".to_string(),
        expected_size: meta.len() + 1,
        expected_mtime: mtime,
        policy: ConflictPolicy::Overwrite,
    };
    fs::write(
        ctx.local("/uploads/resume.bin.rfmpart"),
        &resume_data[..64 * 1024],
    )
    .unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = execute_file(sftp.clone(), changed_spec, CancelToken::new(), tx).await;
    match outcome {
        ExecOutcome::Done {
            source_changed,
            note,
            ..
        } => {
            assert!(source_changed);
            assert!(note.unwrap().contains("源文件已变化"));
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    assert_eq!(
        fs::read(ctx.local("/uploads/resume.bin")).unwrap(),
        resume_data
    );

    // Download the uploaded file.
    let dl_dir = ctx.dir.path().join("downloads");
    fs::create_dir_all(&dl_dir).unwrap();
    let scan = scan_download(&sftp, "/uploads/payload.bin", &dl_dir)
        .await
        .unwrap();
    assert!(!scan.is_folder);
    let scanned = scan.files[0].clone();
    let dl_spec = ExecSpec {
        direction: TransferDirection::Download,
        name: scan.name.clone(),
        local_source: None,
        remote_source: scanned.remote_source.clone(),
        remote_target: None,
        local_target: scanned.local_target.clone(),
        target_label: scanned.target_label.clone(),
        expected_size: scanned.size,
        expected_mtime: scanned.mtime,
        policy: ConflictPolicy::Detect,
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = execute_file(sftp.clone(), dl_spec.clone(), CancelToken::new(), tx).await;
    assert!(
        matches!(outcome, ExecOutcome::Done { .. }),
        "download failed: {outcome:?}"
    );
    assert_eq!(fs::read(dl_dir.join("payload.bin")).unwrap(), data);
    assert!(!dl_dir.join("payload.bin.rfmpart").exists());

    // Conflict + Rename produces `payload (1).bin`.
    let mut rename_spec = dl_spec;
    rename_spec.policy = ConflictPolicy::Rename;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    assert!(matches!(
        execute_file(sftp.clone(), rename_spec, CancelToken::new(), tx).await,
        ExecOutcome::Done { .. }
    ));
    assert_eq!(fs::read(dl_dir.join("payload (1).bin")).unwrap(), data);

    // Folder upload scans recursively and skips nothing for plain files.
    let folder = src_dir.join("bundle");
    fs::create_dir_all(folder.join("nested")).unwrap();
    fs::write(folder.join("a.txt"), b"a").unwrap();
    fs::write(folder.join("nested").join("b.txt"), b"bb").unwrap();
    let scan_folder = scan_upload(&sftp, &folder, "/uploads").await.unwrap();
    assert!(scan_folder.is_folder);
    assert_eq!(scan_folder.files.len(), 2);
    assert_eq!(scan_folder.total_bytes, 3);
    assert!(ctx.local("/uploads/bundle/nested").is_dir());
    assert_eq!(
        scan_folder
            .files
            .iter()
            .map(|f| f.rel_name.as_str())
            .collect::<Vec<_>>(),
        vec!["a.txt", "nested/b.txt"]
    );

    drop(sftp);
    ctx.shutdown().await;
}

#[tokio::test]
async fn transfer_service_runs_serial_queue_and_emits_completion() {
    let ctx = setup("service").await;
    let mut service = TransferService::new(Some(ctx.log.clone())).expect("transfer service");
    let rx = ctx
        .ssh
        .open_transfer_sftp(Duration::from_secs(10))
        .expect("channel request");
    service.open_channel(ctx.profile_id.clone(), rx);

    let src_dir = ctx.dir.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let first = src_dir.join("first.bin");
    let second = src_dir.join("second.bin");
    let a = pattern(200 * 1024, 3);
    let b = pattern(50 * 1024, 5);
    fs::write(&first, &a).unwrap();
    fs::write(&second, &b).unwrap();
    service.enqueue_uploads(
        vec![first, src_dir.join("missing.bin"), second],
        "/drop".to_string(),
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut upload_completed = false;
    let mut last_snapshot = None;
    let mut saw_missing_failed = false;
    loop {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for transfer service; last snapshot: {last_snapshot:?}"
        );
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                if snapshot
                    .tasks
                    .iter()
                    .any(|task| task.status == TransferStatus::Failed && task.name == "missing.bin")
                {
                    saw_missing_failed = true;
                }
                let all_finished = snapshot.tasks.len() == 3
                    && snapshot.tasks.iter().all(|task| task.status.is_finished());
                last_snapshot = Some(snapshot);
                if all_finished {
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => upload_completed = true,
            None => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    assert!(saw_missing_failed, "missing local file should fail");
    assert!(
        upload_completed,
        "upload completion event should be emitted"
    );
    assert_eq!(fs::read(ctx.local("/drop/first.bin")).unwrap(), a);
    assert_eq!(fs::read(ctx.local("/drop/second.bin")).unwrap(), b);

    // Conflict resolution through the worker: re-upload first.bin, answer
    // Rename with apply_to_all, and expect `first (1).bin`.
    service.enqueue_uploads(vec![src_dir.join("first.bin")], "/drop".to_string());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut resolved = false;
    loop {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for conflict"
        );
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                if let Some(prompt) = snapshot.pending_conflict.clone() {
                    service.resolve_conflict(
                        prompt.root_id,
                        prompt.item_id,
                        ConflictChoice::Rename,
                        true,
                    );
                    resolved = true;
                } else if resolved
                    && snapshot
                        .tasks
                        .iter()
                        .any(|task| task.name == "first.bin" && task.status == TransferStatus::Done)
                {
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => {}
            None => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    assert_eq!(fs::read(ctx.local("/drop/first (1).bin")).unwrap(), a);

    drop(service);
    ctx.shutdown().await;
}

#[tokio::test]
async fn transfer_service_downloads_nested_folders() {
    let ctx = setup("download-folder").await;
    let mut service = TransferService::new(Some(ctx.log.clone())).expect("transfer service");
    let rx = ctx
        .ssh
        .open_transfer_sftp(Duration::from_secs(10))
        .expect("channel request");
    service.open_channel(ctx.profile_id.clone(), rx);

    let remote_dir = ctx.local("/folders/site");
    fs::create_dir_all(remote_dir.join("nested/.git/objects")).unwrap();
    fs::create_dir_all(remote_dir.join("empty")).unwrap();
    fs::write(remote_dir.join("index.html"), b"hello").unwrap();
    fs::write(remote_dir.join("nested/b.txt"), b"nested").unwrap();
    fs::write(
        remote_dir.join("nested/.git/objects/ab1234"),
        b"object-data",
    )
    .unwrap();

    let local_dir = ctx.dir.path().join("downloads");
    fs::create_dir_all(&local_dir).unwrap();
    fs::write(ctx.local("/folders/first.png"), pattern(120 * 1024, 9)).unwrap();
    service.enqueue_downloads(
        vec![
            "/folders/first.png".to_string(),
            "/folders/site".to_string(),
        ],
        local_dir.clone(),
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut last_snapshot = None;
    loop {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for folder download; last snapshot: {last_snapshot:?}"
        );
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                let done = snapshot.tasks.len() == 2
                    && snapshot
                        .tasks
                        .iter()
                        .all(|task| task.status == TransferStatus::Done);
                last_snapshot = Some(snapshot);
                if done {
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => {}
            None => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    let base = local_dir.join("site");
    assert_eq!(fs::read(base.join("index.html")).unwrap(), b"hello");
    assert_eq!(fs::read(base.join("nested/b.txt")).unwrap(), b"nested");
    assert_eq!(
        fs::read(base.join("nested/.git/objects/ab1234")).unwrap(),
        b"object-data"
    );
    assert!(base.join("empty").is_dir());

    drop(service);
    ctx.shutdown().await;
}

#[tokio::test]
async fn scan_download_reports_progress_and_sorts_files() {
    let mut ctx = setup("scan-progress").await;
    let sftp = open_transfer(&mut ctx).await;
    for dir_index in 0..24 {
        let dir = ctx.local(&format!("/tree/d{dir_index:02}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), pattern(100 + dir_index, 1)).unwrap();
        fs::write(dir.join("b.txt"), pattern(50 + dir_index, 2)).unwrap();
    }
    let target = ctx.dir.path().join("downloads");
    fs::create_dir_all(&target).unwrap();
    let mut progress: Vec<(usize, u64)> = Vec::new();
    let scan = scan_download_with_progress(&sftp, "/tree", &target, |items, bytes| {
        progress.push((items, bytes));
    })
    .await
    .unwrap();
    assert!(scan.is_folder);
    assert_eq!(scan.files.len(), 48);
    assert!(!progress.is_empty(), "scan should report progress");
    let expected_bytes: u64 = scan.files.iter().map(|file| file.size).sum();
    assert_eq!(scan.total_bytes, expected_bytes);
    assert_eq!(progress.last().copied(), Some((48, expected_bytes)));
    let names: Vec<&str> = scan
        .files
        .iter()
        .map(|file| file.rel_name.as_str())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    assert_eq!(names.first().copied(), Some("d00/a.txt"));
    assert!(!target.join("tree/d23/b.txt").is_dir());
    assert!(target.join("tree/d23").is_dir());
    drop(sftp);
    ctx.shutdown().await;
}

#[tokio::test]
async fn session_closed_fails_tasks_that_were_waiting_for_reconnect() {
    let ctx = setup("session-closed").await;
    let mut service = TransferService::new(Some(ctx.log.clone())).expect("transfer service");
    let target = ctx.dir.path().join("downloads");
    fs::create_dir_all(&target).unwrap();
    service.enqueue_downloads(vec!["/a.bin".to_string()], target);

    // Wait until the queued task has been snapshotted.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut status = None;
    while tokio::time::Instant::now() < deadline {
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                if let Some(task) = snapshot.tasks.first() {
                    status = Some(task.status.clone());
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => {}
            None => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    assert_eq!(status, Some(TransferStatus::Queued));

    service.session_lost();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut waiting = false;
    while tokio::time::Instant::now() < deadline {
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                if snapshot
                    .tasks
                    .first()
                    .is_some_and(|task| task.status == TransferStatus::WaitingReconnect)
                {
                    waiting = true;
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => {}
            None => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    assert!(
        waiting,
        "unexpected loss should park the task in waiting reconnect"
    );

    service.session_closed();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut failed = None;
    while tokio::time::Instant::now() < deadline {
        match service.try_recv_event() {
            Some(TransferEvent::Snapshot(snapshot)) => {
                if let Some(task) = snapshot.tasks.first()
                    && task.status == TransferStatus::Failed
                {
                    failed = Some(task.clone());
                    break;
                }
            }
            Some(TransferEvent::UploadCompleted { .. }) => {}
            None => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    let task = failed.expect("explicit close should fail the waiting task");
    let error = task.error.expect("failure error");
    assert_eq!(error.kind_name(), "connection_lost");
    assert!(task.note.is_none());

    drop(service);
    ctx.shutdown().await;
}
