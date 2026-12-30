//! Recursive directory search with server-side filtering and throttled snapshots.
//!
//! Two engines share the same snapshot contract:
//! * [`scan_exec`]: streams GNU `find` progress (`S`) and match records over
//!   one SSH `exec` channel. The remote `find` filters by the user query; the
//!   scanner does a final Unicode lowercase check and feeds a
//!   [`SearchCollector`].
//! * [`scan_recursive`]: breadth-first scan over the control SFTP session
//!   with a small concurrency window (fallback when remote `exec` is not
//!   usable). It filters names in the worker with the same predicate. Symbolic
//!   links are never followed; depth / directory bounds still mark truncation.
//!
//! The scanner emits sorted top-K [`SearchSnapshot`]s at most every
//! [`SEARCH_SNAPSHOT_INTERVAL`] plus a final snapshot; the UI only swaps
//! snapshots and never indexes or sorts the whole tree.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use russh_sftp::client::SftpSession;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::sftp::entry::{EntryKind, FsEntry};
use crate::sftp::error::FsError;
use crate::sftp::path::{is_hidden, join_remote};
use crate::sftp::service::ExecOpener;
use crate::ssh::{ExecError, ExecEvent};

/// Maximum directory depth descended below the search root (root = 0).
/// SFTP fallback only.
pub const MAX_SEARCH_DEPTH: usize = 12;
/// Maximum number of directories read by one search (including the root).
/// SFTP fallback only.
pub const MAX_SEARCH_DIRS: usize = 1000;
/// Directory reads kept in flight at once.
pub const SEARCH_CONCURRENCY: usize = 4;
/// Maximum hits carried by one UI snapshot (display cap, not a scan limit;
/// total matches are reported separately).
pub const SEARCH_SNAPSHOT_MAX_HITS: usize = 2_000;
/// Minimum interval between snapshot events while scanning.
pub const SEARCH_SNAPSHOT_INTERVAL: Duration = Duration::from_millis(100);
/// Fixed safety ceiling for one exec stream (only guards against runaway
/// output; no longer tied to a user-configurable entry cap).
pub const EXEC_STREAM_SAFETY_BYTES: usize = 1024 * 1024 * 1024;
/// First byte printed by the remote shell before `find` runs; acknowledges
/// that the exec stream is alive even while `find` has no matches yet.
const EXEC_ACK_BYTE: u8 = 0x1e;
/// Shell prefix that prints [`EXEC_ACK_BYTE`] before the `find` command.
const EXEC_ACK_COMMAND: &str = "printf '\\036'; ";
/// Timeout for the `find --version` capability probe.
pub const EXEC_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Timeout for opening the exec channel and receiving the command reply.
pub const EXEC_OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout for the exec stream acknowledgment byte after opening.
pub const EXEC_FIRST_RECORD_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum length of one NUL-terminated `find` record.
pub const EXEC_RECORD_LIMIT: usize = 64 * 1024;
/// Probe output read limit (enough for `find --version`).
pub const EXEC_PROBE_OUTPUT_LIMIT: usize = 16 * 1024;
/// Fixed remote command used to detect GNU findutils.
pub const EXEC_PROBE_COMMAND: &str = "find --version 2>/dev/null";

/// One entry found by a recursive search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// The entry (absolute remote path in `entry.path`).
    pub entry: FsEntry,
    /// Directory of `entry` relative to the search root (`""` = root itself).
    pub relative_dir: String,
}

/// Resource limits of one scan (overridable in tests). SFTP fallback only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchLimits {
    /// Deepest directory level descended below the root.
    pub max_depth: usize,
    /// Maximum number of directories read (root included).
    pub max_dirs: usize,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            max_depth: MAX_SEARCH_DEPTH,
            max_dirs: MAX_SEARCH_DIRS,
        }
    }
}

/// Options of one recursive search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    /// Include hidden entries and descend into hidden directories.
    pub show_hidden: bool,
    /// Resource limits.
    pub limits: SearchLimits,
}

impl SearchOptions {
    /// Options with the default limits.
    pub fn new(show_hidden: bool) -> Self {
        Self {
            show_hidden,
            limits: SearchLimits::default(),
        }
    }
}

/// Sorted top-K snapshot emitted while scanning and at completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSnapshot {
    /// Best `<= SEARCH_SNAPSHOT_MAX_HITS` hits in display order.
    pub hits: Arc<[SearchHit]>,
    /// Total matching entries seen so far (may exceed `hits.len()`).
    pub matched: usize,
    /// Entries examined so far (non-hidden entries visited, matches
    /// included).
    pub scanned: usize,
    /// Results are incomplete (SFTP depth/dirs or exec stream safety cap).
    pub truncated: bool,
}

/// Final state of a finished scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanSummary {
    /// Total matching entries seen.
    pub matched: usize,
    /// Entries examined in total (non-hidden entries visited).
    pub scanned: usize,
    /// A safety bound was reached and results are incomplete.
    pub truncated: bool,
    /// The scan stopped because the cancel token fired.
    pub cancelled: bool,
}

/// Timeouts of one exec search / probe (overridable in tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecTimeouts {
    /// Capability probe timeout.
    pub probe: Duration,
    /// Channel-open + exec-reply timeout.
    pub open: Duration,
    /// Acknowledgment/first-record timeout after the stream is open.
    pub first_record: Duration,
}

impl Default for ExecTimeouts {
    fn default() -> Self {
        Self {
            probe: EXEC_PROBE_TIMEOUT,
            open: EXEC_OPEN_TIMEOUT,
            first_record: EXEC_FIRST_RECORD_TIMEOUT,
        }
    }
}

