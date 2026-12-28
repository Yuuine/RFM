//! Update state machine and background-worker event types.

use std::path::PathBuf;

use super::{UpdateError, UpdateManifest};

/// Current state of the in-app update flow (owned by `AppShell`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    /// Nothing checked yet.
    #[default]
    Idle,
    /// Manifest request in flight.
    Checking,
    /// The installed version is up to date.
    UpToDate,
    /// A newer version is available (not downloaded yet).
    Available(UpdateManifest),
    /// Installer download in progress.
    Downloading {
        /// Manifest that describes the download.
        manifest: UpdateManifest,
        /// Bytes written so far.
        received: u64,
        /// Expected total bytes.
        total: u64,
    },
    /// Download finished; verifying size and SHA-256.
    Verifying(UpdateManifest),
    /// Verified installer ready to launch.
    Ready {
        /// Manifest of the downloaded version.
        manifest: UpdateManifest,
        /// Path to the verified `RFM-Setup.exe`.
        installer_path: PathBuf,
    },
    /// Check or download failed; `manifest` is kept when a download can be
    /// retried without checking again.
    Error {
        /// User-facing message.
        message: String,
        /// Manifest to retry the download with, when available.
        manifest: Option<UpdateManifest>,
    },
}

impl UpdateState {
    /// Whether a background operation is currently running.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Verifying(_)
        )
    }

    /// Manifest associated with the current state (for showing notes/size).
    pub fn manifest(&self) -> Option<&UpdateManifest> {
        match self {
            Self::Available(manifest)
            | Self::Downloading { manifest, .. }
            | Self::Verifying(manifest)
            | Self::Ready { manifest, .. } => Some(manifest),
            Self::Error { manifest, .. } => manifest.as_ref(),
            _ => None,
        }
    }
}

/// Events sent from the update background thread to the UI thread.
#[derive(Debug)]
pub enum UpdateEvent {
    /// Manifest check completed (fetched + parsed/validated).
    Checked(Result<UpdateManifest, UpdateError>),
    /// Download progress update.
    DownloadProgress {
        /// Bytes written so far.
        received: u64,
        /// Expected total bytes.
        total: u64,
    },
    /// Download completed and hash verification is starting.
    DownloadVerifying,
    /// Download + verification completed; returns the installer path.
    DownloadFinished(Result<PathBuf, UpdateError>),
}
