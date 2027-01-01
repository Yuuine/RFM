//! Remote console on the existing SSH connection.
//!
//! Typing `cmd` / `powershell` in the path bar asks the tab's `SshService`
//! worker to open an interactive login shell on the **already authenticated**
//! connection: a new session channel is opened on the live russh handle,
//! `request_pty` + `exec("cd -- '<dir>' && exec \"$SHELL\" -l")` start the
//! shell in the browsed remote directory. The window is the system console
//! (Windows Terminal when it is the default terminal, otherwise conhost):
//! a hidden helper mode of RFM (`--console-host`, see `crate::console`)
//! owns the console and relays bytes over local named pipes, so no terminal
//! rendering happens inside RFM and no second SSH connection is created.

use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::ChannelMsg;
use russh::client::Msg as ClientMsg;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};

use crate::console::protocol::{
    FrameStream, HelperMessage, MAX_CHUNK_LEN, MAX_FRAME_LEN, decode_helper_message, encode_fatal,
    encode_output,
};
use crate::logging::{AppLog, LogLevel, raw_event};

use super::service::{ConnectedInfo, Event, HostKeyHandler, record_line};

/// Terminal type requested for the remote PTY.
const CONSOLE_TERM: &str = "xterm-256color";
/// Timeout for opening the channel and completing the PTY/exec requests.
const CONSOLE_OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// A remote shell that ends within this grace period without printing anything
/// is treated as a startup failure (window stays open with a message).
const CONSOLE_EXIT_GRACE: Duration = Duration::from_secs(1);
/// Best-effort timeout for closing the channel or writing a fatal notice.
const CONSOLE_CLOSE_WAIT: Duration = Duration::from_millis(500);

/// Request from the path bar to open a console window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleRequest {
    /// Window title (already sanitized by the UI).
    pub title: String,
    /// Normalized remote directory the login shell starts in.
    pub path: String,
}

/// Why a console window could not be opened (only failures before the shell
/// is running; later failures are shown in the console window itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleOpenError {
    /// No authenticated session in the tab.
    NotConnected,
    /// The console host / helper process could not be started or attached.
    HelperUnavailable,
    /// Opening the extra SSH session channel failed.
    ChannelOpenFailed,
    /// The server rejected the PTY request (or the channel closed first).
    PtyRejected,
    /// The server rejected the shell command request (or the channel closed).
    ExecRejected,
    /// Opening the channel / PTY / shell timed out.
    Timeout,
}

impl ConsoleOpenError {
    /// Simplified Chinese message for the toast.
    pub fn user_message(&self) -> String {
        match self {
            Self::NotConnected => "当前标签未连接".to_string(),
            Self::HelperUnavailable => "无法创建控制台窗口".to_string(),
            Self::ChannelOpenFailed => "无法打开 SSH 会话通道".to_string(),
            Self::PtyRejected => "服务器拒绝分配终端（PTY）".to_string(),
            Self::ExecRejected => "服务器拒绝启动远程终端".to_string(),
            Self::Timeout => "打开远程终端超时".to_string(),
        }
    }

    fn stage(&self) -> &'static str {
        match self {
            Self::NotConnected => "session",
            Self::HelperUnavailable => "helper",
            Self::ChannelOpenFailed => "channel",
            Self::PtyRejected => "pty",
            Self::ExecRejected => "exec",
            Self::Timeout => "timeout",
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::HelperUnavailable => "helper_unavailable",
            Self::ChannelOpenFailed => "channel_open_failed",
            Self::PtyRejected => "pty_rejected",
            Self::ExecRejected => "exec_rejected",
            Self::Timeout => "timeout",
        }
    }
}

/// [`Event::ConsoleFailed`] payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleFailure {
    /// Title of the console that failed to open (for logs/context).
    pub title: String,
    /// Failure category with its user-facing message.
    pub error: ConsoleOpenError,
}

/// Wraps one POSIX shell word in single quotes (`'` becomes `'\''`).
pub(crate) fn posix_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// The shell command run over the PTY channel: enter the directory and
/// replace the wrapper shell with the user's login shell.
pub(crate) fn remote_shell_command(dir: &str) -> String {
    format!("cd -- {} && exec \"$SHELL\" -l", posix_single_quote(dir))
}

/// An opened console session channel before it is split for pumping.
struct ConsoleChannel {
    read: russh::ChannelReadHalf,
    write: russh::ChannelWriteHalf<ClientMsg>,
    /// Channel data that arrived while waiting for the exec reply.
    early: Vec<u8>,
}

