//! In-app update support: manifest parsing, background download/verification
//! and Windows installer launching.
//!
//! The first version targets the Inno Setup installation (installer mode);
//! portable executables only open the releases page. All network access goes
//! through the small [`Fetcher`] trait so the update flow is unit-testable
//! without a network peer.

use std::fmt;

pub mod download;
pub mod http;
pub mod install;
pub mod manifest;
pub(crate) mod schedule;
pub mod service;

pub use http::{Fetcher, WinHttpFetcher};
pub use install::InstallMode;
pub use manifest::{RELEASES_PAGE_URL, UpdateManifest};
pub use service::{UpdateEvent, UpdateState};

/// Coarse failure category used for logs and user-facing states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateErrorKind {
    /// Network / HTTP failure.
    Network,
    /// Manifest JSON or field validation failure.
    Manifest,
    /// Size or SHA-256 verification failure.
    Verify,
    /// Local file-system failure.
    Io,
    /// The user cancelled the operation.
    Canceled,
    /// The installer could not be launched.
    Install,
    /// Platform / mode does not support the operation.
    #[allow(dead_code)]
    Unsupported,
}

impl UpdateErrorKind {
    /// Stable short key used in raw log events (no Chinese text in logs).
    pub fn key(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Manifest => "manifest",
            Self::Verify => "verify",
            Self::Io => "io",
            Self::Canceled => "canceled",
            Self::Install => "install",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Error raised by the update subsystem; `message` is the Simplified Chinese
/// text shown in the settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError {
    /// Coarse category for logging.
    pub kind: UpdateErrorKind,
    /// User-facing message.
    pub message: String,
}

impl UpdateError {
    /// Creates an error from a kind and a user-facing message.
    pub fn new(kind: UpdateErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// A user-cancelled operation.
    pub fn canceled() -> Self {
        Self::new(UpdateErrorKind::Canceled, "已取消更新")
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UpdateError {}

#[cfg(test)]
mod tests;
