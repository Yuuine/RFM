//! Core shell navigation state shared across views.

use crate::config::ProfileId;

/// A live remote session (what the remote-view shell displays).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    /// Profile that owns the session.
    pub profile_id: ProfileId,
    /// Display name shown in the sidebar, status bar and pill.
    pub display_name: String,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User name.
    pub username: String,
    /// Remote home directory (`realpath(".")`) the remote view opens at.
    pub home_dir: String,
}

impl RemoteSession {
    /// `host:port` (test oracle for the connected session payload).
    #[cfg(test)]
    pub fn endpoint(&self) -> String {
        crate::config::format_endpoint(&self.host, self.port)
    }
}

/// Placeholder for a remote tab restored from the previous session that has
/// not connected yet (clicking/activating it starts the normal connection).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRemote {
    /// Profile this tab reconnects to.
    pub profile_id: ProfileId,
    /// Profile display name used as the tab title.
    pub display_name: String,
    /// `host:port` shown on the placeholder card.
    pub endpoint: String,
}

/// Main view shown below the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Connection list / home view (also used when disconnected).
    Home,
    /// Remote-view shell of the connected session.
    Remote(RemoteSession),
    /// Restored remote tab waiting for the user to connect.
    RemotePending(PendingRemote),
    /// Application settings page (opened as its own tab).
    Settings,
    /// What's-new highlights page (opened as its own tab after an update).
    WhatsNew,
}
