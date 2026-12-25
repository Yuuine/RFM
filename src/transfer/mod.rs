//! Transfer engine (M3): per-tab queues, SFTP pipeline, conflict handling and
//! speed/progress snapshots.

pub mod error;
pub mod model;
pub mod pipeline;
pub mod service;
pub mod speed;

pub use error::{TransferError, TransferErrorKind, TransferStage};
pub use model::{
    ConflictChoice, TransferDirection, TransferItem, TransferSnapshot, TransferStatus,
    TransferTask, format_bytes, format_eta, format_speed,
};
pub use service::{TransferEvent, TransferService};

#[cfg(test)]
mod tests;