/// Opens the extra session channel on the live connection and starts the
/// login shell in `command`'s directory with a PTY of `cols` x `rows`.
async fn open_console_channel<H: russh::client::Handler>(
    handle: &russh::client::Handle<H>,
    command: &str,
    cols: u16,
    rows: u16,
) -> Result<ConsoleChannel, ConsoleOpenError> {
    let open = async {
        let mut channel = handle
            .channel_open_session()
            .await
            .map_err(|_| ConsoleOpenError::ChannelOpenFailed)?;
        channel
            .request_pty(
                true,
                CONSOLE_TERM,
                u32::from(cols),
                u32::from(rows),
                0,
                0,
                &[],
            )
            .await
            .map_err(|_| ConsoleOpenError::PtyRejected)?;
        let mut early = Vec::new();
        wait_request_reply(&mut channel, ConsoleOpenError::PtyRejected, &mut early).await?;
        channel
            .exec(true, command.as_bytes().to_vec())
            .await
            .map_err(|_| ConsoleOpenError::ExecRejected)?;
        wait_request_reply(&mut channel, ConsoleOpenError::ExecRejected, &mut early).await?;
        let (read, write) = channel.split();
        Ok(ConsoleChannel { read, write, early })
    };
    tokio::time::timeout(CONSOLE_OPEN_TIMEOUT, open)
        .await
        .map_err(|_| ConsoleOpenError::Timeout)?
}

/// Waits for the `Success` reply of a channel request; collects any early
/// channel data so the pump can forward it first.
async fn wait_request_reply(
    channel: &mut russh::Channel<ClientMsg>,
    rejected: ConsoleOpenError,
    early: &mut Vec<u8>,
) -> Result<(), ConsoleOpenError> {
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(()),
            Some(ChannelMsg::Failure) => return Err(rejected),
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                if early.len() + data.len() > MAX_FRAME_LEN {
                    return Err(rejected);
                }
                early.extend_from_slice(&data);
            }
            Some(ChannelMsg::Close) | Some(ChannelMsg::Eof) | None => return Err(rejected),
            Some(_) => {}
        }
    }
}

/// How the byte pump ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsoleEnd {
    /// The remote shell closed the channel after an exit status (normal
    /// `exit`/`logout`, or a command that ended immediately).
    Exited {
        exit_status: Option<u32>,
        output_seen: bool,
    },
    /// The SSH connection dropped without a channel close.
    Lost,
    /// The helper closed its pipe (console window closed, helper exited).
    HelperClosed,
    /// The helper sent an invalid frame or a pipe error occurred.
    HelperProtocol,
    /// The tab's connection was disconnected/cancelled from RFM.
    Cancelled,
}

/// One sender lives on each authenticated session. A reconnect has a new
/// sender, so it can never revive an old PTY or cancel the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConsoleSignal {
    Running,
    Cancel,
    Lost,
}

async fn stopped(rx: &mut watch::Receiver<ConsoleSignal>) -> ConsoleEnd {
    match rx.wait_for(|state| *state != ConsoleSignal::Running).await {
        Ok(state) if *state == ConsoleSignal::Lost => ConsoleEnd::Lost,
        _ => ConsoleEnd::Cancelled,
    }
}

/// Race the two entire pumps against session shutdown. In particular, a full
/// pipe or a stalled SSH send window must not block cancellation or the
/// opposite direction. Dropping both futures also stops all in-flight writes.
async fn pump_console<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    channel: ConsoleChannel,
    mut from_helper: FrameStream<R>,
    to_helper: &mut W,
    mut signal: watch::Receiver<ConsoleSignal>,
) -> ConsoleEnd {
    let ConsoleChannel { read, write, early } = channel;
    let mut writing = false;
    let end = tokio::select! {
        biased;
        end = stopped(&mut signal) => end,
        end = forward_output(read, early, to_helper, &mut writing) => end,
        end = forward_input(&mut from_helper, &write) => end,
    };
    if !matches!(end, ConsoleEnd::Exited { .. }) {
        close_channel(&write).await;
    }
    // A cancelled write_all may have emitted part of a length-prefixed
    // frame. Never append a notice to a truncated frame.
    if end == ConsoleEnd::Lost && !writing {
        send_fatal(to_helper, "远程连接已断开").await;
    }
    end
}

async fn forward_output<W: AsyncWrite + Unpin>(
    mut read: russh::ChannelReadHalf,
    early: Vec<u8>,
    writer: &mut W,
    writing: &mut bool,
) -> ConsoleEnd {
    let mut output_seen = !early.is_empty();
    for chunk in early.chunks(MAX_CHUNK_LEN) {
        if write_output(writer, chunk, writing).await.is_err() {
            return ConsoleEnd::HelperClosed;
        }
    }
    let mut exit_status = None;
    while let Some(message) = read.wait().await {
        match message {
            ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                output_seen = true;
                if write_output(writer, &data, writing).await.is_err() {
                    return ConsoleEnd::HelperClosed;
                }
            }
            ChannelMsg::ExitStatus { exit_status: code } => exit_status = Some(code),
            ChannelMsg::Close => {
                return ConsoleEnd::Exited {
                    exit_status,
                    output_seen,
                };
            }
            _ => {}
        }
    }
    ConsoleEnd::Lost
}

