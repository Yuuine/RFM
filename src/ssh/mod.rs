//! SSH connection engine (M1a, no UI dependencies).
//!
//! Layout:
//! * [`SshService`] (`service`): background runtime, commands/events, host
//!   key prompt flow, authentication, KeepAlive and SFTP setup.
//! * `known_hosts`: application-managed known_hosts (`Match` / `Unknown` /
//!   `Changed`, TOFU learn, explicit replace; atomic writes).
//! * `auth`: private-key loading and classification (blocking work).
//! * `test_server` / `engine_tests` (tests only): in-process russh server on
//!   127.0.0.1 and the connection engine test matrix.
//!
//! The public API is re-exported from [`service`]; see its module
//! documentation for the event/command flow and the M1b usage sketch.
//! [`crate::config::ProfileStore`] + [`crate::credentials`] provide profiles
//! and remembered secrets; `ConnectRequest::from_profile` ties them together.

mod auth;
mod console;
#[cfg(test)]
mod engine_tests;
mod known_hosts;
mod power;
mod service;
#[cfg(test)]
pub(crate) mod test_server;

#[allow(unused_imports)] // re-exported for the UI layer (M1b); unused until then
pub use console::{ConsoleFailure, ConsoleOpenError, ConsoleRequest};
#[allow(unused_imports)] // used by the sibling sftp service (M2)
pub(crate) use service::runtime_handle;
#[allow(unused_imports)] // re-exported for the UI layer (M1b); unused until then
pub use service::{
    ActiveSftp, Command, ConnectAuth, ConnectCredential, ConnectError, ConnectFailure,
    ConnectRequest, ConnectStage, ConnectedInfo, ConnectionState, DisconnectReason,
    DisconnectedInfo, Event, ExecError, ExecEvent, ExecStream, HostKeyDecision, HostKeyPrompt,
    HostKeyPromptKind, ReconnectPhase, ReconnectSnapshot, SshExecHandle, SshService,
    SshServiceConfig, SshServiceError, TransferChannelError,
};
