//! SFTP service tests against the in-process russh test server on 127.0.0.1
//! (no external network, no real credentials, temporary directories only).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::*;
use crate::config::{ProfileId, system_clock};
use crate::logging::AppLog;
use crate::ssh::test_server::{self, ServerHandle, ServerState};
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
    let server = test_server::start(host_key, state, sftp_root.clone())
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
    let fs = FsService::new(log).expect("fs service");
    let active = ssh.active_sftp().expect("active sftp after Connected");
    assert!(fs.attach(active));

    Ctx {
        dir,
        sftp_root,
        server,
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
