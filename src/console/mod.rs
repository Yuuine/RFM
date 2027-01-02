//! Protocol and Windows console-host helper for the remote console feature.
//!
//! A remote interactive shell runs on a PTY channel of the tab's existing SSH
//! connection (`ssh::console`). The terminal window is an ordinary system
//! console (Windows Terminal when it is the default terminal, otherwise the
//! classic console host): RFM spawns a hidden helper mode of itself
//! (`--console-host`) through a console-subsystem host (`cmd.exe`), the helper
//! attaches to that console, switches it to raw VT input/output and relays
//! bytes to the SSH task over two local byte-mode named pipes.
//!
use std::ffi::OsString;

#[cfg(windows)]
mod bridge;
#[cfg(any(windows, test))]
mod encoding;
#[cfg(windows)]
mod host;
pub(crate) mod protocol;

#[cfg(windows)]
pub(crate) use bridge::{ConsoleHostReady, HostError, spawn_console_host};

/// Hidden helper CLI arguments (`--console-host --pipe <name> --token <t>`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConsoleHostArgs {
    pub(crate) pipe: String,
    pub(crate) token: String,
}

/// True when the process was started as the console helper.
pub(crate) fn is_console_host(args: &[OsString]) -> bool {
    args.first().and_then(|arg| arg.to_str()) == Some("--console-host")
}

fn parse_host_args(args: &[String]) -> Result<ConsoleHostArgs, String> {
    let mut pipe = None;
    let mut token = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--pipe" => pipe = iter.next().cloned(),
            "--token" => token = iter.next().cloned(),
            _ => {}
        }
    }
    match (pipe, token) {
        (Some(pipe), Some(token)) if !pipe.is_empty() && !token.is_empty() => {
            Ok(ConsoleHostArgs { pipe, token })
        }
        _ => Err("missing --pipe or --token".to_string()),
    }
}

#[cfg(windows)]
pub(crate) fn run_console_host(args: &[String]) -> i32 {
    host::run(args)
}

#[cfg(not(windows))]
pub(crate) fn run_console_host(_args: &[String]) -> i32 {
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_args_are_parsed_from_the_hidden_cli() {
        let args = [
            "--console-host".to_string(),
            "--pipe".to_string(),
            r"\\.\pipe\rfm-console-1".to_string(),
            "--token".to_string(),
            "abc123".to_string(),
        ];
        assert_eq!(
            parse_host_args(&args),
            Ok(ConsoleHostArgs {
                pipe: r"\\.\pipe\rfm-console-1".to_string(),
                token: "abc123".to_string(),
            })
        );
        assert!(parse_host_args(&["--console-host".to_string()]).is_err());
        assert!(parse_host_args(&["--pipe".to_string()]).is_err());
        assert!(
            parse_host_args(&[
                "--pipe".to_string(),
                String::new(),
                "--token".to_string(),
                "t".to_string(),
            ])
            .is_err()
        );
    }

    #[test]
    fn is_console_host_checks_the_first_argument() {
        let args = [OsString::from("--console-host"), OsString::from("--pipe")];
        assert!(is_console_host(&args));
        assert!(!is_console_host(&[OsString::from("--pipe")]));
        assert!(!is_console_host(&[]));
    }
}