/// Outcome of the GNU find capability probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// `find --version` reported GNU findutils (exit 0).
    Gnu,
    /// Exec was rejected/failed/timed out, or `find` is not GNU find.
    Unsupported,
    /// The probe was cancelled.
    Cancelled,
}

/// Why an exec scan fell back to the SFTP engine before committing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecFallback {
    /// The server rejected the exec request.
    Rejected,
    /// Opening the exec channel or receiving the acknowledgment timed out.
    Timeout,
    /// The channel closed before any valid record arrived.
    Closed,
    /// The stream output was malformed (wrong shell/subsystem output).
    Protocol,
}

impl ExecFallback {
    /// Stable snake_case reason for logs.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::Timeout => "timeout",
            Self::Closed => "closed",
            Self::Protocol => "protocol",
        }
    }
}

/// Result of one exec search attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum ExecSearchOutcome {
    /// The stream was committed and finished.
    Finished(ScanSummary),
    /// The scan was cancelled before completing (no `SearchFinished` is sent).
    Cancelled,
    /// The exec stream was unusable before committing; fall back to
    /// [`scan_recursive`].
    Fallback(ExecFallback),
    /// A connection/transport failure; report as `SearchFailed`.
    Failed(FsError),
}

/// Quotes `value` for a POSIX shell as a single-quoted word. Returns `None`
/// when the value contains a NUL byte (cannot appear in a command line).
pub fn shell_quote(value: &str) -> Option<String> {
    if value.contains('\0') {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "'\\''")))
}

/// Escapes `query` as a literal substring pattern for GNU `find -iname`.
/// Returns `None` for empty queries or NUL bytes.
pub fn name_glob_pattern(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let mut escaped = String::with_capacity(trimmed.len() + 2);
    escaped.push('*');
    for ch in trimmed.chars() {
        if matches!(ch, '\\' | '*' | '?' | '[' | ']') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('*');
    Some(escaped)
}

/// Same case-insensitive Unicode substring predicate used by both engines and
/// by UI-side narrowing of a completed snapshot.
pub fn name_matches(name: &str, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty() || name.to_lowercase().contains(&needle)
}

/// Builds the GNU `find` command for `root` and `query`. The root path and the
/// escaped literal glob both pass through [`shell_quote`] as single shell
/// arguments; the command starts with an acknowledgment byte so the client
/// can distinguish a healthy long-running find from a dead exec stream.
pub fn gnu_find_command(root: &str, show_hidden: bool, query: &str) -> Option<String> {
    let quoted = shell_quote(root)?;
    let pattern = shell_quote(&name_glob_pattern(query)?)?;
    // Every visited non-hidden entry produces exactly one NUL-terminated
    // record: matching entries carry `-printf` attributes, others a two-byte
    // `S\0` progress marker so the client can report a live scanned count.
    let find = if show_hidden {
        format!(
            "find {quoted} -mindepth 1 \\( -iname {pattern} -printf '%y\\t%s\\t%T@\\t%m\\t%P\\0' -o -printf 'S\\0' \\) 2>/dev/null"
        )
    } else {
        format!(
            "find {quoted} -mindepth 1 \\( -name '.*' -prune \\) -o \\( -iname {pattern} -printf '%y\\t%s\\t%T@\\t%m\\t%P\\0' -o -printf 'S\\0' \\) 2>/dev/null"
        )
    };
    Some(format!("{EXEC_ACK_COMMAND}{find}"))
}

/// `true` when `find --version` output identifies GNU findutils.
pub fn is_gnu_find_version(output: &[u8]) -> bool {
    String::from_utf8_lossy(output).contains("GNU findutils")
}

/// Awaits cancellation (or an already-cancelled token).
async fn wait_cancel(cancel: &mut watch::Receiver<bool>) -> bool {
    if *cancel.borrow() {
        return true;
    }
    match cancel.changed().await {
        Ok(()) => *cancel.borrow(),
        Err(_) => true,
    }
}

async fn sleep_opt(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending::<()>().await,
    }
}

async fn probe_inner(opener: &dyn ExecOpener, timeout: Duration) -> bool {
    let Some(reply) = opener.open_exec(EXEC_PROBE_COMMAND.to_string(), timeout) else {
        return false;
    };
    let Ok(Ok(mut stream)) = reply.await else {
        return false;
    };
    let mut output = Vec::new();
    loop {
        match stream.recv().await {
            Some(ExecEvent::Data(data)) => {
                let remaining = EXEC_PROBE_OUTPUT_LIMIT.saturating_sub(output.len());
                output.extend_from_slice(&data[..data.len().min(remaining)]);
                if output.len() >= EXEC_PROBE_OUTPUT_LIMIT {
                    stream.cancel();
                    return false;
                }
            }
            Some(ExecEvent::Closed {
                exit_status,
                signal,
            }) => {
                return !signal && exit_status == Some(0) && is_gnu_find_version(&output);
            }
            None => return false,
        }
    }
}

/// Probes whether the active session can run GNU `find` over `exec`.
pub async fn probe_gnu_find(
    opener: &dyn ExecOpener,
    timeout: Duration,
    cancel: &mut watch::Receiver<bool>,
) -> ProbeOutcome {
    if *cancel.borrow() {
        return ProbeOutcome::Cancelled;
    }
    let probe_timeout = timeout + Duration::from_millis(200);
    tokio::select! {
        biased;
        _ = wait_cancel(cancel) => ProbeOutcome::Cancelled,
        result = tokio::time::timeout(probe_timeout, probe_inner(opener, timeout)) => {
            if result.unwrap_or(false) {
                ProbeOutcome::Gnu
            } else {
                ProbeOutcome::Unsupported
            }
        }
    }
}

