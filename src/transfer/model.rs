//! Plain transfer view model (cloneable snapshots sent to the UI).

use std::path::PathBuf;

/// Direction of a transfer task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferDirection {
    Upload,
    Download,
}

impl TransferDirection {
    pub fn arrow(self) -> &'static str {
        match self {
            Self::Upload => "↑",
            Self::Download => "↓",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Upload => "上传",
            Self::Download => "下载",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Download => "download",
        }
    }
}

/// Status of a root task or child item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferStatus {
    Queued,
    Preparing,
    ConflictPending,
    Running,
    WaitingReconnect,
    Done,
    Failed,
    Canceled,
}

impl TransferStatus {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Canceled)
    }
}

/// One user-visible root task (a file or a recursively expanded folder).
#[derive(Clone, Debug)]
pub struct TransferTask {
    pub id: u64,
    pub direction: TransferDirection,
    pub name: String,
    pub is_folder: bool,
    pub source_label: String,
    pub target_label: String,
    pub status: TransferStatus,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub speed_bps: f64,
    pub eta_secs: Option<u64>,
    pub items: Vec<TransferItem>,
    pub skipped: u32,
    pub failed_items: u32,
    pub finished_items: u32,
    /// Number of files discovered so far while a folder scan is in progress.
    pub scan_items: usize,
    pub error: Option<crate::transfer::TransferError>,
    pub note: Option<String>,
    pub current_name: Option<String>,
}

impl TransferTask {
    /// Progress completion 0..=100 (empty folders / zero-byte files finish at 100).
    pub fn percent(&self) -> u8 {
        if self.status == TransferStatus::Done {
            return 100;
        }
        if self.total_bytes == 0 {
            return 0;
        }
        ((self.transferred_bytes.min(self.total_bytes) as f64 / self.total_bytes as f64) * 100.0)
            .floor()
            .clamp(0.0, 100.0) as u8
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            TransferStatus::Queued
                | TransferStatus::Preparing
                | TransferStatus::ConflictPending
                | TransferStatus::Running
                | TransferStatus::WaitingReconnect
        )
    }

    pub fn display_size(&self) -> String {
        format_bytes(self.total_bytes)
    }

    pub fn display_transferred(&self) -> String {
        format_bytes(self.transferred_bytes)
    }
}

/// One child file row inside a folder task (or the single file of a file task).
#[derive(Clone, Debug)]
pub struct TransferItem {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub transferred: u64,
    pub status: TransferStatus,
    pub speed_bps: f64,
    pub error: Option<crate::transfer::TransferError>,
    pub note: Option<String>,
    pub target_label: String,
}

impl TransferItem {
    pub fn percent(&self) -> u8 {
        if self.status == TransferStatus::Done {
            return 100;
        }
        if self.size == 0 {
            return 0;
        }
        ((self.transferred.min(self.size) as f64 / self.size as f64) * 100.0)
            .floor()
            .clamp(0.0, 100.0) as u8
    }
}

/// Pending conflict prompt shown in the conflict dialog (board 07).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictPrompt {
    pub root_id: u64,
    pub item_id: u64,
    pub name: String,
    pub source_size: u64,
    pub source_mtime: Option<u64>,
    pub target_size: u64,
    pub target_mtime: Option<u64>,
    pub source_is_dir: bool,
    pub target_is_dir: bool,
    pub warning_type_mismatch: bool,
}

/// Latest UI snapshot of a tab's transfer service.
#[derive(Clone, Debug, Default)]
pub struct TransferSnapshot {
    pub tasks: Vec<TransferTask>,
    pub pending_conflict: Option<ConflictPrompt>,
    pub channel_ready: bool,
}

/// Resolved conflict choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    Rename,
    Cancel,
}

impl ConflictChoice {
    pub fn key(self) -> &'static str {
        match self {
            Self::Overwrite => "overwrite",
            Self::Skip => "skip",
            Self::Rename => "rename",
            Self::Cancel => "cancel",
        }
    }
}

/// Formats bytes as `B`, `KB`, `MB`, `GB` with one decimal above 1 KB.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if value < KB * KB {
        format!("{:.1} KB", value / KB)
    } else if value < KB * KB * KB {
        format!("{:.1} MB", value / (KB * KB))
    } else {
        format!("{:.1} GB", value / (KB * KB * KB))
    }
}

/// Formats a transfer speed (`—` when not running).
pub fn format_speed(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "—".to_string();
    }
    if bps < 1024.0 {
        format!("{bps:.0} B/s")
    } else if bps < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bps / 1024.0)
    } else if bps < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB/s", bps / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Formats an estimated remaining time.
pub fn format_eta(secs: Option<u64>) -> String {
    match secs {
        Some(0) => "剩 0 秒".to_string(),
        Some(s) if s < 60 => format!("剩 {s} 秒"),
        Some(s) if s < 3600 => format!("剩 {} 分", s / 60),
        Some(s) if s < 3600 * 100 => format!("剩 {} 小时", s / 3600),
        Some(_) => "剩 >99 小时".to_string(),
        None => "—".to_string(),
    }
}

/// Computes ETA from remaining bytes and speed (ceil to seconds).
pub fn eta_secs(remaining: u64, speed_bps: f64) -> Option<u64> {
    if remaining == 0 {
        return Some(0);
    }
    if !speed_bps.is_finite() || speed_bps <= 0.0 {
        return None;
    }
    Some(((remaining as f64) / speed_bps).ceil() as u64)
}

/// Creates a local target path from a directory and a relative path.
pub fn join_local(dir: &std::path::Path, rel: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    for part in rel.split('/') {
        if !part.is_empty() && part != "." && part != ".." {
            path.push(part);
        }
    }
    path
}

/// Generates the next automatic rename candidate: `name (1).ext`, `name (2).ext`…
pub fn auto_rename_candidate(name: &str, index: u32) -> String {
    if let Some(dot) = name.rfind('.')
        && dot > 0
    {
        let (stem, ext) = name.split_at(dot);
        return format!("{stem} ({index}){ext}");
    }
    format!("{name} ({index})")
}