async fn write_output<W: AsyncWrite + Unpin>(
    writer: &mut W,
    bytes: &[u8],
    writing: &mut bool,
) -> std::io::Result<()> {
    *writing = true;
    writer.write_all(&encode_output(bytes)).await?;
    writer.flush().await?;
    *writing = false;
    Ok(())
}

async fn forward_input<R: AsyncRead + Unpin>(
    reader: &mut FrameStream<R>,
    write: &russh::ChannelWriteHalf<ClientMsg>,
) -> ConsoleEnd {
    loop {
        let raw = match reader.next_raw().await {
            Ok(Some(raw)) => raw,
            Ok(None) | Err(_) => return ConsoleEnd::HelperClosed,
        };
        let result = match decode_helper_message(raw.tag, &raw.payload) {
            Ok(HelperMessage::Input(bytes)) => write.data_bytes(bytes).await,
            Ok(HelperMessage::Resize { cols, rows }) => {
                write
                    .window_change(u32::from(cols), u32::from(rows), 0, 0)
                    .await
            }
            Ok(HelperMessage::Hello(_)) => continue,
            Err(_) => return ConsoleEnd::HelperProtocol,
        };
        if result.is_err() {
            return ConsoleEnd::Lost;
        }
    }
}

async fn close_channel(write: &russh::ChannelWriteHalf<ClientMsg>) {
    let _ = tokio::time::timeout(CONSOLE_CLOSE_WAIT, write.close()).await;
}

async fn send_fatal<W: AsyncWrite + Unpin>(writer: &mut W, message: &str) {
    let frame = encode_fatal(message);
    let _ = tokio::time::timeout(CONSOLE_CLOSE_WAIT, async {
        writer.write_all(&frame).await?;
        writer.flush().await
    })
    .await;
}

/// Observe a stop even if it arrived before this setup phase began.
async fn until_stopped<F: std::future::Future>(
    signal: &mut watch::Receiver<ConsoleSignal>,
    future: F,
) -> Result<F::Output, ConsoleEnd> {
    tokio::select! {
        biased;
        end = stopped(signal) => Err(end),
        output = future => Ok(output),
    }
}

fn log_console(log: &Option<AppLog>, level: LogLevel, event: &str, fields: &[(&str, &str)]) {
    record_line(log, level, "exec", &raw_event(event, fields));
}

/// Entry point spawned by the SSH worker for one console window.
pub(crate) async fn run_console_task(
    handle: Arc<russh::client::Handle<HostKeyHandler>>,
    request: ConsoleRequest,
    info: ConnectedInfo,
    log: Option<AppLog>,
    cancel: watch::Receiver<ConsoleSignal>,
    event_tx: mpsc::UnboundedSender<Event>,
) {
    let endpoint = info.endpoint();
    #[cfg(windows)]
    let result = run_console_session(&handle, &request, &endpoint, &log, cancel).await;
    #[cfg(not(windows))]
    let result: Result<(), ConsoleOpenError> = {
        let _ = (&handle, &info, &cancel);
        Err(ConsoleOpenError::HelperUnavailable)
    };
    if let Err(error) = result {
        log_console(
            &log,
            LogLevel::Warn,
            "console_open_failed",
            &[
                ("host", endpoint.as_str()),
                ("stage", error.stage()),
                ("kind", error.kind()),
            ],
        );
        let _ = event_tx.send(Event::ConsoleFailed(ConsoleFailure {
            title: request.title,
            error,
        }));
    }
}

