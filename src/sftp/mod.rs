//! Remote filesystem service (M2): directory listing and file operations over
//! the active control connection's SFTP session.
//!
//! Layout:
//! * [`FsService`]: command/event channel executed on the shared `rfm-ssh`
//!   runtime; every request carries a caller-chosen `request_id` that is
//!   echoed on its completion event (stale results are dropped by the UI).
//! * [`path`]: pure POSIX remote-path helpers (normalize, `~` expansion,
//!   parent/join, name validation) used by both the service and the UI.
//! * [`entry`] / [`error`]: plain data model and stable error classification
//!   with Chinese user messages (logs keep only the safe `detail`).
//!
//! The service never opens its own SSH connection: the UI attaches the live
//! [`crate::ssh::ActiveSftp`] after `Connected` and detaches it before/at
//! disconnect. Operations issued while detached fail with `NotConnected`.

mod entry;
mod error;
mod path;
mod search;
mod service;
#[cfg(test)]
mod tests;

#[allow(unused_imports)] // re-exported for the UI layer (M2); consumed there next
pub use entry::{EntryKind, FsEntry};
#[allow(unused_imports)]
pub use error::{FsError, FsErrorKind};
#[allow(unused_imports)]
pub use path::{
    PathInputError, expand_path_input, file_name_remote, is_hidden, join_remote, normalize_remote,
    parent_remote, resolve_link_target, validate_entry_name,
};
#[allow(unused_imports)]
pub use search::{MAX_SEARCH_DEPTH, MAX_SEARCH_DIRS, SearchHit, SearchLimits, SearchOptions};
#[allow(unused_imports)]
pub(crate) use search::{SEARCH_SNAPSHOT_MAX_HITS, name_matches};
#[allow(unused_imports)]
pub use service::{
    ExecOpener, FsCommand, FsEvent, FsService, FsServiceError, FsSession, RequestId,
};
