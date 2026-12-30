//! SFTP service tests against the in-process russh test server on 127.0.0.1
//! (no external network, no real credentials, temporary directories only).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::*;
use crate::config::{ProfileId, system_clock};
use crate::logging::AppLog;
use crate::ssh::test_server::{self, ExecBehavior, ServerHandle, ServerState};
use crate::ssh::{
    ConnectAuth, ConnectCredential, ConnectRequest, Event, HostKeyDecision, SshService,
    SshServiceConfig,
};

const USER: &str = "rfm-sftp-test-user";
/// Test-only literal; not a real credential.
const PASSWORD: &str = "rfm-sftp-test-only-password";
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("rfm-sftp-test-{}-{tag}-{n}", std::process::id()));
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

struct Ctx {
    dir: TempDir,
    sftp_root: PathBuf,
    server: ServerHandle,
    state: Arc<ServerState>,
    ssh: SshService,
    fs: FsService,
    log_path: PathBuf,
}

impl Ctx {
    fn local(&self, remote: &str) -> PathBuf {
        let rel = remote.trim_start_matches('/');
        self.sftp_root.join(rel)
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    async fn shutdown(self) {
        self.server.stop().await;
    }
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

async fn recv_fs(fs: &mut FsService) -> FsEvent {
    match tokio::time::timeout(EVENT_TIMEOUT, fs.recv_event()).await {
        Ok(Some(event)) => event,
        Ok(None) => panic!("fs event channel closed"),
        Err(_) => panic!("timed out waiting for fs event"),
    }
}

async fn setup(tag: &str) -> Ctx {
    setup_inner(tag, None).await
}

/// Like [`setup`], but the SFTP service can open remote `exec` streams and
/// the test server answers exec requests with `behavior`.
async fn setup_exec(tag: &str, behavior: ExecBehavior) -> Ctx {
    setup_inner(tag, Some(behavior)).await
}

async fn setup_inner(tag: &str, exec_behavior: Option<ExecBehavior>) -> Ctx {
    let dir = TempDir::new(tag);
    let known_hosts = dir.path().join("known_hosts");
    let log_path = dir.path().join("logs").join("app.log");
    let sftp_root = dir.path().join("sftp-root");

    std::fs::create_dir_all(sftp_root.join("docs").join("sub")).unwrap();
    std::fs::create_dir_all(sftp_root.join("empty")).unwrap();
    std::fs::write(sftp_root.join("docs").join("readme.txt"), b"hello").unwrap();
    std::fs::write(sftp_root.join("docs").join("sub").join("note.txt"), b"hi").unwrap();
    std::fs::write(sftp_root.join("docs").join("中文 文件.txt"), b"unicode").unwrap();
    std::fs::write(sftp_root.join(".hidden"), b"h").unwrap();

    let host_key = test_server::generate_host_key();
    let state = Arc::new(ServerState::new(USER, PASSWORD, Vec::new()));
    if let Some(behavior) = exec_behavior {
        state.set_exec_behavior(behavior);
    }
    let server = test_server::start(host_key, state.clone(), sftp_root.clone())
        .await
        .expect("in-process test server");
    let port = server.port();

    let clock = system_clock();
    let mut ssh = SshService::new(
        SshServiceConfig::new(&known_hosts, Some(log_path.clone())).with_clock(clock.clone()),
    )
    .expect("ssh service");
    assert!(ssh.connect(ConnectRequest {
        profile_id: ProfileId::from_string("sftp-test"),
        host: "127.0.0.1".to_string(),
        port,
        username: USER.to_string(),
        auth: ConnectAuth::Password,
        credential: ConnectCredential::Password(PASSWORD.to_string()),
    }));
    recv_ssh(&mut ssh, |event| matches!(event, Event::HostKeyPrompt(_))).await;
    assert!(ssh.respond_host_key(HostKeyDecision::TrustAndSave));
    recv_ssh(&mut ssh, |event| matches!(event, Event::Connected(_))).await;

    let log = Some(AppLog::new(log_path.clone(), clock));
    let fs = if exec_behavior.is_some() {
        FsService::with_exec_opener(log, Arc::new(ssh.exec_handle())).expect("fs service")
    } else {
        FsService::new(log).expect("fs service")
    };
    let active = ssh.active_sftp().expect("active sftp after Connected");
    assert!(fs.attach(active));

    Ctx {
        dir,
        sftp_root,
        server,
        state,
        ssh,
        fs,
        log_path,
    }
}

#[tokio::test]
async fn lists_directory_with_metadata_and_kinds() {
    let mut ctx = setup("list").await;
    ctx.fs.send(FsCommand::ListDir {
        request_id: 1,
        path: "/docs".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    let FsEvent::Listed {
        request_id,
        path,
        entries,
    } = event
    else {
        panic!("expected Listed, got {event:?}");
    };
    assert_eq!(request_id, 1);
    assert_eq!(path, "/docs");
    assert_eq!(entries.len(), 3);

    let readme = entries.iter().find(|e| e.name == "readme.txt").unwrap();
    assert_eq!(readme.kind, EntryKind::File);
    assert_eq!(readme.path, "/docs/readme.txt");
    assert_eq!(readme.size, Some(5));
    assert!(readme.modified.is_some());
    assert!(readme.mode.is_some());
    assert_eq!(readme.enter_path(), None);
    assert!(readme.is_file());

    let sub = entries.iter().find(|e| e.name == "sub").unwrap();
    assert_eq!(sub.kind, EntryKind::Directory);
    assert_eq!(sub.path, "/docs/sub");
    assert_eq!(sub.size, None);
    assert_eq!(sub.enter_path(), Some("/docs/sub"));

    let unicode = entries.iter().find(|e| e.name == "中文 文件.txt").unwrap();
    assert_eq!(unicode.path, "/docs/中文 文件.txt");
    assert_eq!(unicode.size, Some(7));

    // Root listing includes dotfiles (hidden filtering is a UI concern).
    ctx.fs.send(FsCommand::ListDir {
        request_id: 2,
        path: "/../".to_string(),
    });
    let FsEvent::Listed { path, entries, .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected Listed for normalized root");
    };
    assert_eq!(path, "/");
    let hidden = entries.iter().find(|e| e.name == ".hidden").unwrap();
    assert!(is_hidden(&hidden.name));
    assert_eq!(hidden.kind, EntryKind::File);
    assert!(
        entries
            .iter()
            .any(|e| e.name == "docs" && e.kind == EntryKind::Directory)
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn list_missing_directory_reports_not_found() {
    let mut ctx = setup("list-missing").await;
    ctx.fs.send(FsCommand::ListDir {
        request_id: 7,
        path: "/docs/nope".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    let FsEvent::ListFailed {
        request_id,
        path,
        error,
    } = event
    else {
        panic!("expected ListFailed, got {event:?}");
    };
    assert_eq!(request_id, 7);
    assert_eq!(path, "/docs/nope");
    assert_eq!(error.kind(), FsErrorKind::NotFound);
    assert_eq!(error.user_message(), "文件或目录不存在");
    ctx.shutdown().await;
}

#[tokio::test]
async fn creates_folders_and_auto_numbers_duplicates() {
    let mut ctx = setup("mkdir").await;
    ctx.fs.send(FsCommand::CreateFolder {
        request_id: 10,
        parent: "/docs".to_string(),
        name: "新建文件夹".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    assert_eq!(
        event,
        FsEvent::FolderCreated {
            request_id: 10,
            parent: "/docs".to_string(),
            path: "/docs/新建文件夹".to_string(),
            name: "新建文件夹".to_string(),
        }
    );
    assert!(ctx.local("/docs/新建文件夹").is_dir());

    ctx.fs.send(FsCommand::CreateFolder {
        request_id: 11,
        parent: "/docs".to_string(),
        name: "新建文件夹".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    assert_eq!(
        event,
        FsEvent::FolderCreated {
            request_id: 11,
            parent: "/docs".to_string(),
            path: "/docs/新建文件夹 (2)".to_string(),
            name: "新建文件夹 (2)".to_string(),
        }
    );
    assert!(ctx.local("/docs/新建文件夹 (2)").is_dir());

    ctx.fs.send(FsCommand::CreateFolder {
        request_id: 12,
        parent: "/docs".to_string(),
        name: "bad/name".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    let FsEvent::FolderCreateFailed {
        request_id,
        requested_name,
        error,
        ..
    } = event
    else {
        panic!("expected FolderCreateFailed");
    };
    assert_eq!(request_id, 12);
    assert_eq!(requested_name, "bad/name");
    assert_eq!(error.kind(), FsErrorKind::InvalidName);

    ctx.fs.send(FsCommand::CreateFolder {
        request_id: 13,
        parent: "/missing".to_string(),
        name: "x".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    let FsEvent::FolderCreateFailed { error, .. } = event else {
        panic!("expected FolderCreateFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotFound);
    ctx.shutdown().await;
}

#[tokio::test]
async fn creates_empty_files_without_truncating_and_auto_numbers_duplicates() {
    let mut ctx = setup("touch").await;
    ctx.fs.send(FsCommand::CreateFile {
        request_id: 30,
        parent: "/docs".to_string(),
        name: "新建文件".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::FileCreated {
            request_id: 30,
            parent: "/docs".to_string(),
            path: "/docs/新建文件".to_string(),
            name: "新建文件".to_string(),
        }
    );
    let created = ctx.local("/docs/新建文件");
    assert!(created.is_file());
    assert_eq!(std::fs::metadata(&created).unwrap().len(), 0);

    ctx.fs.send(FsCommand::CreateFile {
        request_id: 31,
        parent: "/docs".to_string(),
        name: "新建文件".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::FileCreated {
            request_id: 31,
            parent: "/docs".to_string(),
            path: "/docs/新建文件 (2)".to_string(),
            name: "新建文件 (2)".to_string(),
        }
    );
    assert!(ctx.local("/docs/新建文件 (2)").is_file());

    // An existing non-empty file is never truncated; a suffixed sibling is created instead.
    ctx.fs.send(FsCommand::CreateFile {
        request_id: 32,
        parent: "/docs".to_string(),
        name: "readme.txt".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::FileCreated {
            request_id: 32,
            parent: "/docs".to_string(),
            path: "/docs/readme.txt (2)".to_string(),
            name: "readme.txt (2)".to_string(),
        }
    );
    assert_eq!(
        std::fs::read(ctx.local("/docs/readme.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(
        std::fs::metadata(ctx.local("/docs/readme.txt (2)"))
            .unwrap()
            .len(),
        0
    );

    // An existing directory with the same name is skipped as well.
    ctx.fs.send(FsCommand::CreateFile {
        request_id: 33,
        parent: "/docs".to_string(),
        name: "sub".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::FileCreated {
            request_id: 33,
            parent: "/docs".to_string(),
            path: "/docs/sub (2)".to_string(),
            name: "sub (2)".to_string(),
        }
    );
    assert!(ctx.local("/docs/sub").is_dir());

    ctx.fs.send(FsCommand::CreateFile {
        request_id: 34,
        parent: "/docs".to_string(),
        name: "bad/name".to_string(),
    });
    let FsEvent::FileCreateFailed {
        request_id,
        requested_name,
        error,
        ..
    } = recv_fs(&mut ctx.fs).await
    else {
        panic!("expected FileCreateFailed");
    };
    assert_eq!(request_id, 34);
    assert_eq!(requested_name, "bad/name");
    assert_eq!(error.kind(), FsErrorKind::InvalidName);

    ctx.fs.send(FsCommand::CreateFile {
        request_id: 35,
        parent: "/missing".to_string(),
        name: "x".to_string(),
    });
    let FsEvent::FileCreateFailed { error, .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected FileCreateFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotFound);
    ctx.shutdown().await;
}

#[tokio::test]
async fn renames_and_rejects_conflicts() {
    let mut ctx = setup("rename").await;
    ctx.fs.send(FsCommand::Rename {
        request_id: 20,
        from: "/docs/readme.txt".to_string(),
        to: "/docs/guide.txt".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::Renamed {
            request_id: 20,
            from: "/docs/readme.txt".to_string(),
            to: "/docs/guide.txt".to_string(),
        }
    );
    assert!(ctx.local("/docs/guide.txt").is_file());
    assert!(!ctx.local("/docs/readme.txt").exists());

    ctx.fs.send(FsCommand::Rename {
        request_id: 21,
        from: "/docs/guide.txt".to_string(),
        to: "/docs/sub/note.txt".to_string(),
    });
    let event = recv_fs(&mut ctx.fs).await;
    let FsEvent::RenameFailed {
        request_id, error, ..
    } = event
    else {
        panic!("expected RenameFailed");
    };
    assert_eq!(request_id, 21);
    assert_eq!(error.kind(), FsErrorKind::AlreadyExists);
    assert_eq!(error.user_message(), "已存在同名项目");
    assert!(ctx.local("/docs/guide.txt").is_file());
    assert!(ctx.local("/docs/sub/note.txt").is_file());

    ctx.fs.send(FsCommand::Rename {
        request_id: 22,
        from: "/docs/missing.txt".to_string(),
        to: "/docs/x.txt".to_string(),
    });
    let FsEvent::RenameFailed { error, .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected RenameFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotFound);

    ctx.fs.send(FsCommand::Rename {
        request_id: 23,
        from: "/".to_string(),
        to: "/x".to_string(),
    });
    let FsEvent::RenameFailed { error, .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected RenameFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::InvalidPath);

    // Same path is a harmless no-op.
    ctx.fs.send(FsCommand::Rename {
        request_id: 24,
        from: "/docs/guide.txt".to_string(),
        to: "/docs/guide.txt".to_string(),
    });
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::Renamed {
            request_id: 24,
            from: "/docs/guide.txt".to_string(),
            to: "/docs/guide.txt".to_string(),
        }
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn deletes_recursively_and_reports_partial_failures() {
    let mut ctx = setup("delete").await;
    ctx.fs.send(FsCommand::Delete {
        request_id: 30,
        paths: vec![
            "/docs/sub".to_string(),
            "/docs/missing.txt".to_string(),
            "/docs/readme.txt".to_string(),
            "/empty".to_string(),
        ],
    });
    let mut items: Vec<(String, Result<(), FsError>)> = Vec::new();
    loop {
        match recv_fs(&mut ctx.fs).await {
            FsEvent::DeleteItem {
                request_id,
                path,
                result,
            } => {
                assert_eq!(request_id, 30);
                items.push((path, result));
            }
            FsEvent::DeleteFinished { request_id } => {
                assert_eq!(request_id, 30);
                break;
            }
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(items.len(), 4);
    let find = |path: &str| items.iter().find(|(p, _)| p == path).unwrap().1.clone();
    assert_eq!(find("/docs/sub"), Ok(()));
    assert_eq!(find("/docs/readme.txt"), Ok(()));
    assert_eq!(find("/empty"), Ok(()));
    assert_eq!(
        find("/docs/missing.txt").unwrap_err().kind(),
        FsErrorKind::NotFound
    );
    assert!(!ctx.local("/docs/sub").exists());
    assert!(!ctx.local("/docs/readme.txt").exists());
    assert!(!ctx.local("/empty").exists());
    assert!(ctx.local("/docs/中文 文件.txt").is_file());

    ctx.fs.send(FsCommand::Delete {
        request_id: 31,
        paths: vec!["/".to_string()],
    });
    let FsEvent::DeleteItem { path, result, .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected DeleteItem");
    };
    assert_eq!(path, "/");
    assert_eq!(result.unwrap_err().kind(), FsErrorKind::InvalidPath);
    assert_eq!(
        recv_fs(&mut ctx.fs).await,
        FsEvent::DeleteFinished { request_id: 31 }
    );
    assert!(ctx.local("/docs").is_dir());
    ctx.shutdown().await;
}

#[tokio::test]
async fn operations_without_session_fail_fast_and_detach_clears_session() {
    let ctx = setup("detach").await;
    let mut fs = FsService::new(None).expect("fs service");
    fs.send(FsCommand::ListDir {
        request_id: 40,
        path: "/".to_string(),
    });
    let FsEvent::ListFailed { error, .. } = recv_fs(&mut fs).await else {
        panic!("expected ListFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotConnected);
    assert_eq!(error.user_message(), "连接已断开");

    fs.send(FsCommand::CreateFolder {
        request_id: 41,
        parent: "/".to_string(),
        name: "x".to_string(),
    });
    let FsEvent::FolderCreateFailed { error, .. } = recv_fs(&mut fs).await else {
        panic!("expected FolderCreateFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotConnected);

    fs.send(FsCommand::CreateFile {
        request_id: 44,
        parent: "/".to_string(),
        name: "x".to_string(),
    });
    let FsEvent::FileCreateFailed { error, .. } = recv_fs(&mut fs).await else {
        panic!("expected FileCreateFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotConnected);

    fs.send(FsCommand::Rename {
        request_id: 42,
        from: "/a".to_string(),
        to: "/b".to_string(),
    });
    let FsEvent::RenameFailed { error, .. } = recv_fs(&mut fs).await else {
        panic!("expected RenameFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotConnected);

    fs.send(FsCommand::Delete {
        request_id: 43,
        paths: vec!["/a".to_string(), "/b".to_string()],
    });
    for _ in 0..2 {
        let FsEvent::DeleteItem { result, .. } = recv_fs(&mut fs).await else {
            panic!("expected DeleteItem");
        };
        assert_eq!(result.unwrap_err().kind(), FsErrorKind::NotConnected);
    }
    assert_eq!(
        recv_fs(&mut fs).await,
        FsEvent::DeleteFinished { request_id: 43 }
    );

    // Attach then detach: later commands fail fast again.
    assert!(fs.attach(ctx.ssh.active_sftp().unwrap()));
    assert!(fs.detach());
    fs.send(FsCommand::ListDir {
        request_id: 44,
        path: "/".to_string(),
    });
    let FsEvent::ListFailed { error, .. } = recv_fs(&mut fs).await else {
        panic!("expected ListFailed");
    };
    assert_eq!(error.kind(), FsErrorKind::NotConnected);
    ctx.shutdown().await;
}

#[tokio::test]
async fn failures_are_logged_without_credentials() {
    let mut ctx = setup("log").await;
    ctx.fs.send(FsCommand::ListDir {
        request_id: 50,
        path: "/docs/nope".to_string(),
    });
    let FsEvent::ListFailed { .. } = recv_fs(&mut ctx.fs).await else {
        panic!("expected ListFailed");
    };
    let log = ctx.log_text();
    assert!(
        log.contains("[fs] event=op_failed op=list_dir path=/docs/nope kind=not_found"),
        "log was: {log}"
    );
    assert!(!log.contains(PASSWORD), "password must never be logged");
    ctx.shutdown().await;
}

// ---------------------------------------------------------------------------
// Recursive search
// ---------------------------------------------------------------------------

fn try_symlink_dir(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

struct CollectedSearch {
    hits: Arc<[SearchHit]>,
    matched: usize,
    scanned: usize,
    truncated: bool,
    snapshots: usize,
}

async fn collect_search(fs: &mut FsService, request_id: u64) -> CollectedSearch {
    let mut last = CollectedSearch {
        hits: Arc::from(Vec::new()),
        matched: 0,
        scanned: 0,
        truncated: false,
        snapshots: 0,
    };
    loop {
        match recv_fs(fs).await {
            FsEvent::SearchSnapshot {
                request_id: id,
                hits,
                matched,
                scanned,
                truncated,
            } => {
                assert_eq!(id, request_id);
                last.hits = hits;
                last.matched = matched;
                last.scanned = scanned;
                last.truncated = truncated;
                last.snapshots += 1;
            }
            FsEvent::SearchFinished {
                request_id: id,
                matched,
                scanned,
                truncated,
            } => {
                assert_eq!(id, request_id);
                last.matched = matched;
                last.scanned = scanned;
                last.truncated |= truncated;
                return last;
            }
            other => panic!("unexpected event while waiting for search: {other:?}"),
        }
    }
}

fn sorted_paths(hits: &[SearchHit]) -> Vec<String> {
    let mut paths: Vec<String> = hits.iter().map(|hit| hit.entry.path.clone()).collect();
    paths.sort();
    paths
}

fn exec_command_lines(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|line| line.contains("event=exec_command"))
        .collect()
}

#[tokio::test]
async fn recursive_search_filters_skips_hidden_and_symlink_loops_and_reports_progress() {
    let mut ctx = setup("search").await;
    let root = ctx.sftp_root.clone();
    std::fs::create_dir_all(root.join("docs/sub/deep")).unwrap();
    std::fs::write(root.join("docs/sub/deep/target.txt"), b"x").unwrap();
    std::fs::write(root.join("docs/.hidden.txt"), b"x").unwrap();
    std::fs::create_dir_all(root.join("docs/.hidden_dir")).unwrap();
    std::fs::write(root.join("docs/.hidden_dir/secret.txt"), b"x").unwrap();
    let linked = try_symlink_dir(&root.join("docs/sub"), &root.join("docs/sub/loop"));

    ctx.fs.send(FsCommand::StartSearch {
        request_id: 100,
        root: "/docs".to_string(),
        show_hidden: false,
        query: "txt".to_string(),
    });
    let result = collect_search(&mut ctx.fs, 100).await;
    assert!(!result.truncated);
    assert_eq!(result.matched, 4);
    let expected_scanned = if linked { 7 } else { 6 };
    assert_eq!(result.scanned, expected_scanned);
    assert_eq!(
        sorted_paths(&result.hits),
        vec![
            "/docs/readme.txt".to_string(),
            "/docs/sub/deep/target.txt".to_string(),
            "/docs/sub/note.txt".to_string(),
            "/docs/中文 文件.txt".to_string(),
        ]
    );
    let readme = result
        .hits
        .iter()
        .find(|h| h.entry.name == "readme.txt")
        .unwrap();
    assert_eq!(readme.relative_dir, "");
    let deep = result
        .hits
        .iter()
        .find(|h| h.entry.name == "target.txt")
        .unwrap();
    assert_eq!(deep.relative_dir, "sub/deep");
    assert_eq!(deep.entry.path, "/docs/sub/deep/target.txt");
    assert!(deep.entry.kind == EntryKind::File);
    // Symlink directories are entries but never followed (no loop); names not
    // matching the query never enter the snapshot.
    if linked {
        assert!(result.hits.iter().all(|h| !h.entry.path.contains("/loop")));
    }
    let log = ctx.log_text();
    assert!(log.contains("event=search_finished"), "log was: {log}");
    assert!(log.contains("engine=sftp"), "log was: {log}");
    assert!(
        log.contains(&format!("scanned={expected_scanned}")),
        "log was: {log}"
    );
    assert!(log.contains("matched=4"), "log was: {log}");
    assert!(log.contains("truncated=0"), "log was: {log}");
    assert!(!log.contains("max_results"), "log was: {log}");
    assert!(!log.contains(PASSWORD));

    // Hidden entries (files and directories) are included when show_hidden
    // is on; non-matching directory names are still descended.
    ctx.fs.send(FsCommand::StartSearch {
        request_id: 101,
        root: "/docs".to_string(),
        show_hidden: true,
        query: "txt".to_string(),
    });
    let result = collect_search(&mut ctx.fs, 101).await;
    assert!(!result.truncated);
    assert_eq!(result.matched, 6);
    assert_eq!(result.scanned, if linked { 10 } else { 9 });
    let paths = sorted_paths(&result.hits);
    assert!(paths.contains(&"/docs/.hidden.txt".to_string()));
    assert!(paths.contains(&"/docs/.hidden_dir/secret.txt".to_string()));
    assert!(paths.contains(&"/docs/readme.txt".to_string()));
    assert!(paths.contains(&"/docs/sub/note.txt".to_string()));
    ctx.shutdown().await;
}

#[tokio::test]
async fn recursive_search_filters_unicode_and_case_insensitively() {
    let ctx = setup("search-unicode").await;
    let root = ctx.sftp_root.join("docs");
    std::fs::write(root.join("README.MD"), b"x").unwrap();
    std::fs::write(root.join("übung.txt"), b"x").unwrap();
    let sftp = ctx.ssh.active_sftp().unwrap().sftp;

    async fn scan_names(
        sftp: &Arc<russh_sftp::client::SftpSession>,
        query: &str,
    ) -> (Vec<String>, usize) {
        let (_tx, mut rx) = tokio::sync::watch::channel(false);
        let mut last = Vec::new();
        let summary = super::search::scan_recursive(
            Arc::clone(sftp),
            "/docs",
            query,
            SearchOptions::new(false),
            &mut rx,
            |snapshot| last = snapshot.hits.iter().map(|h| h.entry.name.clone()).collect(),
        )
        .await
        .expect("scan");
        (last, summary.matched)
    }

    let (names, matched) = scan_names(&sftp, "read").await;
    assert!(names.contains(&"README.MD".to_string()));
    assert!(names.contains(&"readme.txt".to_string()));
    assert!(!names.contains(&"sub".to_string()));
    assert_eq!(names.len(), matched);

    let (names, matched) = scan_names(&sftp, "ÜBUNG").await;
    assert_eq!(names, vec!["übung.txt".to_string()]);
    assert_eq!(matched, 1);
    let (names, matched) = scan_names(&sftp, "文件").await;
    assert_eq!(names, vec!["中文 文件.txt".to_string()]);
    assert_eq!(matched, 1);
    ctx.shutdown().await;
}

#[tokio::test]
async fn recursive_search_enforces_sftp_limits_without_entry_cap() {
    let ctx = setup("search-limits").await;
    let root = ctx.sftp_root.join("lim");
    std::fs::create_dir_all(root.join("d1/deep/more")).unwrap();
    std::fs::create_dir_all(root.join("d2")).unwrap();
    std::fs::create_dir_all(root.join("d3")).unwrap();
    std::fs::write(root.join("a.txt"), b"a").unwrap();
    std::fs::write(root.join("d1/f1.txt"), b"a").unwrap();
    std::fs::write(root.join("d1/deep/f2.txt"), b"a").unwrap();
    std::fs::write(root.join("d1/deep/more/f3.txt"), b"a").unwrap();
    std::fs::write(root.join("d2/g.txt"), b"a").unwrap();
    std::fs::write(root.join("d3/h.txt"), b"a").unwrap();
    let sftp = ctx.ssh.active_sftp().unwrap().sftp;

    async fn scan(
        sftp: &Arc<russh_sftp::client::SftpSession>,
        query: &str,
        limits: SearchLimits,
    ) -> (Vec<SearchHit>, super::search::ScanSummary) {
        let (_tx, mut rx) = tokio::sync::watch::channel(false);
        let mut hits: Vec<SearchHit> = Vec::new();
        let summary = super::search::scan_recursive(
            Arc::clone(sftp),
            "/lim",
            query,
            SearchOptions {
                show_hidden: false,
                limits,
            },
            &mut rx,
            |snapshot| hits = snapshot.hits.to_vec(),
        )
        .await
        .expect("scan");
        (hits, summary)
    }

    // Depth limit: scan /lim and its direct subdirectories, but not deeper.
    // Only names matching the query are returned.
    let (hits, summary) = scan(
        &sftp,
        "f",
        SearchLimits {
            max_depth: 1,
            max_dirs: 100,
        },
    )
    .await;
    assert!(!summary.cancelled);
    assert!(
        summary.truncated,
        "subdirectories below max_depth mark truncation"
    );
    assert_eq!(summary.scanned, 8);
    assert_eq!(summary.matched, 1);
    let names: Vec<&str> = hits.iter().map(|h| h.entry.name.as_str()).collect();
    assert_eq!(names, vec!["f1.txt"]);

    // Directory limit: only the root and one subdirectory are read; the
    // remaining queued directories mark truncation.
    let (hits, summary) = scan(
        &sftp,
        "f",
        SearchLimits {
            max_depth: 12,
            max_dirs: 2,
        },
    )
    .await;
    assert!(summary.truncated);
    assert_eq!(summary.scanned, 6);
    assert_eq!(summary.matched, 1);
    assert_eq!(sorted_paths(&hits), vec!["/lim/d1/f1.txt".to_string()]);

    // Default limits cover every matching file with no entry-count cap.
    let (hits, summary) = scan(&sftp, "t", SearchLimits::default()).await;
    assert!(!summary.truncated);
    assert_eq!(summary.matched, 6);
    assert_eq!(hits.len(), 6);
    assert_eq!(summary.scanned, 11);

    assert_eq!(MAX_SEARCH_DEPTH, 12);
    assert_eq!(MAX_SEARCH_DIRS, 1000);
    ctx.shutdown().await;
}

#[tokio::test]
async fn recursive_search_fails_without_session_or_when_root_is_missing() {
    let mut fs = FsService::new(None).expect("fs service");
    fs.send(FsCommand::StartSearch {
        request_id: 1,
        root: "/docs/".to_string(),
        show_hidden: false,
        query: "txt".to_string(),
    });
    let FsEvent::SearchFailed {
        request_id,
        root,
        error,
    } = recv_fs(&mut fs).await
    else {
        panic!("expected SearchFailed");
    };
    assert_eq!(request_id, 1);
    assert_eq!(root, "/docs");
    assert_eq!(error.kind(), FsErrorKind::NotConnected);

    let mut ctx = setup("search-missing").await;
    ctx.fs.send(FsCommand::StartSearch {
        request_id: 2,
        root: "/missing".to_string(),
        show_hidden: false,
        query: "txt".to_string(),
    });
    let FsEvent::SearchFailed {
        request_id,
        root,
        error,
    } = recv_fs(&mut ctx.fs).await
    else {
        panic!("expected SearchFailed");
    };
    assert_eq!(request_id, 2);
    assert_eq!(root, "/missing");
    assert_eq!(error.kind(), FsErrorKind::NotFound);
    ctx.shutdown().await;
}

#[tokio::test]
async fn recursive_search_cancel_stops_the_scan() {
    let ctx = setup("search-cancel").await;
    let root = ctx.sftp_root.join("many");
    for dir in 0..80 {
        let path = root.join(format!("dir-{dir:03}"));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("file.txt"), b"x").unwrap();
    }
    let sftp = ctx.ssh.active_sftp().unwrap().sftp;

    // Pre-cancelled token: the scan returns immediately without snapshots.
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    tx.send(true).unwrap();
    let mut snapshots = 0usize;
    let summary = super::search::scan_recursive(
        Arc::clone(&sftp),
        "/many",
        "file",
        SearchOptions::new(false),
        &mut rx,
        |_| snapshots += 1,
    )
    .await
    .expect("scan");
    assert!(summary.cancelled);
    assert_eq!(summary.scanned, 0);
    assert_eq!(snapshots, 0);

    // Cancelling the service command suppresses SearchFinished.
    let mut fs = FsService::new(None).expect("fs service");
    assert!(fs.attach(ctx.ssh.active_sftp().unwrap()));
    fs.send(FsCommand::StartSearch {
        request_id: 7,
        root: "/many".to_string(),
        show_hidden: false,
        query: "file".to_string(),
    });
    fs.send(FsCommand::CancelSearch { request_id: 7 });
    let deadline = tokio::time::Instant::now() + Duration::from_millis(700);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, fs.recv_event()).await {
            Ok(Some(FsEvent::SearchFinished { .. })) => {
                panic!("cancelled search must not send SearchFinished")
            }
            Ok(Some(FsEvent::SearchFailed { .. })) => panic!("search must not fail"),
            Ok(Some(_)) => continue,
            Ok(None) => panic!("fs event channel closed"),
            Err(_) => break,
        }
    }
    // A stale CancelSearch for another id is harmless.
    fs.send(FsCommand::CancelSearch { request_id: 99 });
    fs.send(FsCommand::ListDir {
        request_id: 8,
        path: "/docs".to_string(),
    });
    let FsEvent::Listed { request_id, .. } = recv_fs(&mut fs).await else {
        panic!("expected Listed after cancel");
    };
    assert_eq!(request_id, 8);
    ctx.shutdown().await;
}

// ---------------------------------------------------------------------------
// Recursive search: server-side exec engine
// ---------------------------------------------------------------------------

/// Paths in the fixture `/docs` matching query `txt` (hidden excluded).
fn expected_docs_paths() -> Vec<String> {
    vec![
        "/docs/readme.txt".to_string(),
        "/docs/sub/note.txt".to_string(),
        "/docs/中文 文件.txt".to_string(),
    ]
}

async fn start_and_collect(
    ctx: &mut Ctx,
    request_id: u64,
    root: &str,
    show_hidden: bool,
    query: &str,
) -> CollectedSearch {
    ctx.fs.send(FsCommand::StartSearch {
        request_id,
        root: root.to_string(),
        show_hidden,
        query: query.to_string(),
    });
    collect_search(&mut ctx.fs, request_id).await
}

async fn wait_for_early_close(state: &Arc<ServerState>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while state.exec_early_closes() == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn exec_search_streams_filtered_entries_attributes_and_caches_gnu_find() {
    let mut ctx = setup_exec("exec-search", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.clone();
    std::fs::create_dir_all(root.join("docs/.hidden_dir")).unwrap();
    std::fs::write(root.join("docs/.hidden_dir/secret.txt"), b"x").unwrap();
    std::fs::write(root.join("docs/.secret"), b"x").unwrap();
    // Split the stream into tiny chunks so records cross chunk boundaries.
    ctx.state.set_exec_streaming(5, Duration::ZERO);

    let result = start_and_collect(&mut ctx, 10, "/docs", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(result.scanned, 4);
    assert_eq!(result.matched, 3);
    assert_eq!(result.hits.len(), 3);
    assert_eq!(sorted_paths(&result.hits), expected_docs_paths());

    let readme = result
        .hits
        .iter()
        .find(|h| h.entry.name == "readme.txt")
        .unwrap();
    assert_eq!(readme.relative_dir, "");
    assert_eq!(readme.entry.path, "/docs/readme.txt");
    assert_eq!(readme.entry.kind, EntryKind::File);
    assert_eq!(readme.entry.size, Some(5));
    assert!(readme.entry.modified.is_some());
    assert!(readme.entry.mode.is_some());

    let note = result
        .hits
        .iter()
        .find(|h| h.entry.name == "note.txt")
        .unwrap();
    assert_eq!(note.relative_dir, "sub");
    assert_eq!(note.entry.path, "/docs/sub/note.txt");

    assert_eq!(ctx.state.exec_requests(), 2);
    assert_eq!(ctx.state.exec_find_requests(), 1);
    let log = ctx.log_text();
    assert!(
        log.contains("event=search_finished engine=exec"),
        "log: {log}"
    );
    assert!(log.contains("scanned=4"), "log: {log}");
    assert!(log.contains("matched=3"), "log: {log}");
    assert!(log.contains("truncated=0"), "log: {log}");
    assert!(!log.contains("max_results"), "log: {log}");
    assert!(log.contains("event=exec_probe"), "log: {log}");
    assert!(
        log.contains("[INFO] [exec] event=exec_command command=\"find --version 2>/dev/null\""),
        "log: {log}"
    );
    let commands = exec_command_lines(&log);
    assert_eq!(commands.len(), 2, "log: {log}");
    assert!(
        commands[1].contains("event=exec_command command=\"printf "),
        "log: {log}"
    );
    assert!(commands[1].contains("-iname '*txt*'"), "log: {log}");
    assert!(commands[1].contains("find '/docs'"), "log: {log}");
    assert!(!log.contains(PASSWORD));

    // show_hidden includes hidden matches; the cached GnuFind capability
    // skips the probe.
    let result = start_and_collect(&mut ctx, 11, "/docs", true, "secret").await;
    assert!(!result.truncated);
    assert_eq!(result.scanned, 7);
    assert_eq!(result.matched, 2);
    assert_eq!(
        sorted_paths(&result.hits),
        vec![
            "/docs/.hidden_dir/secret.txt".to_string(),
            "/docs/.secret".to_string(),
        ]
    );
    assert_eq!(ctx.state.exec_requests(), 3);
    assert_eq!(ctx.state.exec_find_requests(), 2);
    let log = ctx.log_text();
    let commands = exec_command_lines(&log);
    assert_eq!(commands.len(), 3, "log: {log}");
    assert!(
        commands[2].contains("find '/docs' -mindepth 1")
            && commands[2].contains("-iname '*secret*'"),
        "log: {log}"
    );
    assert!(!commands[2].contains("-prune"), "log: {log}");
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_empty_result_completes_normally() {
    let mut ctx = setup_exec("exec-empty", ExecBehavior::GnuFind).await;
    let result = start_and_collect(&mut ctx, 1, "/docs", false, "no-such-name").await;
    assert!(!result.truncated);
    assert_eq!(result.matched, 0);
    assert_eq!(result.scanned, 4);
    assert!(result.hits.is_empty());
    assert_eq!(result.snapshots, 1, "forced final empty snapshot");
    let log = ctx.log_text();
    assert!(
        log.contains("event=search_finished engine=exec"),
        "log: {log}"
    );
    assert!(log.contains("matched=0"), "log: {log}");
    assert!(log.contains("truncated=0"), "log: {log}");

    // Empty directory with no matches is also a normal empty result.
    let result = start_and_collect(&mut ctx, 2, "/empty", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(result.matched, 0);
    assert_eq!(result.scanned, 0);
    assert!(result.hits.is_empty());
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_filters_special_queries_safely() {
    let mut ctx = setup_exec("exec-special", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.join("special");
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(root.join("quote's $HOME.txt"), b"x").unwrap();
    std::fs::write(root.join("semi;colon `cmd`.txt"), b"x").unwrap();
    std::fs::write(root.join("br[ack]et.txt"), b"x").unwrap();
    std::fs::write(root.join("nested/readme.txt"), b"x").unwrap();
    std::fs::write(root.join("axb.txt"), b"x").unwrap();

    let result = start_and_collect(&mut ctx, 1, "/special", false, "quote's $HOME").await;
    assert!(!result.truncated);
    assert_eq!(
        sorted_paths(&result.hits),
        vec!["/special/quote's $HOME.txt".to_string()]
    );

    let result = start_and_collect(&mut ctx, 2, "/special", false, "semi;colon `cmd`").await;
    assert_eq!(
        sorted_paths(&result.hits),
        vec!["/special/semi;colon `cmd`.txt".to_string()]
    );

    let result = start_and_collect(&mut ctx, 3, "/special", false, "br[ack]et").await;
    assert_eq!(
        sorted_paths(&result.hits),
        vec!["/special/br[ack]et.txt".to_string()]
    );

    // `*` and `?` in the query are escaped glob literals, never wildcards:
    // neither matches axb.txt or other names.
    let result = start_and_collect(&mut ctx, 4, "/special", false, "a*b").await;
    assert_eq!(result.matched, 0);
    assert!(result.hits.is_empty());
    let result = start_and_collect(&mut ctx, 5, "/special", false, "a?b").await;
    assert_eq!(result.matched, 0);
    assert!(result.hits.is_empty());

    // Nested matches report their relative directory.
    let result = start_and_collect(&mut ctx, 6, "/special", false, "readme").await;
    assert_eq!(result.matched, 1);
    assert_eq!(result.hits[0].relative_dir, "nested");
    assert_eq!(result.hits[0].entry.path, "/special/nested/readme.txt");

    // Every actual exec call (probe + six search commands) is logged as one
    // raw_event line under the `exec` module, with shell-quoted values escaped.
    let log = ctx.log_text();
    let commands = exec_command_lines(&log);
    assert_eq!(commands.len(), 7, "log: {log}");
    assert!(
        commands
            .iter()
            .any(|line| line.contains(r"-iname '*quote'\\''s $HOME*'")),
        "log: {log}"
    );
    assert!(
        commands
            .iter()
            .any(|line| line.contains("-iname '*semi;colon `cmd`*'")),
        "log: {log}"
    );
    assert!(!log.contains(PASSWORD));
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_falls_back_to_sftp_and_caches_unsupported() {
    for (behavior, expect_fallback_log) in [
        (ExecBehavior::NonGnuFind, false),
        (ExecBehavior::RejectExec, false),
        (ExecBehavior::FindExit127, true),
        (ExecBehavior::FindInvalidFirst, true),
    ] {
        let mut ctx = setup_exec("exec-fallback", behavior).await;
        let result = start_and_collect(&mut ctx, 1, "/docs", false, "txt").await;
        assert!(!result.truncated, "{behavior:?}");
        assert_eq!(result.matched, 3, "{behavior:?}");
        assert_eq!(
            sorted_paths(&result.hits),
            expected_docs_paths(),
            "{behavior:?}"
        );

        let log = ctx.log_text();
        assert!(log.contains("engine=sftp"), "{behavior:?} log: {log}");
        assert!(log.contains("event=exec_probe"), "{behavior:?} log: {log}");
        assert!(log.contains("matched=3"), "{behavior:?} log: {log}");
        let expected_commands = match behavior {
            ExecBehavior::NonGnuFind | ExecBehavior::RejectExec => 1,
            _ => 2,
        };
        assert_eq!(
            exec_command_lines(&log).len(),
            expected_commands,
            "{behavior:?} log: {log}"
        );
        assert!(
            log.contains("[INFO] [exec] event=exec_command command=\"find --version 2>/dev/null\""),
            "{behavior:?} log: {log}"
        );
        assert!(
            !log.contains("[ssh] event=exec_failed"),
            "{behavior:?} log: {log}"
        );
        if behavior == ExecBehavior::RejectExec {
            assert!(
                log.contains("[WARN] [exec] event=exec_failed kind=rejected"),
                "{behavior:?} log: {log}"
            );
        }
        if expect_fallback_log {
            assert!(
                log.contains("event=exec_fallback"),
                "{behavior:?} log: {log}"
            );
        }
        let requests = ctx.state.exec_requests();
        let finds = ctx.state.exec_find_requests();
        // The cached Unsupported capability means no further exec attempts.
        let result = start_and_collect(&mut ctx, 2, "/docs", false, "txt").await;
        assert_eq!(sorted_paths(&result.hits), expected_docs_paths());
        assert_eq!(ctx.state.exec_requests(), requests, "{behavior:?}");
        assert_eq!(ctx.state.exec_find_requests(), finds, "{behavior:?}");
        ctx.shutdown().await;
    }
}

#[tokio::test]
async fn fallback_search_has_no_entry_cap_and_capability_resets_on_attach() {
    let mut ctx = setup_exec("exec-fallback-nocap", ExecBehavior::NonGnuFind).await;
    let result = start_and_collect(&mut ctx, 1, "/docs", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(result.matched, 3);
    assert_eq!(result.scanned, 4);
    assert_eq!(result.hits.len(), 3);
    assert_eq!(sorted_paths(&result.hits), expected_docs_paths());
    assert_eq!(ctx.state.exec_requests(), 1);

    // Detach/attach starts a fresh capability cache; switch the server to
    // GNU find and verify the next search probes again and uses exec.
    ctx.fs.detach();
    ctx.state.set_exec_behavior(ExecBehavior::GnuFind);
    assert!(ctx.fs.attach(ctx.ssh.active_sftp().unwrap()));
    let result = start_and_collect(&mut ctx, 2, "/docs", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(result.scanned, 4);
    assert_eq!(sorted_paths(&result.hits), expected_docs_paths());
    assert_eq!(ctx.state.exec_requests(), 3);
    assert_eq!(ctx.state.exec_find_requests(), 1);
    assert!(ctx.log_text().contains("engine=exec"));
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_cancel_suppresses_finished_and_closes_channel() {
    let mut ctx = setup_exec("exec-cancel", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.join("many");
    std::fs::create_dir_all(&root).unwrap();
    for index in 0..200 {
        std::fs::write(root.join(format!("file-{index:03}.txt")), b"x").unwrap();
    }
    ctx.state.set_exec_streaming(4, Duration::from_millis(2));
    ctx.fs.send(FsCommand::StartSearch {
        request_id: 7,
        root: "/many".to_string(),
        show_hidden: false,
        query: "file".to_string(),
    });
    let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, ctx.fs.recv_event()).await {
            Ok(Some(FsEvent::SearchSnapshot {
                request_id, hits, ..
            })) => {
                assert_eq!(request_id, 7);
                if !hits.is_empty() {
                    break;
                }
            }
            Ok(Some(other)) => panic!("unexpected event before cancel: {other:?}"),
            Ok(None) => panic!("fs event channel closed"),
            Err(_) => panic!("timed out waiting for the first exec snapshot"),
        }
    }
    ctx.fs.send(FsCommand::CancelSearch { request_id: 7 });
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, ctx.fs.recv_event()).await {
            Ok(Some(FsEvent::SearchFinished { .. })) => {
                panic!("cancelled exec search must not send SearchFinished")
            }
            Ok(Some(FsEvent::SearchFailed { .. })) => {
                panic!("cancelled exec search must not fail")
            }
            Ok(Some(_)) => continue,
            Ok(None) => panic!("fs event channel closed"),
            Err(_) => break,
        }
    }
    wait_for_early_close(&ctx.state).await;
    assert!(
        ctx.state.exec_early_closes() >= 1,
        "cancelling should close the exec channel"
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_handles_hidden_and_quoted_roots() {
    let mut ctx = setup_exec("exec-roots", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.clone();
    std::fs::create_dir_all(root.join(".hiddenroot")).unwrap();
    std::fs::write(root.join(".hiddenroot/file.txt"), b"x").unwrap();
    let quoted = root.join("it's 空间");
    std::fs::create_dir_all(&quoted).unwrap();
    std::fs::write(quoted.join("数据.txt"), b"x").unwrap();

    let result = start_and_collect(&mut ctx, 1, "/.hiddenroot", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(result.scanned, 1);
    assert_eq!(
        sorted_paths(&result.hits),
        vec!["/.hiddenroot/file.txt".to_string()]
    );

    let result = start_and_collect(&mut ctx, 2, "/it's 空间", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(
        sorted_paths(&result.hits),
        vec!["/it's 空间/数据.txt".to_string()]
    );

    // The exec engine does not apply the SFTP fallback's depth limit.
    let mut nested = root.join("deeproot");
    for level in 0..15 {
        nested.push(format!("d{level}"));
    }
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("leaf.txt"), b"x").unwrap();
    let result = start_and_collect(&mut ctx, 3, "/deeproot", false, "leaf").await;
    assert!(!result.truncated);
    assert_eq!(result.scanned, 16);
    let expected = format!(
        "/deeproot/{}/leaf.txt",
        (0..15)
            .map(|level| format!("d{level}"))
            .collect::<Vec<_>>()
            .join("/")
    );
    assert_eq!(sorted_paths(&result.hits), vec![expected]);
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_accepts_partial_exit_status_1_after_records() {
    let mut ctx = setup_exec("exec-exit1", ExecBehavior::FindExit1Partial).await;
    let result = start_and_collect(&mut ctx, 1, "/docs", false, "txt").await;
    assert!(!result.truncated);
    assert_eq!(sorted_paths(&result.hits), expected_docs_paths());
    let log = ctx.log_text();
    assert!(
        log.contains("event=search_finished engine=exec"),
        "log: {log}"
    );
    assert!(log.contains("matched=3"), "log: {log}");
    assert_eq!(ctx.state.exec_find_requests(), 1);
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_root_missing_falls_back_to_sftp_error() {
    let mut ctx = setup_exec("exec-missing", ExecBehavior::GnuFind).await;
    ctx.fs.send(FsCommand::StartSearch {
        request_id: 9,
        root: "/missing".to_string(),
        show_hidden: false,
        query: "txt".to_string(),
    });
    match recv_fs(&mut ctx.fs).await {
        FsEvent::SearchFailed {
            request_id,
            root,
            error,
        } => {
            assert_eq!(request_id, 9);
            assert_eq!(root, "/missing");
            assert_eq!(error.kind(), FsErrorKind::NotFound);
        }
        other => panic!("expected SearchFailed, got {other:?}"),
    }
    let log = ctx.log_text();
    assert!(
        log.contains("event=exec_fallback reason=closed"),
        "log: {log}"
    );
    assert!(
        log.contains("op=search path=/missing kind=not_found"),
        "log: {log}"
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_probe_and_first_record_timeouts_are_reported() {
    // Probe with no output times out and is reported as Unsupported.
    let ctx = setup_exec("exec-hang-probe", ExecBehavior::HangProbe).await;
    let handle = ctx.ssh.exec_handle();
    let opener: &dyn ExecOpener = &handle;
    let (_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    let outcome = tokio::time::timeout(
        Duration::from_secs(2),
        super::search::probe_gnu_find(opener, Duration::from_millis(50), &mut cancel_rx),
    )
    .await
    .expect("probe should time out promptly");
    assert_eq!(outcome, super::search::ProbeOutcome::Unsupported);
    ctx.shutdown().await;

    // An exec stream without the acknowledgment byte falls back after the
    // first-record timeout.
    let ctx = setup_exec("exec-hang-find", ExecBehavior::HangFind).await;
    let handle = ctx.ssh.exec_handle();
    let opener: &dyn ExecOpener = &handle;
    let (_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    let outcome = super::search::scan_exec(
        opener,
        "/docs",
        "txt",
        SearchOptions::new(false),
        &mut cancel_rx,
        super::search::ExecTimeouts {
            probe: Duration::from_millis(50),
            open: Duration::from_secs(1),
            first_record: Duration::from_millis(120),
        },
        |_| {},
    )
    .await;
    assert!(
        matches!(
            outcome,
            super::search::ExecSearchOutcome::Fallback(super::search::ExecFallback::Timeout)
        ),
        "outcome: {outcome:?}"
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn exec_search_emits_live_scanned_progress_before_finishing() {
    let mut ctx = setup_exec("exec-progress", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.join("progress");
    std::fs::create_dir_all(&root).unwrap();
    for index in 0..40 {
        std::fs::write(root.join(format!("item-{index:03}.txt")), b"x").unwrap();
    }
    // One `S\0` marker per 2-byte chunk with a small delay keeps the stream
    // running across the 100ms snapshot interval while staying fast.
    ctx.state.set_exec_streaming(2, Duration::from_millis(5));
    ctx.fs.send(FsCommand::StartSearch {
        request_id: 5,
        root: "/progress".to_string(),
        show_hidden: false,
        query: "no-such-item".to_string(),
    });
    let mut live_progress = false;
    let mut last_scanned = 0usize;
    let mut snapshots = 0usize;
    loop {
        match recv_fs(&mut ctx.fs).await {
            FsEvent::SearchSnapshot {
                request_id,
                matched,
                scanned,
                ..
            } => {
                assert_eq!(request_id, 5);
                assert_eq!(matched, 0);
                assert!(scanned >= last_scanned);
                last_scanned = scanned;
                snapshots += 1;
                if scanned > 0 && scanned < 40 {
                    live_progress = true;
                }
            }
            FsEvent::SearchFinished {
                request_id,
                matched,
                scanned,
                ..
            } => {
                assert_eq!(request_id, 5);
                assert_eq!(matched, 0);
                assert_eq!(scanned, 40);
                break;
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert!(
        live_progress,
        "expected an intermediate progress snapshot (snapshots={snapshots}, last={last_scanned})"
    );
    ctx.shutdown().await;
}

#[tokio::test]
async fn search_snapshots_are_bounded_and_final_for_both_engines() {
    let mut ctx = setup_exec("exec-snapshots", ExecBehavior::GnuFind).await;
    let root = ctx.sftp_root.join("wide");
    std::fs::create_dir_all(&root).unwrap();
    for index in 0..650 {
        std::fs::write(root.join(format!("file-{index:03}.txt")), b"x").unwrap();
    }
    ctx.state.set_exec_streaming(512, Duration::ZERO);

    ctx.fs.send(FsCommand::StartSearch {
        request_id: 1,
        root: "/wide".to_string(),
        show_hidden: false,
        query: "file".to_string(),
    });
    let mut snapshots = 0usize;
    let mut max_snapshot_hits = 0usize;
    let mut last_snapshot_matched = 0usize;
    let mut last_snapshot_scanned = 0usize;
    let mut last_snapshot_hits = 0usize;
    loop {
        match recv_fs(&mut ctx.fs).await {
            FsEvent::SearchSnapshot {
                request_id,
                hits,
                matched,
                scanned,
                truncated,
            } => {
                assert_eq!(request_id, 1);
                assert!(scanned >= last_snapshot_scanned);
                assert!(scanned <= 650);
                assert!(matched <= scanned);
                assert!(!truncated);
                snapshots += 1;
                max_snapshot_hits = max_snapshot_hits.max(hits.len());
                assert!(hits.len() <= super::search::SEARCH_SNAPSHOT_MAX_HITS);
                assert!(matched <= 650);
                last_snapshot_matched = matched;
                last_snapshot_scanned = scanned;
                last_snapshot_hits = hits.len();
            }
            FsEvent::SearchFinished {
                request_id,
                matched,
                scanned,
                truncated,
            } => {
                assert_eq!(request_id, 1);
                assert_eq!(matched, 650);
                assert_eq!(scanned, 650);
                assert!(!truncated);
                assert_eq!(last_snapshot_matched, 650);
                assert_eq!(last_snapshot_scanned, 650);
                assert_eq!(last_snapshot_hits, 650);
                break;
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert!(snapshots >= 1);
    assert!(max_snapshot_hits <= 650);

    // The SFTP fallback emits the same snapshot contract (filtered, final
    // snapshot before the summary, no entry cap).
    let sftp = ctx.ssh.active_sftp().unwrap().sftp;
    let (_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    let mut snapshots = 0usize;
    let mut last_hits = 0usize;
    let mut last_matched = 0usize;
    let mut max_snapshot_hits = 0usize;
    let summary = super::search::scan_recursive(
        Arc::clone(&sftp),
        "/wide",
        "file",
        SearchOptions::new(false),
        &mut cancel_rx,
        |snapshot| {
            snapshots += 1;
            assert!(snapshot.hits.len() <= super::search::SEARCH_SNAPSHOT_MAX_HITS);
            max_snapshot_hits = max_snapshot_hits.max(snapshot.hits.len());
            last_hits = snapshot.hits.len();
            last_matched = snapshot.matched;
        },
    )
    .await
    .expect("sftp scan");
    assert!(!summary.cancelled);
    assert!(!summary.truncated);
    assert_eq!(summary.matched, 650);
    assert_eq!(summary.scanned, 650);
    assert_eq!(last_matched, 650);
    assert_eq!(last_hits, 650);
    assert_eq!(max_snapshot_hits, 650);
    assert!(snapshots >= 1);
    ctx.shutdown().await;
}