#[cfg(windows)]
async fn run_console_session(
    handle: &Arc<russh::client::Handle<HostKeyHandler>>,
    request: &ConsoleRequest,
    endpoint: &str,
    log: &Option<AppLog>,
    mut cancel: watch::Receiver<ConsoleSignal>,
) -> Result<(), ConsoleOpenError> {
    use crate::console::{ConsoleHostReady, spawn_console_host};

    let host = match until_stopped(&mut cancel, spawn_console_host(&request.title)).await {
        Ok(Ok(host)) => host,
        Ok(Err(error)) => {
            log_host_failure(log, endpoint, error);
            return Err(ConsoleOpenError::HelperUnavailable);
        }
        Err(_) => return Ok(()),
    };
    let ConsoleHostReady {
        from_helper,
        mut to_helper,
        cols,
        rows,
    } = host;
    let command = remote_shell_command(&request.path);
    let channel = match until_stopped(
        &mut cancel,
        open_console_channel(handle.as_ref(), &command, cols, rows),
    )
    .await
    {
        Ok(Ok(channel)) => channel,
        Ok(Err(error)) => {
            drop(to_helper);
            return Err(error);
        }
        Err(end) => {
            if end == ConsoleEnd::Lost {
                send_fatal(&mut to_helper, "远程连接已断开").await;
            }
            return Ok(());
        }
    };
    log_console(log, LogLevel::Info, "console_open", &[("host", endpoint)]);
    let started = Instant::now();
    let end = pump_console(channel, from_helper, &mut to_helper, cancel).await;
    match end {
        ConsoleEnd::Exited {
            exit_status,
            output_seen,
        } => {
            if !output_seen && started.elapsed() < CONSOLE_EXIT_GRACE {
                let message = format!("远程会话已结束（退出码 {}）", exit_status.unwrap_or(0));
                send_fatal(&mut to_helper, &message).await;
            }
            log_console(
                log,
                LogLevel::Info,
                "console_closed",
                &[("host", endpoint), ("reason", "exit")],
            );
        }
        ConsoleEnd::Lost => {
            log_console(
                log,
                LogLevel::Warn,
                "console_closed",
                &[("host", endpoint), ("reason", "disconnected")],
            );
        }
        ConsoleEnd::HelperClosed | ConsoleEnd::HelperProtocol => {
            log_console(
                log,
                LogLevel::Info,
                "console_closed",
                &[("host", endpoint), ("reason", "helper_exit")],
            );
        }
        ConsoleEnd::Cancelled => {
            log_console(
                log,
                LogLevel::Info,
                "console_closed",
                &[("host", endpoint), ("reason", "cancelled")],
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
fn log_host_failure(log: &Option<AppLog>, endpoint: &str, error: crate::console::HostError) {
    log_console(
        log,
        LogLevel::Warn,
        "console_helper_failed",
        &[("host", endpoint), ("kind", error.kind())],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::protocol::{
        FrameStream, ParentMessage, decode_parent_frame, encode_hello, encode_input, encode_resize,
    };
    use crate::ssh::test_server::{self, ExecBehavior, ServerHandle, ServerState};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    const USER: &str = "rfm-console-user";
    /// Test-only literal; not a real credential.
    const PASSWORD: &str = "rfm-console-test-password";

    struct AcceptAnyKey;

    impl russh::client::Handler for AcceptAnyKey {
        type Error = russh::Error;

        async fn check_server_key(
            &mut self,
            _key: &russh::keys::PublicKeyOrCertificate,
        ) -> Result<bool, Self::Error> {
            Ok(true)
        }
    }

    static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

    async fn start_server() -> (ServerHandle, Arc<ServerState>, PathBuf) {
        let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("rfm-console-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp root");
        let state = Arc::new(ServerState::new(USER, PASSWORD, Vec::new()));
        let handle = test_server::start(
            test_server::generate_host_key(),
            state.clone(),
            root.clone(),
        )
        .await
        .expect("test server");
        (handle, state, root)
    }

    async fn connect(port: u16) -> russh::client::Handle<AcceptAnyKey> {
        let config = Arc::new(russh::client::Config::default());
        let mut handle = russh::client::connect(config, ("127.0.0.1", port), AcceptAnyKey)
            .await
            .expect("connect");
        let auth = handle
            .authenticate_password(USER, PASSWORD)
            .await
            .expect("auth");
        assert!(auth.success());
        handle
    }

    async fn wait_until<F: Fn() -> bool>(condition: F, message: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(tokio::time::Instant::now() < deadline, "{message}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn shell_command_quotes_posix_paths() {
        assert_eq!(posix_single_quote("/var/log"), "'/var/log'");
        assert_eq!(
            remote_shell_command("/var/log"),
            "cd -- '/var/log' && exec \"$SHELL\" -l"
        );
        assert_eq!(
            remote_shell_command("/home/o'brien/a b"),
            "cd -- '/home/o'\\''brien/a b' && exec \"$SHELL\" -l"
        );
        assert_eq!(
            remote_shell_command("/tmp/$HOME/`x`/中文"),
            "cd -- '/tmp/$HOME/`x`/中文' && exec \"$SHELL\" -l"
        );
    }

    #[tokio::test]
    async fn console_channel_requests_pty_and_echoes_data() {
        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let command = remote_shell_command("/home/user/project");
        let channel = open_console_channel(&handle, &command, 100, 30)
            .await
            .expect("console channel");
        assert_eq!(
            state.pty_requests(),
            vec![("xterm-256color".to_string(), 100, 30)]
        );
        assert_eq!(state.console_commands(), vec![command]);
        let ConsoleChannel {
            mut read,
            write,
            early,
        } = channel;
        assert!(early.is_empty());

        write
            .data_bytes(b"ping\r".to_vec())
            .await
            .expect("send input");
        let mut echoed = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !echoed.windows(4).any(|window| window == b"ping") {
            let message = tokio::time::timeout_at(deadline, read.wait())
                .await
                .expect("echo timeout")
                .expect("channel open");
            if let ChannelMsg::Data { data } = message {
                echoed.extend_from_slice(&data);
            }
        }

        write.window_change(132, 41, 0, 0).await.expect("resize");
        wait_until(
            || state.window_changes().contains(&(132, 41)),
            "resize not received",
        )
        .await;

        let _ = write.close().await;
        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn console_channel_surfaces_pty_and_exec_rejections() {
        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let command = remote_shell_command("/tmp");

        state.set_reject_pty(true);
        assert_eq!(
            open_console_channel(&handle, &command, 80, 24).await.err(),
            Some(ConsoleOpenError::PtyRejected)
        );

        state.set_reject_pty(false);
        state.set_exec_behavior(ExecBehavior::RejectExec);
        assert_eq!(
            open_console_channel(&handle, &command, 80, 24).await.err(),
            Some(ConsoleOpenError::ExecRejected)
        );

        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn pump_round_trips_input_output_resize_and_ends_on_helper_close() {
        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let command = remote_shell_command("/srv");
        let channel = open_console_channel(&handle, &command, 90, 28)
            .await
            .expect("console channel");

        let (mut test_to_pump, pump_from_test) = tokio::io::duplex(64 * 1024);
        let (pump_to_test, test_from_pump) = tokio::io::duplex(64 * 1024);
        let from_helper = FrameStream::new(pump_from_test);
        let (cancel_tx, cancel_rx) = watch::channel(ConsoleSignal::Running);
        let pump = tokio::spawn(async move {
            let mut to_helper = pump_to_test;
            pump_console(channel, from_helper, &mut to_helper, cancel_rx).await
        });
        let _cancel_tx = cancel_tx;

        test_to_pump
            .write_all(&encode_hello("token"))
            .await
            .expect("hello frame");
        test_to_pump
            .write_all(&encode_input(b"whoami\r"))
            .await
            .expect("input frame");
        test_to_pump
            .write_all(&encode_resize(120, 33))
            .await
            .expect("resize frame");

        let mut from_pump = FrameStream::new(test_from_pump);
        let mut output = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !output.windows(6).any(|window| window == b"whoami") {
            let frame = tokio::time::timeout_at(deadline, from_pump.next_raw())
                .await
                .expect("output timeout")
                .expect("read output")
                .expect("output frame");
            if let Ok(ParentMessage::Output(bytes)) = decode_parent_frame(frame.tag, &frame.payload)
            {
                output.extend_from_slice(&bytes);
            }
        }
        wait_until(
            || state.window_changes().contains(&(120, 33)),
            "resize not received",
        )
        .await;

        // Closing the helper side ends the pump with HelperClosed.
        drop(test_to_pump);
        let end = pump.await.expect("pump task");
        assert_eq!(end, ConsoleEnd::HelperClosed);
        drop(from_pump);
        wait_until(
            || state.console_channel_count() == 0,
            "channel not closed after helper exit",
        )
        .await;

        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    fn run_powershell(script: &str) {
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .status()
            .expect("run powershell");
        assert!(status.success(), "powershell script failed: {status:?}");
    }

    #[cfg(windows)]
    fn pipe_client_process_id(pipe: &tokio::net::windows::named_pipe::NamedPipeServer) -> u32 {
        use std::os::windows::io::AsRawHandle;

        unsafe extern "system" {
            fn GetNamedPipeClientProcessId(
                pipe: *mut std::ffi::c_void,
                client_process_id: *mut u32,
            ) -> i32;
        }

        let mut pid = 0u32;
        let ok = unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle().cast(), &mut pid) };
        assert!(
            ok != 0,
            "GetNamedPipeClientProcessId failed: {}",
            std::io::Error::last_os_error()
        );
        assert!(pid != 0, "console helper process id missing");
        pid
    }

    #[cfg(windows)]
    fn ps_single_quoted(value: &str) -> String {
        format!("'{}'", value.replace('\'', "''"))
    }

    /// Injects real key events into the console of `helper_pid` through a
    /// separate PowerShell process attached to that console (`CONIN$`).
    #[cfg(windows)]
    fn inject_console_input(helper_pid: u32, text: &str) {
        let script = r#"$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class RfmConsoleInput {
  [StructLayout(LayoutKind.Sequential)]
  public struct KEY_EVENT_RECORD {
    public int bKeyDown;
    public ushort wRepeatCount;
    public ushort wVirtualKeyCode;
    public ushort wVirtualScanCode;
    public ushort UnicodeChar;
    public uint dwControlKeyState;
  }
  [StructLayout(LayoutKind.Explicit)]
  public struct INPUT_RECORD {
    [FieldOffset(0)] public ushort EventType;
    [FieldOffset(4)] public KEY_EVENT_RECORD KeyEvent;
  }
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool FreeConsole();
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool AttachConsole(uint dwProcessId);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
  public static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
  public static extern bool WriteConsoleInputW(IntPtr input, INPUT_RECORD[] records, uint count, out uint written);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool CloseHandle(IntPtr handle);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern short VkKeyScanW(char ch);
  public static void SendInput(IntPtr input, string text) {
    INPUT_RECORD[] records = new INPUT_RECORD[text.Length * 2];
    for (int i = 0; i < text.Length; i++) {
      char ch = text[i];
      short scan = VkKeyScanW(ch);
      ushort vk = scan >= 0 ? (ushort)(scan & 0xFF) : (ushort)0;
      KEY_EVENT_RECORD down = new KEY_EVENT_RECORD();
      down.bKeyDown = 1;
      down.wRepeatCount = 1;
      down.wVirtualKeyCode = vk;
      down.wVirtualScanCode = 0;
      down.UnicodeChar = (ushort)ch;
      down.dwControlKeyState = 0;
      KEY_EVENT_RECORD up = down;
      up.bKeyDown = 0;
      INPUT_RECORD downRecord = new INPUT_RECORD();
      downRecord.EventType = 1;
      downRecord.KeyEvent = down;
      INPUT_RECORD upRecord = new INPUT_RECORD();
      upRecord.EventType = 1;
      upRecord.KeyEvent = up;
      records[i * 2] = downRecord;
      records[i * 2 + 1] = upRecord;
    }
    uint written;
    if (!WriteConsoleInputW(input, records, (uint)records.Length, out written)) {
      throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }
    if (written != (uint)records.Length) {
      throw new Exception("WriteConsoleInputW wrote " + written + " of " + records.Length + " records");
    }
  }
}
"@
try {
  [void][RfmConsoleInput]::FreeConsole()
  if (-not [RfmConsoleInput]::AttachConsole(__PID__)) {
    throw "AttachConsole(__PID__) failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
  }
  $conin = [RfmConsoleInput]::CreateFileW('CONIN$', [uint32]3221225472, [uint32]3, [IntPtr]::Zero, [uint32]3, [uint32]0, [IntPtr]::Zero)
  if ($conin.ToInt64() -eq -1) {
    throw "CreateFileW(CONIN$) failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
  }
  [RfmConsoleInput]::SendInput($conin, __TEXT__)
  [void][RfmConsoleInput]::CloseHandle($conin)
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
"#;
        let script = script
            .replace("__PID__", &helper_pid.to_string())
            .replace("__TEXT__", &ps_single_quoted(text));
        run_powershell(&script);
    }

    /// Resizes only the console window of `helper_pid` after attaching to it.
    #[cfg(windows)]
    fn resize_console_window(helper_pid: u32) {
        let script = r#"$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class RfmConsoleWindow {
  [StructLayout(LayoutKind.Sequential)]
  public struct RECT {
    public int Left;
    public int Top;
    public int Right;
    public int Bottom;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct COORD {
    public short X;
    public short Y;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct SMALL_RECT {
    public short Left;
    public short Top;
    public short Right;
    public short Bottom;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct CONSOLE_SCREEN_BUFFER_INFO {
    public COORD Size;
    public COORD CursorPosition;
    public ushort Attributes;
    public SMALL_RECT Window;
    public COORD MaximumWindowSize;
  }
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool FreeConsole();
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool AttachConsole(uint dwProcessId);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetConsoleWindow();
  [DllImport("user32.dll", SetLastError=true)] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int width, int height, bool repaint);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
  public static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError=true)]
  public static extern bool GetConsoleScreenBufferInfo(IntPtr output, out CONSOLE_SCREEN_BUFFER_INFO info);
  [DllImport("kernel32.dll", SetLastError=true)]
  public static extern bool SetConsoleWindowInfo(IntPtr output, bool absolute, ref SMALL_RECT rect);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool CloseHandle(IntPtr handle);
  static bool WindowSizeChanged(CONSOLE_SCREEN_BUFFER_INFO before, CONSOLE_SCREEN_BUFFER_INFO after) {
    return before.Window.Left != after.Window.Left
      || before.Window.Top != after.Window.Top
      || before.Window.Right != after.Window.Right
      || before.Window.Bottom != after.Window.Bottom;
  }
  public static void Resize(uint pid) {
    FreeConsole();
    if (!AttachConsole(pid)) throw new Exception("AttachConsole failed: " + Marshal.GetLastWin32Error());
    IntPtr output = CreateFileW("CONOUT$", 3221225472u, 3u, IntPtr.Zero, 3u, 0u, IntPtr.Zero);
    if (output.ToInt64() == -1) throw new Exception("CreateFileW(CONOUT$) failed: " + Marshal.GetLastWin32Error());
    CONSOLE_SCREEN_BUFFER_INFO before;
    if (!GetConsoleScreenBufferInfo(output, out before)) {
      int err = Marshal.GetLastWin32Error();
      CloseHandle(output);
      throw new Exception("GetConsoleScreenBufferInfo failed: " + err);
    }
    bool changed = false;
    IntPtr hwnd = GetConsoleWindow();
    RECT rect;
    if (hwnd != IntPtr.Zero && GetWindowRect(hwnd, out rect) && rect.Right > rect.Left && rect.Bottom > rect.Top) {
      int width = Math.Max(300, (rect.Right - rect.Left) - 160);
      int height = Math.Max(200, (rect.Bottom - rect.Top) - 100);
      MoveWindow(hwnd, rect.Left, rect.Top, width, height, true);
      CONSOLE_SCREEN_BUFFER_INFO afterMove;
      if (GetConsoleScreenBufferInfo(output, out afterMove) && WindowSizeChanged(before, afterMove)) {
        changed = true;
      }
    }
    if (!changed) {
      CONSOLE_SCREEN_BUFFER_INFO current;
      if (!GetConsoleScreenBufferInfo(output, out current)) {
        int err = Marshal.GetLastWin32Error();
        CloseHandle(output);
        throw new Exception("GetConsoleScreenBufferInfo failed: " + err);
      }
      int cols = current.Window.Right - current.Window.Left + 1;
      int rows = current.Window.Bottom - current.Window.Top + 1;
      int newCols = cols > 20 ? cols - 6 : Math.Max(1, cols - 1);
      int newRows = rows > 5 ? rows - 3 : Math.Max(1, rows - 1);
      SMALL_RECT target = new SMALL_RECT();
      target.Left = current.Window.Left;
      target.Top = current.Window.Top;
      target.Right = (short)(current.Window.Left + newCols - 1);
      target.Bottom = (short)(current.Window.Top + newRows - 1);
      if (!SetConsoleWindowInfo(output, true, ref target)) {
        int err = Marshal.GetLastWin32Error();
        CloseHandle(output);
        throw new Exception("SetConsoleWindowInfo failed: " + err);
      }
      CONSOLE_SCREEN_BUFFER_INFO after;
      if (!GetConsoleScreenBufferInfo(output, out after) || !WindowSizeChanged(current, after)) {
        CloseHandle(output);
        throw new Exception("console window size did not change");
      }
    }
    CloseHandle(output);
  }
}
"@
try {
  [RfmConsoleWindow]::Resize(__PID__)
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
"#;
        let script = script.replace("__PID__", &helper_pid.to_string());
        run_powershell(&script);
    }

    /// Manual end-to-end check with a real console window and the real
    /// RFM.exe helper process. Run (after `cargo build --release --locked`):
    ///
    /// ```text
    /// RFM_CONSOLE_HOST_TEST_EXE=<abs path>/target/release/RFM.exe \
    ///   cargo test --locked --bin RFM ssh::console::tests::console_host_end_to_end \
    ///   -- --ignored --exact --nocapture
    /// ```
    #[tokio::test]
    #[ignore = "manual: opens a real console window; needs RFM_CONSOLE_HOST_TEST_EXE"]
    async fn console_host_end_to_end() {
        use crate::console::{ConsoleHostReady, spawn_console_host};

        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let title = "RFM console e2e";
        let host = spawn_console_host(title)
            .await
            .expect("console host handshake");
        let ConsoleHostReady {
            from_helper,
            mut to_helper,
            cols,
            rows,
        } = host;
        let helper_pid = pipe_client_process_id(&to_helper);
        let channel = open_console_channel(&handle, &remote_shell_command("/srv/e2e"), cols, rows)
            .await
            .expect("console channel");
        let (cancel_tx, cancel_rx) = watch::channel(ConsoleSignal::Running);
        let pump = tokio::spawn(async move {
            pump_console(channel, from_helper, &mut to_helper, cancel_rx).await
        });
        wait_until(
            || state.console_channel_count() == 1,
            "console channel not opened",
        )
        .await;

        // Type into the test console window itself; the input must reach the
        // SSH channel and come back as echoed output.
        inject_console_input(helper_pid, "e2e-ok");
        wait_until(
            || {
                state
                    .console_input()
                    .windows(6)
                    .any(|window| window == b"e2e-ok")
            },
            "console input not received by the server",
        )
        .await;

        // Resize only the test console window; the helper must report the new
        // size.
        resize_console_window(helper_pid);
        wait_until(
            || {
                state
                    .window_changes()
                    .iter()
                    .any(|&(c, r)| (c, r) != (u32::from(cols), u32::from(rows)))
            },
            "resized window was not reported to the server",
        )
        .await;

        cancel_tx.send(ConsoleSignal::Cancel).expect("cancel");
        let end = pump.await.expect("pump task");
        assert_eq!(end, ConsoleEnd::Cancelled);
        tokio::time::sleep(Duration::from_millis(800)).await;

        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn blocked_output_still_accepts_input_and_cancellation() {
        use tokio::io::AsyncReadExt;

        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let mut channel = open_console_channel(&handle, &remote_shell_command("/srv"), 80, 24)
            .await
            .expect("console channel");
        // A single byte of capacity guarantees that the initial output frame
        // cannot be completed. Reading its tag proves the write actually began.
        channel.early = vec![b'x'; 1024];
        let (mut input, reader) = tokio::io::duplex(1024);
        let (mut writer, mut output) = tokio::io::duplex(1);
        let (signal, rx) = watch::channel(ConsoleSignal::Running);
        let pump = tokio::spawn(async move {
            pump_console(channel, FrameStream::new(reader), &mut writer, rx).await
        });
        tokio::time::timeout(Duration::from_secs(2), output.read_u8())
            .await
            .expect("first frame stalled")
            .expect("first frame tag");
        input
            .write_all(&encode_input(b"ping"))
            .await
            .expect("input");
        wait_until(
            || state.console_input() == b"ping",
            "input starved by output",
        )
        .await;
        signal.send(ConsoleSignal::Cancel).expect("cancel");
        let end = tokio::time::timeout(Duration::from_secs(2), pump)
            .await
            .expect("cancel blocked by full output pipe")
            .expect("pump task");
        assert_eq!(end, ConsoleEnd::Cancelled);
        wait_until(|| state.console_channel_count() == 0, "channel not closed").await;
        assert!(
            !handle.is_closed(),
            "closing a console must not disconnect SSH"
        );
        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn lost_session_notifies_each_console_even_before_it_starts() {
        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let channel = open_console_channel(&handle, &remote_shell_command("/srv"), 80, 24)
            .await
            .expect("console channel");
        let (_input, reader) = tokio::io::duplex(1024);
        let (mut writer, output) = tokio::io::duplex(1024);
        let (signal, rx) = watch::channel(ConsoleSignal::Running);
        let mut opening = signal.subscribe();
        signal.send_replace(ConsoleSignal::Lost);
        drop(signal);
        assert_eq!(
            until_stopped(&mut opening, async {
                panic!("must not launch a stale helper")
            })
            .await,
            Err::<(), _>(ConsoleEnd::Lost)
        );
        let end = tokio::time::timeout(
            Duration::from_secs(2),
            pump_console(channel, FrameStream::new(reader), &mut writer, rx),
        )
        .await
        .expect("lost session stalled");
        assert_eq!(end, ConsoleEnd::Lost);
        drop(writer);
        let mut frames = FrameStream::new(output);
        let notice = frames
            .next_raw()
            .await
            .unwrap()
            .expect("missing disconnect notice");
        assert_eq!(
            decode_parent_frame(notice.tag, &notice.payload),
            Ok(ParentMessage::Fatal("远程连接已断开".to_string()))
        );
        assert!(frames.next_raw().await.unwrap().is_none());
        wait_until(
            || state.console_channel_count() == 0,
            "old console still running",
        )
        .await;
        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn pump_stops_and_closes_the_channel_on_cancel() {
        let (server, state, root) = start_server().await;
        let handle = connect(server.port()).await;
        let command = remote_shell_command("/srv");
        let channel = open_console_channel(&handle, &command, 80, 24)
            .await
            .expect("console channel");

        let (_test_to_pump, pump_from_test) = tokio::io::duplex(4096);
        let (pump_to_test, _test_from_pump) = tokio::io::duplex(4096);
        let from_helper = FrameStream::new(pump_from_test);
        let (cancel_tx, cancel_rx) = watch::channel(ConsoleSignal::Running);
        let pump = tokio::spawn(async move {
            let mut to_helper = pump_to_test;
            pump_console(channel, from_helper, &mut to_helper, cancel_rx).await
        });

        wait_until(
            || state.console_channel_count() == 1,
            "console channel not seen by server",
        )
        .await;
        cancel_tx.send(ConsoleSignal::Cancel).expect("cancel");
        let end = pump.await.expect("pump task");
        assert_eq!(end, ConsoleEnd::Cancelled);
        wait_until(
            || state.console_channel_count() == 0,
            "channel not closed after cancel",
        )
        .await;

        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        server.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