fn parse_ascii_u64(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// Parses the integer part of `%T@` (`seconds.fraction`). Negative
/// timestamps are valid but represented as `None` in [`FsEntry::modified`].
fn parse_mtime(bytes: &[u8]) -> Option<Option<u64>> {
    let (negative, rest) = match bytes.strip_prefix(b"-") {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let dot = rest.iter().position(|&b| b == b'.').unwrap_or(rest.len());
    let secs = parse_ascii_u64(&rest[..dot])?;
    if negative {
        Some(None)
    } else {
        Some(Some(secs))
    }
}

fn parse_mode(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    u32::from_str_radix(std::str::from_utf8(bytes).ok()?, 8).ok()
}

/// Parses one GNU find `-printf '%y\t%s\t%T@\t%m\t%P'` record (without the
/// trailing NUL) into a hit relative to `root`.
pub(crate) fn parse_gnu_record(record: &[u8], root: &str) -> Option<SearchHit> {
    let mut rest = record;
    let mut fields: [&[u8]; 4] = [&[]; 4];
    for field in &mut fields {
        let tab = rest.iter().position(|&b| b == b'\t')?;
        *field = &rest[..tab];
        rest = &rest[tab + 1..];
    }
    if fields[0].len() != 1 {
        return None;
    }
    let kind = match fields[0][0] {
        b'd' => EntryKind::Directory,
        b'f' => EntryKind::File,
        b'l' => EntryKind::Symlink,
        b'p' | b's' | b'b' | b'c' | b'D' => EntryKind::Other,
        _ => return None,
    };
    let size = parse_ascii_u64(fields[1])?;
    let modified = parse_mtime(fields[2])?;
    let mode = parse_mode(fields[3])?;
    let rel_bytes = rest;
    if rel_bytes.is_empty() || rel_bytes[0] == b'/' || rel_bytes.ends_with(b"/") {
        return None;
    }
    let rel = String::from_utf8_lossy(rel_bytes);
    if rel
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    let (relative_dir, name) = match rel.rfind('/') {
        Some(index) => (rel[..index].to_string(), rel[index + 1..].to_string()),
        None => (String::new(), rel.to_string()),
    };
    if name.is_empty() {
        return None;
    }
    let path = join_remote(root, &rel);
    Some(SearchHit {
        entry: FsEntry {
            name,
            path,
            kind,
            size: (kind == EntryKind::File).then_some(size),
            modified,
            mode: Some(mode),
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        },
        relative_dir,
    })
}

fn is_folder_like(entry: &FsEntry) -> bool {
    entry.kind == EntryKind::Directory || (entry.kind == EntryKind::Symlink && entry.symlink_is_dir)
}

/// A hit plus the cached keys of the recursive-search display order:
/// relative directory (lowercase, then exact bytes), folders before files,
/// Windows natural name order, exact name, path.
#[derive(Clone, Debug)]
struct RankedHit {
    hit: SearchHit,
    lc_dir: String,
    #[cfg(windows)]
    wide_name: Vec<u16>,
    #[cfg(not(windows))]
    lc_name: String,
}

impl RankedHit {
    fn new(hit: SearchHit) -> Self {
        let lc_dir = hit.relative_dir.to_lowercase();
        #[cfg(windows)]
        let wide_name = hit
            .entry
            .name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        #[cfg(not(windows))]
        let lc_name = hit.entry.name.to_lowercase();
        Self {
            hit,
            lc_dir,
            #[cfg(windows)]
            wide_name,
            #[cfg(not(windows))]
            lc_name,
        }
    }

    fn compare_order(&self, other: &Self) -> Ordering {
        self.lc_dir
            .cmp(&other.lc_dir)
            .then_with(|| self.hit.relative_dir.cmp(&other.hit.relative_dir))
            .then_with(|| is_folder_like(&other.hit.entry).cmp(&is_folder_like(&self.hit.entry)))
            .then_with(|| compare_display_names(self, other))
            .then_with(|| self.hit.entry.name.cmp(&other.hit.entry.name))
            .then_with(|| self.hit.entry.path.cmp(&other.hit.entry.path))
    }
}

impl PartialEq for RankedHit {
    fn eq(&self, other: &Self) -> bool {
        self.compare_order(other) == Ordering::Equal
    }
}

impl Eq for RankedHit {}

impl PartialOrd for RankedHit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedHit {
    fn cmp(&self, other: &Self) -> Ordering {
        self.compare_order(other)
    }
}

#[cfg(windows)]
fn compare_display_names(a: &RankedHit, b: &RankedHit) -> Ordering {
    // Same Explorer natural ordering used by the file list; UTF-16 buffers
    // are cached in `RankedHit` so repeated comparisons do not allocate.
    let ordering = unsafe { StrCmpLogicalW(a.wide_name.as_ptr(), b.wide_name.as_ptr()) };
    ordering.cmp(&0)
}

#[cfg(not(windows))]
fn compare_display_names(a: &RankedHit, b: &RankedHit) -> Ordering {
    a.lc_name.cmp(&b.lc_name)
}

#[cfg(windows)]
#[link(name = "shlwapi")]
unsafe extern "system" {
    fn StrCmpLogicalW(first: *const u16, second: *const u16) -> i32;
}

/// Background-side search aggregation: counts every match and keeps the
/// best `SEARCH_SNAPSHOT_MAX_HITS` hits in display order using a bounded
/// worst-at-root heap. Snapshots rebuild only when the top-K changed.
pub struct SearchCollector {
    heap: BinaryHeap<RankedHit>,
    matched: usize,
    scanned: usize,
    truncated: bool,
    last_hits: Arc<[SearchHit]>,
    hits_dirty: bool,
    dirty: bool,
    last_emit: tokio::time::Instant,
}

impl SearchCollector {
    /// Creates an empty collector.
    pub fn new() -> Self {
        Self {
            heap: BinaryHeap::new(),
            matched: 0,
            scanned: 0,
            truncated: false,
            last_hits: Arc::from(Vec::<SearchHit>::new()),
            hits_dirty: false,
            dirty: false,
            last_emit: tokio::time::Instant::now(),
        }
    }

    /// Records one matching entry (which was also scanned).
    pub fn record(&mut self, hit: SearchHit) {
        self.scanned = self.scanned.saturating_add(1);
        self.matched = self.matched.saturating_add(1);
        let ranked = RankedHit::new(hit);
        if self.heap.len() < SEARCH_SNAPSHOT_MAX_HITS {
            self.heap.push(ranked);
            self.hits_dirty = true;
        } else if self
            .heap
            .peek()
            .is_some_and(|worst| ranked.compare_order(worst) == Ordering::Less)
        {
            self.heap.pop();
            self.heap.push(ranked);
            self.hits_dirty = true;
        }
        self.dirty = true;
    }

    /// Records one examined entry that did not match the query.
    pub fn record_scanned(&mut self) {
        self.scanned = self.scanned.saturating_add(1);
        self.dirty = true;
    }

    /// Updates the truncation flag (SFTP limits / stream interruption).
    pub fn set_truncated(&mut self, truncated: bool) {
        if self.truncated != truncated {
            self.truncated = truncated;
            self.dirty = true;
        }
    }

    /// Total matches recorded so far.
    pub fn matched(&self) -> usize {
        self.matched
    }

    /// Total entries examined so far (matches included).
    pub fn scanned(&self) -> usize {
        self.scanned
    }

    /// When the next throttled snapshot may be emitted, if dirty.
    pub fn next_emit_at(&self) -> Option<tokio::time::Instant> {
        self.dirty
            .then(|| self.last_emit + SEARCH_SNAPSHOT_INTERVAL)
    }

    /// Takes a snapshot when dirty and the interval elapsed (or `force`).
    pub fn take_snapshot(
        &mut self,
        force: bool,
        now: tokio::time::Instant,
    ) -> Option<SearchSnapshot> {
        if !self.dirty && !force {
            return None;
        }
        if !force && now < self.last_emit + SEARCH_SNAPSHOT_INTERVAL {
            return None;
        }
        if self.hits_dirty {
            let mut refs: Vec<&RankedHit> = self.heap.iter().collect();
            refs.sort_unstable_by(|a, b| a.compare_order(b));
            let hits: Vec<SearchHit> = refs.into_iter().map(|r| r.hit.clone()).collect();
            self.last_hits = Arc::from(hits);
            self.hits_dirty = false;
        }
        self.dirty = false;
        self.last_emit = now;
        Some(SearchSnapshot {
            hits: Arc::clone(&self.last_hits),
            matched: self.matched,
            scanned: self.scanned,
            truncated: self.truncated,
        })
    }
}

impl Default for SearchCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn emit_snapshot<F: FnMut(SearchSnapshot)>(
    collector: &mut SearchCollector,
    force: bool,
    on_snapshot: &mut F,
) {
    if let Some(snapshot) = collector.take_snapshot(force, tokio::time::Instant::now()) {
        on_snapshot(snapshot);
    }
}

/// Streams GNU `find` records over an SSH `exec` channel and reports sorted
/// top-K snapshots. Falls back only while the stream is not yet committed.
pub async fn scan_exec<F>(
    opener: &dyn ExecOpener,
    root: &str,
    query: &str,
    options: SearchOptions,
    cancel: &mut watch::Receiver<bool>,
    timeouts: ExecTimeouts,
    mut on_snapshot: F,
) -> ExecSearchOutcome
where
    F: FnMut(SearchSnapshot),
{
    if *cancel.borrow() {
        return ExecSearchOutcome::Cancelled;
    }
    let Some(command) = gnu_find_command(root, options.show_hidden, query) else {
        return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
    };
    let Some(reply) = opener.open_exec(command, timeouts.open) else {
        return ExecSearchOutcome::Failed(FsError::new(crate::sftp::FsErrorKind::NotConnected));
    };
    let opened = tokio::select! {
        biased;
        _ = wait_cancel(cancel) => return ExecSearchOutcome::Cancelled,
        result = tokio::time::timeout(timeouts.open, reply) => result,
    };
    let mut stream = match opened {
        Err(_) => return ExecSearchOutcome::Fallback(ExecFallback::Timeout),
        Ok(Err(_)) => {
            return ExecSearchOutcome::Failed(FsError::new(
                crate::sftp::FsErrorKind::ConnectionLost,
            ));
        }
        Ok(Ok(Err(ExecError::NotConnected))) => {
            return ExecSearchOutcome::Failed(FsError::new(crate::sftp::FsErrorKind::NotConnected));
        }
        Ok(Ok(Err(ExecError::Rejected))) => {
            return ExecSearchOutcome::Fallback(ExecFallback::Rejected);
        }
        Ok(Ok(Err(ExecError::Timeout))) => {
            return ExecSearchOutcome::Fallback(ExecFallback::Timeout);
        }
        Ok(Ok(Err(ExecError::Transport(detail)))) => {
            return ExecSearchOutcome::Failed(FsError::with_detail(
                crate::sftp::FsErrorKind::ConnectionLost,
                detail,
            ));
        }
        Ok(Ok(Ok(stream))) => stream,
    };

    let mut collector = SearchCollector::new();
    let mut buffer: Vec<u8> = Vec::new();
    let mut discarding_oversized = false;
    let mut ack_pending = true;
    let mut committed = false;
    let mut truncated = false;
    let mut received_bytes = 0usize;
    let mut first_deadline = Some(tokio::time::Instant::now() + timeouts.first_record);

    let finish = |collector: &mut SearchCollector,
                  on_snapshot: &mut F,
                  truncated: bool|
     -> ExecSearchOutcome {
        emit_snapshot(collector, true, on_snapshot);
        ExecSearchOutcome::Finished(ScanSummary {
            matched: collector.matched(),
            scanned: collector.scanned(),
            truncated,
            cancelled: false,
        })
    };

    loop {
        let snapshot_at = collector.next_emit_at();
        let event = tokio::select! {
            biased;
            _ = wait_cancel(cancel) => {
                stream.cancel();
                return ExecSearchOutcome::Cancelled;
            }
            _ = sleep_opt(first_deadline) => {
                stream.cancel();
                return ExecSearchOutcome::Fallback(ExecFallback::Timeout);
            }
            _ = sleep_opt(snapshot_at) => {
                emit_snapshot(&mut collector, false, &mut on_snapshot);
                continue;
            }
            event = stream.recv() => event,
        };
        let Some(event) = event else {
            stream.cancel();
            if !committed {
                return ExecSearchOutcome::Fallback(ExecFallback::Closed);
            }
            truncated = true;
            return finish(&mut collector, &mut on_snapshot, truncated);
        };
        match event {
            ExecEvent::Data(chunk) => {
                received_bytes = received_bytes.saturating_add(chunk.len());
                if received_bytes > EXEC_STREAM_SAFETY_BYTES {
                    stream.cancel();
                    if !committed {
                        return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                    }
                    truncated = true;
                    return finish(&mut collector, &mut on_snapshot, truncated);
                }
                let mut data: &[u8] = &chunk;
                if ack_pending {
                    if data.is_empty() {
                        continue;
                    }
                    if data[0] != EXEC_ACK_BYTE {
                        stream.cancel();
                        return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                    }
                    ack_pending = false;
                    first_deadline = None;
                    data = &data[1..];
                }
                while !data.is_empty() {
                    if discarding_oversized {
                        if let Some(pos) = data.iter().position(|&b| b == 0) {
                            discarding_oversized = false;
                            data = &data[pos + 1..];
                        } else {
                            break;
                        }
                        continue;
                    }
                    if let Some(pos) = data.iter().position(|&b| b == 0) {
                        let mut record = std::mem::take(&mut buffer);
                        record.extend_from_slice(&data[..pos]);
                        data = &data[pos + 1..];
                        if record.len() > EXEC_RECORD_LIMIT {
                            if !committed {
                                stream.cancel();
                                return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                            }
                            continue;
                        }
                        if record.is_empty() {
                            if !committed {
                                stream.cancel();
                                return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                            }
                            continue;
                        }
                        if record.as_slice() == b"S" {
                            // Non-matching entry progress marker emitted by
                            // the remote `find -o -printf 'S\0'` branch.
                            committed = true;
                            first_deadline = None;
                            collector.record_scanned();
                            emit_snapshot(&mut collector, false, &mut on_snapshot);
                            continue;
                        }
                        match parse_gnu_record(&record, root) {
                            Some(hit) => {
                                committed = true;
                                first_deadline = None;
                                if name_matches(&hit.entry.name, query) {
                                    collector.record(hit);
                                } else {
                                    collector.record_scanned();
                                }
                                emit_snapshot(&mut collector, false, &mut on_snapshot);
                            }
                            None => {
                                if !committed {
                                    stream.cancel();
                                    return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                                }
                            }
                        }
                    } else if buffer.len() + data.len() > EXEC_RECORD_LIMIT {
                        if !committed {
                            stream.cancel();
                            return ExecSearchOutcome::Fallback(ExecFallback::Protocol);
                        }
                        buffer.clear();
                        discarding_oversized = true;
                        data = &[];
                    } else {
                        buffer.extend_from_slice(data);
                        data = &[];
                    }
                }
            }
            ExecEvent::Closed {
                exit_status,
                signal,
            } => {
                if !committed {
                    if buffer.is_empty()
                        && !discarding_oversized
                        && !signal
                        && exit_status == Some(0)
                    {
                        return finish(&mut collector, &mut on_snapshot, truncated);
                    }
                    return ExecSearchOutcome::Fallback(if buffer.is_empty() {
                        ExecFallback::Closed
                    } else {
                        ExecFallback::Protocol
                    });
                }
                if signal || !matches!(exit_status, Some(0) | Some(1)) {
                    truncated = true;
                }
                return finish(&mut collector, &mut on_snapshot, truncated);
            }
        }
    }
}

struct DirJob {
    path: String,
    relative_dir: String,
    depth: usize,
}

async fn read_entries(sftp: &SftpSession, path: &str) -> Result<Vec<FsEntry>, FsError> {
    let read_dir = sftp.read_dir(path).await.map_err(FsError::from)?;
    let mut entries = Vec::new();
    for entry in read_dir {
        let name = entry.file_name();
        let entry_path = join_remote(path, &name);
        let metadata = entry.metadata();
        // No symlink target resolution here: attrs come straight from the
        // directory listing to keep the scan to one round trip per directory.
        entries.push(FsEntry::from_attributes(&name, &entry_path, &metadata));
    }
    Ok(entries)
}

/// Recursively scans `root`, filters entry names by `query` and reports
/// throttled top-K snapshots. Only an unreadable root fails the scan (`Err`);
/// unreadable subdirectories are counted and skipped.
pub async fn scan_recursive<F>(
    sftp: Arc<SftpSession>,
    root: &str,
    query: &str,
    options: SearchOptions,
    cancel: &mut watch::Receiver<bool>,
    mut on_snapshot: F,
) -> Result<ScanSummary, FsError>
where
    F: FnMut(SearchSnapshot),
{
    let limits = options.limits;
    let mut queue: VecDeque<DirJob> = VecDeque::new();
    queue.push_back(DirJob {
        path: root.to_string(),
        relative_dir: String::new(),
        depth: 0,
    });
    let mut join_set: JoinSet<(DirJob, Result<Vec<FsEntry>, FsError>)> = JoinSet::new();
    let mut collector = SearchCollector::new();
    let mut scheduled_dirs = 0usize;
    let mut truncated = false;

    if *cancel.borrow() {
        return Ok(ScanSummary {
            matched: 0,
            scanned: 0,
            truncated: false,
            cancelled: true,
        });
    }

    loop {
        while join_set.len() < SEARCH_CONCURRENCY && !queue.is_empty() && !truncated {
            if scheduled_dirs >= limits.max_dirs {
                truncated = true;
                queue.clear();
                break;
            }
            let job = queue.pop_front().expect("queue checked non-empty");
            scheduled_dirs += 1;
            let sftp = Arc::clone(&sftp);
            join_set.spawn(async move {
                let result = read_entries(&sftp, &job.path).await;
                (job, result)
            });
        }
        if join_set.is_empty() {
            break;
        }

        let snapshot_at = collector.next_emit_at();
        let joined = tokio::select! {
            biased;
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    join_set.abort_all();
                    return Ok(ScanSummary {
                        matched: collector.matched(),
                        scanned: collector.scanned(),
                        truncated,
                        cancelled: true,
                    });
                }
                continue;
            }
            _ = sleep_opt(snapshot_at) => {
                emit_snapshot(&mut collector, false, &mut on_snapshot);
                continue;
            }
            joined = join_set.join_next() => joined,
        };
        let Some(Ok((job, result))) = joined else {
            continue;
        };
        match result {
            Ok(entries) => {
                for entry in entries {
                    if !options.show_hidden && is_hidden(&entry.name) {
                        continue;
                    }
                    if entry.kind == EntryKind::Directory {
                        if job.depth < limits.max_depth {
                            let relative_dir = if job.relative_dir.is_empty() {
                                entry.name.clone()
                            } else {
                                format!("{}/{}", job.relative_dir, entry.name)
                            };
                            queue.push_back(DirJob {
                                path: entry.path.clone(),
                                relative_dir,
                                depth: job.depth + 1,
                            });
                        } else {
                            // A subdirectory exists below the depth limit.
                            truncated = true;
                        }
                    }
                    if name_matches(&entry.name, query) {
                        collector.record(SearchHit {
                            entry,
                            relative_dir: job.relative_dir.clone(),
                        });
                    } else {
                        collector.record_scanned();
                    }
                }
            }
            Err(error) => {
                if job.depth == 0 {
                    join_set.abort_all();
                    return Err(error);
                }
                // Unreadable subdirectory: skip it and keep scanning.
            }
        }
        collector.set_truncated(truncated);
        emit_snapshot(&mut collector, false, &mut on_snapshot);
    }

    if *cancel.borrow() {
        return Ok(ScanSummary {
            matched: collector.matched(),
            scanned: collector.scanned(),
            truncated,
            cancelled: true,
        });
    }
    collector.set_truncated(truncated);
    emit_snapshot(&mut collector, true, &mut on_snapshot);
    Ok(ScanSummary {
        matched: collector.matched(),
        scanned: collector.scanned(),
        truncated,
        cancelled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::entry::FsEntry;

    fn hit(name: &str, relative_dir: &str, kind: EntryKind) -> SearchHit {
        let path = if relative_dir.is_empty() {
            format!("/root/{name}")
        } else {
            format!("/root/{relative_dir}/{name}")
        };
        SearchHit {
            entry: FsEntry {
                name: name.to_string(),
                path,
                kind,
                size: (kind == EntryKind::File).then_some(1),
                modified: None,
                mode: None,
                symlink_target: None,
                symlink_resolved: None,
                symlink_is_dir: false,
            },
            relative_dir: relative_dir.to_string(),
        }
    }

    #[test]
    fn shell_quote_handles_special_characters() {
        assert_eq!(shell_quote("/srv/data").unwrap(), "'/srv/data'");
        assert_eq!(shell_quote("/a b/c").unwrap(), "'/a b/c'");
        assert_eq!(shell_quote("/it's").unwrap(), "'/it'\\''s'");
        let tricky = "$HOME `cmd` \"q\" \\ \n";
        assert_eq!(shell_quote(tricky).unwrap(), format!("'{tricky}'"));
        assert_eq!(shell_quote("a\0b"), None);
    }

    #[test]
    fn name_glob_pattern_escapes_literals() {
        assert_eq!(name_glob_pattern("read").as_deref(), Some("*read*"));
        assert_eq!(name_glob_pattern("  read  ").as_deref(), Some("*read*"));
        assert_eq!(
            name_glob_pattern("a*b?c[d]e\\f").as_deref(),
            Some("*a\\*b\\?c\\[d\\]e\\\\f*")
        );
        assert_eq!(
            name_glob_pattern("'\"$()`\n中文").as_deref(),
            Some("*'\"$()`\n中文*")
        );
        assert_eq!(name_glob_pattern(""), None);
        assert_eq!(name_glob_pattern("   "), None);
        assert_eq!(name_glob_pattern("a\0b"), None);
    }

    #[test]
    fn find_command_templates_are_fixed_and_quoted() {
        let hidden = gnu_find_command("/srv/it's", false, "read").unwrap();
        assert_eq!(
            hidden,
            "printf '\\036'; find '/srv/it'\\''s' -mindepth 1 \\( -name '.*' -prune \\) -o \\( -iname '*read*' -printf '%y\\t%s\\t%T@\\t%m\\t%P\\0' -o -printf 'S\\0' \\) 2>/dev/null"
        );
        assert!(!hidden.contains("-maxdepth"));

        let shown = gnu_find_command("/srv", true, "a*b").unwrap();
        assert_eq!(
            shown,
            "printf '\\036'; find '/srv' -mindepth 1 \\( -iname '*a\\*b*' -printf '%y\\t%s\\t%T@\\t%m\\t%P\\0' -o -printf 'S\\0' \\) 2>/dev/null"
        );
        assert!(!shown.contains("-prune"));

        // Quotes/shell syntax in the query stay inside the single-quoted
        // `-iname` argument and are escaped as glob literals.
        let tricky = gnu_find_command("/srv", false, "'; rm -rf / #*").unwrap();
        assert!(
            tricky.contains(r"-iname '*'\''; rm -rf / #\**'"),
            "{tricky}"
        );
        assert!(tricky.ends_with(" 2>/dev/null"));

        assert!(gnu_find_command("/srv\0x", false, "read").is_none());
        assert!(gnu_find_command("/srv", false, "a\0b").is_none());
        assert!(gnu_find_command("/srv", false, "").is_none());
        assert!(gnu_find_command("/srv", false, "   ").is_none());
    }

    #[test]
    fn name_matches_uses_unicode_lowercase_substring() {
        assert!(name_matches("README.md", "read"));
        assert!(name_matches("Readme_Template.md", "  READ "));
        assert!(name_matches("中文 文件.txt", "文件"));
        assert!(name_matches("Über.txt", "über"));
        assert!(!name_matches("Cargo.toml", "read"));
        assert!(name_matches("anything", ""));
        assert!(name_matches("anything", "   "));
    }

    #[test]
    fn gnu_version_detection() {
        assert!(is_gnu_find_version(b"find (GNU findutils) 4.10.0\n"));
        assert!(!is_gnu_find_version(b"find (BSD) 1.0\n"));
        assert!(!is_gnu_find_version(b""));
        assert!(!is_gnu_find_version(&[0xff, 0xfe]));
    }

    #[test]
    fn parses_gnu_records_with_attributes_and_relative_dirs() {
        let file = parse_gnu_record(
            b"f\t123\t1700000000.1234567890\t644\tdir/sub/read me.txt",
            "/root",
        )
        .unwrap();
        assert_eq!(file.relative_dir, "dir/sub");
        assert_eq!(file.entry.name, "read me.txt");
        assert_eq!(file.entry.path, "/root/dir/sub/read me.txt");
        assert_eq!(file.entry.kind, EntryKind::File);
        assert_eq!(file.entry.size, Some(123));
        assert_eq!(file.entry.modified, Some(1_700_000_000));
        assert_eq!(file.entry.mode, Some(0o644));

        let dir = parse_gnu_record(b"d\t4096\t1700000000.0\t755\tsub", "/root").unwrap();
        assert_eq!(dir.relative_dir, "");
        assert_eq!(dir.entry.path, "/root/sub");
        assert_eq!(dir.entry.kind, EntryKind::Directory);
        assert_eq!(dir.entry.size, None);
        assert_eq!(dir.entry.mode, Some(0o755));

        let link = parse_gnu_record(b"l\t7\t1700000000.0\t777\ta link", "/").unwrap();
        assert_eq!(link.entry.path, "/a link");
        assert_eq!(link.entry.kind, EntryKind::Symlink);
        assert_eq!(link.entry.size, None);

        let other = parse_gnu_record(b"p\t0\t1700000000.0\t600\tfifo", "/root").unwrap();
        assert_eq!(other.entry.kind, EntryKind::Other);

        let old = parse_gnu_record(b"f\t1\t-100.5\t600\told", "/root").unwrap();
        assert_eq!(old.entry.modified, None);
    }

    #[test]
    fn parses_paths_with_tabs_and_newlines() {
        let hit = parse_gnu_record(b"f\t1\t1700000000.0\t644\tdir/a\tb\nc.txt", "/root").unwrap();
        assert_eq!(hit.relative_dir, "dir");
        assert_eq!(hit.entry.name, "a\tb\nc.txt");
        assert_eq!(hit.entry.path, "/root/dir/a\tb\nc.txt");
    }

    #[test]
    fn rejects_malformed_records() {
        assert!(parse_gnu_record(b"", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644", "/root").is_none());
        assert!(parse_gnu_record(b"x\t1\t2\t644\tname", "/root").is_none());
        assert!(parse_gnu_record(b"f\tnan\t2\t644\tname", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\tnan\t644\tname", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t8\tname", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644\t", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644\t/abs", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644\ta//b", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644\ta/../b", "/root").is_none());
        assert!(parse_gnu_record(b"f\t1\t2\t644\tdir/", "/root").is_none());
        assert!(parse_gnu_record(b"ff\t1\t2\t644\tname", "/root").is_none());
    }

    #[test]
    fn collector_orders_groups_folders_and_names() {
        let mut collector = SearchCollector::new();
        collector.record(hit("zeta", "", EntryKind::Directory));
        collector.record(hit("a.txt", "", EntryKind::File));
        collector.record(hit("sub.txt", "src", EntryKind::File));
        collector.record(hit("beta", "src", EntryKind::Directory));
        collector.record(hit("root.txt", "Docs", EntryKind::File));
        collector.record(hit("nested.txt", "src/ui", EntryKind::File));
        collector.record(hit("b.txt", "", EntryKind::File));

        let snapshot = collector
            .take_snapshot(true, tokio::time::Instant::now())
            .unwrap();
        let names: Vec<(&str, &str)> = snapshot
            .hits
            .iter()
            .map(|h| (h.relative_dir.as_str(), h.entry.name.as_str()))
            .collect();
        // "" < "docs" < "src" < "src/ui" (lowercase directory grouping);
        // folders before files inside a directory; natural/lexicographic
        // names inside the same kind.
        assert_eq!(
            names,
            vec![
                ("", "zeta"),
                ("", "a.txt"),
                ("", "b.txt"),
                ("Docs", "root.txt"),
                ("src", "beta"),
                ("src", "sub.txt"),
                ("src/ui", "nested.txt"),
            ]
        );
        assert_eq!(snapshot.matched, 7);
        assert_eq!(snapshot.scanned, 7);
        assert!(!snapshot.truncated);
    }

    #[cfg(windows)]
    #[test]
    fn collector_uses_explorer_natural_name_order() {
        let mut collector = SearchCollector::new();
        collector.record(hit("file10.txt", "", EntryKind::File));
        collector.record(hit("file2.txt", "", EntryKind::File));
        collector.record(hit("File1.txt", "", EntryKind::File));
        let snapshot = collector
            .take_snapshot(true, tokio::time::Instant::now())
            .unwrap();
        let names: Vec<&str> = snapshot
            .hits
            .iter()
            .map(|h| h.entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["File1.txt", "file2.txt", "file10.txt"]);
    }

    #[test]
    fn collector_keeps_top_k_counts_all_and_reuses_unchanged_hits() {
        let now = tokio::time::Instant::now();
        let mut collector = SearchCollector::new();
        // Insert in reverse so replacements happen for every better item.
        for index in (0..2_010).rev() {
            collector.record(hit(&format!("file-{index:05}.txt"), "", EntryKind::File));
        }
        assert_eq!(collector.matched(), 2_010);
        let first = collector.take_snapshot(true, now).unwrap();
        assert_eq!(first.matched, 2_010);
        assert_eq!(first.scanned, 2_010);
        assert_eq!(first.hits.len(), SEARCH_SNAPSHOT_MAX_HITS);
        assert_eq!(first.hits.first().unwrap().entry.name, "file-00000.txt");
        assert_eq!(first.hits.last().unwrap().entry.name, "file-01999.txt");

        // A worse item only bumps `matched`; the hits Arc is reused.
        collector.record(hit("zzzz-extra.txt", "", EntryKind::File));
        let second = collector
            .take_snapshot(true, now + Duration::from_secs(1))
            .unwrap();
        assert_eq!(second.matched, 2_011);
        assert_eq!(second.scanned, 2_011);
        assert!(Arc::ptr_eq(&first.hits, &second.hits));

        // A better item replaces the worst hit and rebuilds the snapshot.
        collector.record(hit("a.txt", "", EntryKind::File));
        let third = collector
            .take_snapshot(true, now + Duration::from_secs(2))
            .unwrap();
        assert_eq!(third.matched, 2_012);
        assert_eq!(third.scanned, 2_012);
        assert!(!Arc::ptr_eq(&first.hits, &third.hits));
        assert_eq!(third.hits.len(), SEARCH_SNAPSHOT_MAX_HITS);
        assert_eq!(third.hits[0].entry.name, "a.txt");
        assert_eq!(third.hits.last().unwrap().entry.name, "file-01998.txt");
    }

    #[test]
    fn collector_counts_matches_beyond_old_entry_limit() {
        let now = tokio::time::Instant::now();
        let mut collector = SearchCollector::new();
        for index in 0..100_000 {
            collector.record(hit(&format!("file-{index:06}.txt"), "", EntryKind::File));
        }
        let snapshot = collector.take_snapshot(true, now).unwrap();
        assert_eq!(snapshot.matched, 100_000);
        assert_eq!(snapshot.scanned, 100_000);
        assert_eq!(snapshot.hits.len(), SEARCH_SNAPSHOT_MAX_HITS);
        assert_eq!(snapshot.hits.first().unwrap().entry.name, "file-000000.txt");
        assert_eq!(snapshot.hits.last().unwrap().entry.name, "file-001999.txt");
        assert!(!snapshot.truncated);
    }

    #[test]
    fn collector_throttles_snapshots_until_dirty_or_forced() {
        let base = tokio::time::Instant::now();
        let mut collector = SearchCollector::new();
        assert!(collector.next_emit_at().is_none());
        assert!(collector.take_snapshot(false, base).is_none());

        collector.record(hit("a.txt", "", EntryKind::File));
        assert!(collector.next_emit_at().is_some());
        assert!(
            collector
                .take_snapshot(false, base + Duration::from_millis(10))
                .is_none(),
            "snapshot must wait for the interval"
        );
        let first = collector
            .take_snapshot(false, base + Duration::from_millis(150))
            .unwrap();
        assert_eq!(first.hits.len(), 1);
        assert!(collector.next_emit_at().is_none());
        assert!(
            collector
                .take_snapshot(false, base + Duration::from_millis(500))
                .is_none(),
            "nothing dirty: no duplicate snapshot"
        );

        collector.record(hit("b.txt", "", EntryKind::File));
        // Last emit was at base+150ms, so base+200ms is still throttled.
        assert!(
            collector
                .take_snapshot(false, base + Duration::from_millis(200))
                .is_none()
        );
        let forced = collector
            .take_snapshot(true, base + Duration::from_millis(200))
            .unwrap();
        assert_eq!(forced.matched, 2);
        assert_eq!(forced.hits.len(), 2);

        collector.record_scanned();
        collector.record_scanned();
        collector.set_truncated(true);
        assert!(collector.next_emit_at().is_some());
        let progress = collector
            .take_snapshot(false, base + Duration::from_millis(400))
            .unwrap();
        assert_eq!(progress.scanned, 4);
        assert_eq!(progress.matched, 2);
        assert!(progress.truncated);
        assert!(Arc::ptr_eq(&forced.hits, &progress.hits));
    }
}
