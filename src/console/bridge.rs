//! Launch the Windows console host and establish both directions of the pipe.

use std::io;
use std::os::windows::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use tokio::io::AsyncWriteExt as _;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::time::timeout;

use super::protocol::{FrameStream, HelperMessage, decode_helper_message, encode_title};

/// Why the helper process could not be started or did not become ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostError {
    Spawn,
    Timeout,
    Protocol,
    Token,
}

impl HostError {
    pub(crate) fn kind(self) -> &'static str {
        match self {
            Self::Spawn => "spawn_failed",
            Self::Timeout => "helper_timeout",
            Self::Protocol => "helper_protocol",
            Self::Token => "helper_token",
        }
    }
}

const HOST_READY_TIMEOUT: Duration = Duration::from_secs(10);
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// Ready helper process pipes plus the console's initial viewport size.
pub(crate) struct ConsoleHostReady {
    pub(crate) from_helper: FrameStream<NamedPipeServer>,
    pub(crate) to_helper: NamedPipeServer,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

/// Starts the console host and helper, validates the handshake and sends
/// the window title. Tries the system default terminal route first
/// (`cmd.exe` -> default terminal handoff), then falls back to launching
/// the helper directly (classic conhost).
pub(crate) async fn spawn_console_host(title: &str) -> Result<ConsoleHostReady, HostError> {
    let mut ready = match attempt(false).await {
        Ok(ready) => ready,
        Err(_) => attempt(true).await?,
    };
    let title_frame = encode_title(title);
    timeout(Duration::from_secs(1), async {
        ready.to_helper.write_all(&title_frame).await?;
        ready.to_helper.flush().await
    })
    .await
    .map_err(|_| HostError::Timeout)?
    .map_err(|_| HostError::Spawn)?;
    Ok(ready)
}

async fn attempt(direct: bool) -> Result<ConsoleHostReady, HostError> {
    let base = format!(
        r"\\.\pipe\rfm-console-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let from_helper_server = ServerOptions::new()
        .access_inbound(true)
        .access_outbound(false)
        .first_pipe_instance(true)
        .create(format!("{base}-in"))
        .map_err(|_| HostError::Spawn)?;
    let to_helper_server = ServerOptions::new()
        .access_inbound(false)
        .access_outbound(true)
        .first_pipe_instance(true)
        .create(format!("{base}-out"))
        .map_err(|_| HostError::Spawn)?;
    let child = spawn_process(&base, &token, direct).map_err(|_| HostError::Spawn)?;
    let handshake = timeout(HOST_READY_TIMEOUT, async move {
        from_helper_server
            .connect()
            .await
            .map_err(|_| HostError::Spawn)?;
        to_helper_server
            .connect()
            .await
            .map_err(|_| HostError::Spawn)?;
        let mut from_helper = FrameStream::new(from_helper_server);
        let expected = token;
        match from_helper
            .next_raw()
            .await
            .map_err(|_| HostError::Protocol)?
        {
            Some(raw) => match decode_helper_message(raw.tag, &raw.payload)
                .map_err(|_| HostError::Protocol)?
            {
                HelperMessage::Hello(hello) => {
                    if hello != expected.as_bytes() {
                        return Err(HostError::Token);
                    }
                }
                _ => return Err(HostError::Protocol),
            },
            None => return Err(HostError::Protocol),
        }
        let mut early_frames = Vec::new();
        let (cols, rows) = loop {
            match from_helper
                .next_raw()
                .await
                .map_err(|_| HostError::Protocol)?
            {
                Some(raw) => match decode_helper_message(raw.tag, &raw.payload)
                    .map_err(|_| HostError::Protocol)?
                {
                    HelperMessage::Resize { cols, rows } => {
                        break (cols.max(1), rows.max(1));
                    }
                    _ => early_frames.push(raw),
                },
                None => return Err(HostError::Protocol),
            }
        };
        for frame in early_frames {
            from_helper.put_back(frame);
        }
        Ok::<_, HostError>(ConsoleHostReady {
            from_helper,
            to_helper: to_helper_server,
            cols,
            rows,
        })
    })
    .await;
    let result = match handshake {
        Ok(result) => result,
        Err(_) => Err(HostError::Timeout),
    };
    // The helper (and `cmd.exe` on the handoff route) owns its lifetime;
    // closing the pipes makes it exit when setup fails.
    drop(child);
    result
}

fn spawn_process(base: &str, token: &str, direct: bool) -> io::Result<Child> {
    let exe = std::env::current_exe()?;
    // Manual end-to-end test hook (unit-test builds only): point the
    // spawner at a built RFM.exe, because `current_exe()` is the test
    // harness there and cannot act as the console helper.
    #[cfg(test)]
    let exe = std::env::var_os("RFM_CONSOLE_HOST_TEST_EXE")
        .map(std::path::PathBuf::from)
        .unwrap_or(exe);
    if direct {
        let mut command = Command::new(&exe);
        command
            .arg("--console-host")
            .arg("--pipe")
            .arg(base)
            .arg("--token")
            .arg(token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_CONSOLE);
        command.spawn()
    } else {
        let shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
        let mut command = Command::new(shell);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_CONSOLE)
            .raw_arg(format!(
                "/d /q /s /c start \"\" /wait \"{}\" --console-host --pipe {} --token {}",
                exe.display(),
                base,
                token
            ));
        command.spawn()
    }
}
