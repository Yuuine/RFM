//! Search-box state and pure matching helpers (unit tested).
//!
//! The search box always filters the current directory locally (the existing
//! [`crate::ui::remote::files::RemoteBrowser`] filter). When the search scope
//! is switched to "包含子文件夹", the worker scans/matches remotely and sends
//! throttled top-K snapshots ([`crate::sftp::search::SearchSnapshot`]); the UI
//! only stores the latest snapshot, the total match count and progress flags.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{FontWeight, HighlightStyle, rgb};

use crate::sftp::{FsError, RequestId, SearchHit, is_hidden, name_matches};
use crate::ui::remote::files::{
    compare_entries_folder_then_name, format_size_bytes, selected_file_totals,
};
use crate::ui::style::palette::{PRIMARY, PRIMARY_SOFT};

/// Which portion of the current directory the search box covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchScope {
    /// Only the current directory (local name filter, no SFTP requests).
    #[default]
    CurrentDir,
    /// The current directory and its subdirectories (recursive search).
    Recursive,
}

impl SearchScope {
    /// Toggles between current-directory and recursive scope.
    pub fn toggled(self) -> Self {
        match self {
            SearchScope::CurrentDir => SearchScope::Recursive,
            SearchScope::Recursive => SearchScope::CurrentDir,
        }
    }
}

/// View state of the search box of one tab (runtime only, not persisted).
#[derive(Clone, Debug)]
pub struct SearchState {
    /// Current scope (kept per tab until toggled).
    pub scope: SearchScope,
    /// Root path of the current recursive search.
    pub root: String,
    /// Request id of the in-flight recursive search.
    pub request_id: Option<RequestId>,
    /// Latest top-K snapshot matching the scanned query (display order).
    pub visible: Arc<[SearchHit]>,
    /// Total matching entries seen for the current query (may exceed
    /// `visible.len()` when the top-K snapshot cap is reached).
    pub matched: usize,
    /// Entries examined so far by the active scan (matches included).
    pub scanned: usize,
    /// A scan was started for `root` (in flight or finished).
    pub scan_started: bool,
    /// A scan is currently in flight.
    pub scanning: bool,
    /// The scan finished (normally or with an error).
    pub completed: bool,
    /// A safety bound (SFTP depth/dirs or stream safety cap) was reached.
    pub truncated: bool,
    /// Root-level failure of the scan.
    pub error: Option<FsError>,
    /// Trimmed query the current state/snapshot corresponds to.
    scan_query: String,
    next_request_id: RequestId,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            scope: SearchScope::CurrentDir,
            root: String::new(),
            request_id: None,
            visible: Arc::from(Vec::<SearchHit>::new()),
            matched: 0,
            scanned: 0,
            scan_started: false,
            scanning: false,
            completed: false,
            truncated: false,
            error: None,
            scan_query: String::new(),
            next_request_id: 0,
        }
    }
}

impl SearchState {
    /// Starts tracking a new scan rooted at `root` for `query` and returns its
    /// request id. The previous snapshot/count is cleared.
    pub fn begin_scan(&mut self, root: &str, query: &str) -> RequestId {
        self.next_request_id += 1;
        let request_id = self.next_request_id;
        self.root = root.to_string();
        self.scan_query = query.trim().to_string();
        self.request_id = Some(request_id);
        self.visible = Arc::from(Vec::<SearchHit>::new());
        self.matched = 0;
        self.scanned = 0;
        self.scan_started = true;
        self.scanning = true;
        self.completed = false;
        self.truncated = false;
        self.error = None;
        request_id
    }

    /// Cancels/clears the current scan state while keeping the scope and the
    /// request-id counter (so late events never match a newer scan).
    pub fn reset_scan(&mut self) {
        self.root.clear();
        self.scan_query.clear();
        self.request_id = None;
        self.visible = Arc::from(Vec::<SearchHit>::new());
        self.matched = 0;
        self.scanned = 0;
        self.scan_started = false;
        self.scanning = false;
        self.completed = false;
        self.truncated = false;
        self.error = None;
    }

    /// True when the recursive results view must be shown: recursive scope
    /// and a non-empty query.
    pub fn recursive_active(&self, query: &str) -> bool {
        self.scope == SearchScope::Recursive && !query.trim().is_empty()
    }

    /// A scan for `root` is in flight or completed (its state is valid).
    pub fn covers_root(&self, root: &str) -> bool {
        self.scan_started && self.root == root
    }

    /// True when the current state already belongs to `root`/`query`
    /// (in flight or completed), e.g. trailing-space-only input changes.
    pub fn is_current_for(&self, root: &str, query: &str) -> bool {
        self.covers_root(root)
            && self.scan_query.trim().to_lowercase() == query.trim().to_lowercase()
            && (self.scanning || self.completed)
    }

    /// True when an engine event for `request_id` still belongs to the
    /// recursive view currently displayed for `root`/`query`.
    pub fn accepts_event_for_view(&self, request_id: RequestId, root: &str, query: &str) -> bool {
        self.request_id == Some(request_id)
            && self.recursive_active(query)
            && self.is_current_for(root, query)
    }

    /// Waiting for first results (debounce pending or scan in flight).
    pub fn is_pending(&self) -> bool {
        self.error.is_none() && !self.completed
    }

    /// Accepts a snapshot, replacing the visible list and pruning selection
    /// to the snapshot paths.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_snapshot(
        &mut self,
        request_id: RequestId,
        hits: Arc<[SearchHit]>,
        matched: usize,
        scanned: usize,
        truncated: bool,
        selection: &mut BTreeSet<String>,
        anchor: &mut Option<String>,
    ) -> bool {
        if self.request_id != Some(request_id) {
            return false;
        }
        self.visible = hits;
        self.matched = matched;
        self.scanned = scanned;
        self.truncated = truncated;
        self.prune_selection(selection, anchor);
        true
    }

    /// Accepts the scan-finished event.
    pub fn accept_finished(
        &mut self,
        request_id: RequestId,
        matched: usize,
        scanned: usize,
        truncated: bool,
    ) -> bool {
        if self.request_id != Some(request_id) {
            return false;
        }
        self.request_id = None;
        self.scanning = false;
        self.completed = true;
        self.matched = matched;
        self.scanned = scanned;
        self.truncated = truncated;
        true
    }

    /// Accepts a scan failure for `root`.
    pub fn accept_failed(&mut self, request_id: RequestId, root: &str, error: FsError) -> bool {
        if self.request_id != Some(request_id) || self.root != root {
            return false;
        }
        self.request_id = None;
        self.scanning = false;
        self.completed = true;
        self.visible = Arc::from(Vec::<SearchHit>::new());
        self.matched = 0;
        self.scanned = 0;
        self.truncated = false;
        self.error = Some(error);
        true
    }

    /// Marks the in-flight scan as failed locally (e.g. the service channel
    /// is closed).
    pub fn fail_scan(&mut self, request_id: RequestId, error: FsError) {
        if self.request_id == Some(request_id) {
            self.request_id = None;
            self.scanning = false;
            self.completed = true;
            self.visible = Arc::from(Vec::<SearchHit>::new());
            self.matched = 0;
            self.scanned = 0;
            self.truncated = false;
            self.error = Some(error);
        }
    }

    /// True when a new query can be answered by filtering the current
    /// snapshot: completed without error, same root, snapshot holds every
    /// match, and the lowercased new query extends the scanned query.
    pub fn can_narrow_locally(&self, root: &str, new_query: &str) -> bool {
        if !(self.scan_started
            && self.completed
            && !self.scanning
            && self.error.is_none()
            && self.root == root
            && self.matched == self.visible.len())
        {
            return false;
        }
        let previous = self.scan_query.trim().to_lowercase();
        let next = new_query.trim().to_lowercase();
        !previous.is_empty() && next.starts_with(&previous)
    }

    /// Filters the complete current snapshot down to `new_query` without a
    /// remote rescan. Caller must check [`Self::can_narrow_locally`] first.
    pub fn narrow_to(
        &mut self,
        new_query: &str,
        selection: &mut BTreeSet<String>,
        anchor: &mut Option<String>,
    ) -> bool {
        if !self.can_narrow_locally(&self.root.clone(), new_query) {
            return false;
        }
        let filtered: Vec<SearchHit> = self
            .visible
            .iter()
            .filter(|hit| name_matches(&hit.entry.name, new_query))
            .cloned()
            .collect();
        self.visible = Arc::from(filtered);
        self.matched = self.visible.len();
        self.scan_query = new_query.trim().to_string();
        self.prune_selection(selection, anchor);
        true
    }

    fn prune_selection(&self, selection: &mut BTreeSet<String>, anchor: &mut Option<String>) {
        if selection.is_empty() && anchor.is_none() {
            return;
        }
        // Selections are usually tiny; scan the snapshot directly instead of
        // building a path set on every throttled snapshot.
        let contains = |path: &str| {
            self.visible
                .iter()
                .any(|hit| hit.entry.path.eq_ignore_ascii_case(path) && hit.entry.path == path)
        };
        if selection.len() <= 8 {
            selection.retain(|path| contains(path));
            if let Some(current) = anchor.as_ref()
                && !contains(current)
            {
                *anchor = None;
            }
            return;
        }
        let visible_paths: BTreeSet<&str> = self
            .visible
            .iter()
            .map(|hit| hit.entry.path.as_str())
            .collect();
        selection.retain(|path| visible_paths.contains(path.as_str()));
        if let Some(current) = anchor.as_ref()
            && !visible_paths.contains(current.as_str())
        {
            *anchor = None;
        }
    }

    /// Index of a path in the visible hit rows.
    pub fn visible_index_of(&self, path: &str) -> Option<usize> {
        self.visible.iter().position(|hit| hit.entry.path == path)
    }

    /// Handles a left click on visible search row `index` (Ctrl/Shift).
    pub fn click_row(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        selection: &mut BTreeSet<String>,
        anchor: &mut Option<String>,
    ) {
        let Some(hit) = self.visible.get(index) else {
            return;
        };
        let path = hit.entry.path.clone();
        if shift {
            let anchor_path = anchor.clone().unwrap_or_else(|| path.clone());
            let anchor_index = self
                .visible_index_of(&anchor_path)
                .unwrap_or(index)
                .min(self.visible.len() - 1);
            let (lo, hi) = if anchor_index <= index {
                (anchor_index, index)
            } else {
                (index, anchor_index)
            };
            if !ctrl {
                selection.clear();
            }
            for hit in &self.visible[lo..=hi] {
                selection.insert(hit.entry.path.clone());
            }
            *anchor = Some(anchor_path);
        } else if ctrl {
            if !selection.remove(&path) {
                selection.insert(path.clone());
            }
            *anchor = Some(path);
        } else {
            selection.clear();
            selection.insert(path.clone());
            *anchor = Some(path);
        }
    }

    /// Selects a single search row without modifiers (right-click).
    pub fn select_only(
        &mut self,
        index: usize,
        selection: &mut BTreeSet<String>,
        anchor: &mut Option<String>,
    ) {
        if let Some(hit) = self.visible.get(index) {
            selection.clear();
            selection.insert(hit.entry.path.clone());
            *anchor = Some(hit.entry.path.clone());
        }
    }

    /// Selects every visible search row (Ctrl+A).
    pub fn select_all(&mut self, selection: &mut BTreeSet<String>, anchor: &mut Option<String>) {
        *selection = self
            .visible
            .iter()
            .map(|hit| hit.entry.path.clone())
            .collect();
        if anchor.is_none() {
            *anchor = self.visible.first().map(|hit| hit.entry.path.clone());
        }
    }

    /// Selected hits in visible order.
    pub fn selected_hits(&self, selection: &BTreeSet<String>) -> Vec<SearchHit> {
        self.visible
            .iter()
            .filter(|hit| selection.contains(&hit.entry.path))
            .cloned()
            .collect()
    }

    /// Drops a deleted path from the snapshot and decrements the total when
    /// it was present.
    pub fn remove_path(&mut self, path: &str) {
        if !self.visible.iter().any(|hit| hit.entry.path == path) {
            return;
        }
        let remaining: Vec<SearchHit> = self
            .visible
            .iter()
            .filter(|hit| hit.entry.path != path)
            .cloned()
            .collect();
        self.visible = Arc::from(remaining);
        self.matched = self.matched.saturating_sub(1);
    }
}

/// Filters and orders hits for a query: case-insensitive substring match on
/// the entry name, grouped by relative directory, folders before files and
/// natural name order inside each directory.
///
/// Kept as a standalone helper for tests/scenarios; the runtime order is
/// produced by the worker-side search collector.
pub fn visible_hits(hits: &[SearchHit], query: &str, show_hidden: bool) -> Vec<SearchHit> {
    let needle = query.trim().to_lowercase();
    let mut matched: Vec<(String, SearchHit)> = hits
        .iter()
        .filter(|hit| show_hidden || !is_hidden(&hit.entry.name))
        .filter(|hit| needle.is_empty() || name_matches(&hit.entry.name, query))
        .map(|hit| (hit.relative_dir.to_lowercase(), hit.clone()))
        .collect();
    matched.sort_by(|(dir_a, a), (dir_b, b)| {
        dir_a
            .cmp(dir_b)
            .then_with(|| a.relative_dir.cmp(&b.relative_dir))
            .then_with(|| compare_entries_folder_then_name(&a.entry, &b.entry))
    });
    matched.into_iter().map(|(_, hit)| hit).collect()
}

/// All non-overlapping case-insensitive occurrences of `query` in `text` as
/// byte ranges on character boundaries (multi-byte safe).
pub fn find_match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.trim().to_lowercase().chars().collect();
    if needle.is_empty() || text.is_empty() {
        return Vec::new();
    }
    // Fold every source character to its lowercase expansion, remembering the
    // byte span of the source character in `text`.
    let mut folded: Vec<(char, usize, usize)> = Vec::new();
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            folded.push((lower, start, end));
        }
    }
    let mut ranges = Vec::new();
    let mut index = 0;
    while index + needle.len() <= folded.len() {
        let is_match = folded[index..index + needle.len()]
            .iter()
            .map(|(ch, _, _)| *ch)
            .eq(needle.iter().copied());
        if is_match {
            let start = folded[index].1;
            let end = folded[index + needle.len() - 1].2;
            ranges.push(start..end);
            index += needle.len();
        } else {
            index += 1;
        }
    }
    ranges
}

/// Highlight style for filename matches: primary text on the soft primary
/// background, semibold.
pub fn match_highlight_style() -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(PRIMARY).into()),
        background_color: Some(rgb(PRIMARY_SOFT).into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    }
}

/// Live recursive-search progress text shown by the bottom status-bar pill:
/// `匹配 N 个 （显示前 M 个） 已扫描 S 个项目`.
pub fn progress_summary(search: &SearchState) -> String {
    let mut text = format!("匹配 {} 个", search.matched);
    if search.matched > search.visible.len() {
        text.push_str(&format!(" （显示前 {} 个）", search.visible.len()));
    }
    text.push_str(&format!(" 已扫描 {} 个项目", search.scanned));
    text
}

/// Status-bar text of the active search, or `None` without a query.
pub fn status_summary(
    search: &SearchState,
    query: &str,
    total_entries: usize,
    dir_visible: usize,
) -> Option<String> {
    if query.trim().is_empty() {
        return None;
    }
    match search.scope {
        SearchScope::CurrentDir => Some(format!("找到 {dir_visible} / 共 {total_entries} 项")),
        SearchScope::Recursive => {
            if let Some(error) = &search.error {
                return Some(format!("搜索失败：{}", error.user_message()));
            }
            Some(progress_summary(search))
        }
    }
}

/// Selection summary (count + regular-file size) for recursive search rows.
pub fn selected_summary(visible: &[SearchHit], selection: &BTreeSet<String>) -> String {
    let count = selection.len();
    if count == 0 {
        return String::new();
    }
    let (file_count, bytes) = selected_file_totals(visible.iter().map(|hit| &hit.entry), selection);
    if file_count > 0 {
        format!("已选 {count} 项 ({})", format_size_bytes(bytes))
    } else {
        format!("已选 {count} 项")
    }
}

/// Folder-relative directory label for a hit (`当前目录` for root-level hits).
pub fn hit_dir_label(relative_dir: &str) -> String {
    if relative_dir.is_empty() {
        "当前目录".to_string()
    } else {
        relative_dir.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::{EntryKind, FsEntry};

    fn entry(name: &str, relative_dir: &str, kind: EntryKind, size: Option<u64>) -> SearchHit {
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
                size,
                modified: None,
                mode: None,
                symlink_target: None,
                symlink_resolved: None,
                symlink_is_dir: false,
            },
            relative_dir: relative_dir.to_string(),
        }
    }

    fn snapshot(hits: Vec<SearchHit>) -> Arc<[SearchHit]> {
        Arc::from(hits)
    }

    #[test]
    fn match_ranges_are_case_insensitive_and_non_overlapping() {
        assert_eq!(find_match_ranges("Report-2026.txt", "rep"), vec![0..3]);
        assert_eq!(find_match_ranges("a.log.A.LOG", "log"), vec![2..5, 8..11]);
        assert_eq!(find_match_ranges("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(find_match_ranges("abc", "  B "), vec![1..2]);
        assert!(find_match_ranges("abc", "").is_empty());
        assert!(find_match_ranges("abc", "zzz").is_empty());
    }

    #[test]
    fn match_ranges_handle_multibyte_text() {
        let text = "中文报告.TXT";
        let ranges = find_match_ranges(text, "txt");
        assert_eq!(ranges, vec![13..16]);
        assert_eq!(&text[ranges[0].clone()], "TXT");

        let ranges = find_match_ranges("目录/文件-报告.pdf", "文件");
        assert_eq!(ranges.len(), 1);
        assert_eq!(&"目录/文件-报告.pdf"[ranges[0].clone()], "文件");
    }

    #[test]
    fn match_ranges_cover_full_precomposed_characters() {
        let text = "ÜBER-über";
        let ranges = find_match_ranges(text, "über");
        assert_eq!(ranges.len(), 2);
        assert_eq!(&text[ranges[0].clone()], "ÜBER");
        assert_eq!(&text[ranges[1].clone()], "über");
    }

    #[test]
    fn visible_hits_filter_and_order_by_directory_then_name() {
        let hits = vec![
            entry("zeta.txt", "src/ui", EntryKind::File, Some(1)),
            entry("README.md", "", EntryKind::File, Some(1)),
            entry("alpha", "src", EntryKind::Directory, None),
            entry("Beta.txt", "src", EntryKind::File, Some(1)),
            entry(".hidden.txt", "src", EntryKind::File, Some(1)),
            entry("gamma.txt", "", EntryKind::File, Some(1)),
        ];

        let txt = visible_hits(&hits, "TXT", false);
        let names: Vec<&str> = txt.iter().map(|hit| hit.entry.name.as_str()).collect();
        assert_eq!(names, vec!["gamma.txt", "Beta.txt", "zeta.txt"]);

        // Root files first, then src (folder alpha before Beta.txt), then
        // src/ui; hidden .hidden.txt is skipped.
        let all = visible_hits(&hits, "A", false);
        let names: Vec<&str> = all.iter().map(|hit| hit.entry.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["gamma.txt", "README.md", "alpha", "Beta.txt", "zeta.txt"]
        );

        let with_hidden = visible_hits(&hits, "txt", true);
        assert_eq!(with_hidden.len(), 4);
        assert!(
            with_hidden
                .iter()
                .any(|hit| hit.entry.name == ".hidden.txt")
        );

        let no_match = visible_hits(&hits, "nomatch", true);
        assert!(no_match.is_empty());
    }

    #[test]
    fn snapshots_replace_visible_prune_selection_and_reject_stale_ids() {
        let mut state = SearchState {
            scope: SearchScope::Recursive,
            ..Default::default()
        };
        let id = state.begin_scan("/root", "txt");
        assert!(state.scanning && state.is_pending());

        let first = snapshot(vec![
            entry("a.txt", "", EntryKind::File, Some(1)),
            entry("b.txt", "src", EntryKind::File, Some(2)),
        ]);
        let mut selection: BTreeSet<String> =
            ["/root/a.txt".to_string(), "/root/src/b.txt".to_string()]
                .into_iter()
                .collect();
        let mut anchor = Some("/root/src/b.txt".to_string());

        assert!(!state.accept_snapshot(
            id + 1,
            snapshot(vec![]),
            0,
            0,
            false,
            &mut selection,
            &mut anchor,
        ));
        assert!(
            state.accept_snapshot(id, first.clone(), 7, 2, false, &mut selection, &mut anchor,)
        );
        assert_eq!(state.visible.len(), 2);
        assert_eq!(state.matched, 7);
        assert_eq!(state.scanned, 2);
        assert_eq!(selection.len(), 2);

        // Replacing with a shorter snapshot prunes dropped paths.
        assert!(state.accept_snapshot(
            id,
            snapshot(vec![entry("a.txt", "", EntryKind::File, Some(1))]),
            7,
            4,
            false,
            &mut selection,
            &mut anchor,
        ));
        assert_eq!(
            selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/root/a.txt".to_string()]
        );
        assert_eq!(anchor, None);

        assert!(!state.accept_finished(id + 1, 7, 4, false));
        assert!(state.accept_finished(id, 7, 4, true));
        assert!(!state.scanning && state.completed && state.truncated);
        assert_eq!(state.request_id, None);
        // Late events for a finished scan are ignored.
        assert!(!state.accept_snapshot(
            id,
            snapshot(vec![]),
            0,
            0,
            false,
            &mut selection,
            &mut anchor,
        ));

        state.reset_scan();
        assert!(!state.scan_started && state.visible.is_empty());
        let second = state.begin_scan("/root", "txt");
        assert!(second > id);
        assert!(!state.accept_finished(id, 0, 0, false));
    }

    #[test]
    fn event_view_guard_requires_current_request_and_recursive_view() {
        let mut state = SearchState {
            scope: SearchScope::Recursive,
            ..Default::default()
        };
        let id = state.begin_scan("/root", "txt");
        assert!(state.accepts_event_for_view(id, "/root", "txt"));
        // Case/whitespace-only input changes continue the same scan.
        assert!(state.accepts_event_for_view(id, "/root", "  TXT "));
        assert!(!state.accepts_event_for_view(id + 1, "/root", "txt"));
        assert!(!state.accepts_event_for_view(id, "/other", "txt"));
        assert!(!state.accepts_event_for_view(id, "/root", "pdf"));
        assert!(!state.accepts_event_for_view(id, "/root", ""));

        state.scope = SearchScope::CurrentDir;
        assert!(!state.accepts_event_for_view(id, "/root", "txt"));
        state.scope = SearchScope::Recursive;
        state.reset_scan();
        assert!(!state.accepts_event_for_view(id, "/root", "txt"));
    }

    #[test]
    fn local_narrowing_requires_complete_snapshot_and_prefix() {
        let mut state = SearchState {
            scope: SearchScope::Recursive,
            ..Default::default()
        };
        let id = state.begin_scan("/root", "co");
        let hits = snapshot(vec![
            entry("config", "", EntryKind::File, Some(1)),
            entry("const.txt", "src", EntryKind::File, Some(2)),
        ]);
        let mut selection = BTreeSet::new();
        let mut anchor = None;
        assert!(state.accept_snapshot(id, hits, 2, 1, false, &mut selection, &mut anchor));
        assert!(!state.can_narrow_locally("/root", "config"));
        assert!(state.accept_finished(id, 2, 1, false));
        assert!(state.can_narrow_locally("/root", "config"));
        assert!(!state.can_narrow_locally("/root", "file"));
        assert!(!state.can_narrow_locally("/other", "config"));

        selection.insert("/root/const.txt".to_string());
        anchor = Some("/root/const.txt".to_string());
        assert!(state.narrow_to("config", &mut selection, &mut anchor));
        assert_eq!(state.visible.len(), 1);
        assert_eq!(state.visible[0].entry.name, "config");
        assert_eq!(state.matched, 1);
        assert!(selection.is_empty());
        assert_eq!(anchor, None);

        // A capped snapshot (matched > visible) is not safe to narrow.
        let mut capped = SearchState {
            scope: SearchScope::Recursive,
            ..Default::default()
        };
        let id = capped.begin_scan("/root", "co");
        assert!(capped.accept_snapshot(
            id,
            snapshot(vec![entry("config", "", EntryKind::File, Some(1))]),
            5_001,
            1,
            false,
            &mut selection,
            &mut anchor,
        ));
        assert!(capped.accept_finished(id, 2_001, 1, false));
        assert!(!capped.can_narrow_locally("/root", "config"));
        assert!(!capped.narrow_to("config", &mut selection, &mut anchor));
    }

    #[test]
    fn scan_failure_is_matched_by_request_and_root() {
        let mut state = SearchState::default();
        let id = state.begin_scan("/root", "txt");
        let error = FsError::new(crate::sftp::FsErrorKind::PermissionDenied);
        assert!(!state.accept_failed(id, "/other", error.clone()));
        assert!(state.accept_failed(id, "/root", error));
        assert!(state.completed && !state.scanning);
        assert!(state.error.is_some());
        assert!(!state.is_pending());
        assert_eq!(state.request_id, None);
        assert!(state.visible.is_empty());
        assert_eq!(state.matched, 0);
    }

    #[test]
    fn click_row_handles_ctrl_shift_and_select_all() {
        let mut state = SearchState {
            scope: SearchScope::Recursive,
            ..Default::default()
        };
        let id = state.begin_scan("/root", "txt");
        let mut selection = BTreeSet::new();
        let mut anchor = None;
        assert!(state.accept_snapshot(
            id,
            snapshot(vec![
                entry("a.txt", "", EntryKind::File, Some(1)),
                entry("b.txt", "", EntryKind::File, Some(2)),
                entry("c.txt", "", EntryKind::File, Some(3)),
            ]),
            3,
            1,
            false,
            &mut selection,
            &mut anchor,
        ));

        state.click_row(1, false, false, &mut selection, &mut anchor);
        assert_eq!(selection.len(), 1);
        assert!(selection.contains("/root/b.txt"));

        state.click_row(2, false, true, &mut selection, &mut anchor);
        assert_eq!(selection.len(), 2);
        assert!(selection.contains("/root/c.txt"));

        state.click_row(0, true, false, &mut selection, &mut anchor);
        assert!(selection.contains("/root/a.txt"));
        state.select_all(&mut selection, &mut anchor);
        assert_eq!(selection.len(), 3);
        let selected = state.selected_hits(&selection);
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0].entry.name, "a.txt");

        state.remove_path("/root/b.txt");
        assert_eq!(state.visible.len(), 2);
        assert_eq!(state.matched, 2);
        // Removing a path not in the snapshot leaves the count untouched.
        state.remove_path("/root/missing.txt");
        assert_eq!(state.matched, 2);
    }

    #[test]
    fn status_and_selection_summaries() {
        let mut state = SearchState::default();
        assert_eq!(status_summary(&state, "  ", 5, 5), None);
        assert_eq!(
            status_summary(&state, "txt", 10, 3).as_deref(),
            Some("找到 3 / 共 10 项")
        );

        state.scope = SearchScope::Recursive;
        let id = state.begin_scan("/root", "a");
        assert_eq!(
            status_summary(&state, "a", 10, 0).as_deref(),
            Some("匹配 0 个 已扫描 0 个项目")
        );
        let mut selection = BTreeSet::new();
        let mut anchor = None;
        assert!(state.accept_snapshot(
            id,
            snapshot(vec![
                entry("a.txt", "", EntryKind::File, Some(1024)),
                entry("dir", "src", EntryKind::Directory, None),
            ]),
            7,
            2,
            false,
            &mut selection,
            &mut anchor,
        ));
        assert_eq!(
            status_summary(&state, "a", 10, 0).as_deref(),
            Some("匹配 7 个 （显示前 2 个） 已扫描 2 个项目")
        );
        assert_eq!(state.scanned, 2);
        assert!(state.accept_finished(id, 7, 2, false));
        assert_eq!(
            status_summary(&state, "a", 10, 0).as_deref(),
            Some("匹配 7 个 （显示前 2 个） 已扫描 2 个项目")
        );

        // When every match is shown, no "显示前" suffix is appended.
        let id = state.begin_scan("/root", "a");
        assert!(state.accept_snapshot(
            id,
            snapshot(vec![entry("a.txt", "", EntryKind::File, Some(1024))]),
            1,
            2,
            false,
            &mut selection,
            &mut anchor,
        ));
        assert!(state.accept_finished(id, 1, 2, false));
        assert_eq!(
            status_summary(&state, "a", 10, 0).as_deref(),
            Some("匹配 1 个 已扫描 2 个项目")
        );

        let selection: BTreeSet<String> = ["/root/a.txt".to_string(), "/root/src/dir".to_string()]
            .into_iter()
            .collect();
        assert_eq!(
            selected_summary(&state.visible, &selection),
            "已选 2 项 (1.0 KB)"
        );
        assert_eq!(selected_summary(&state.visible, &BTreeSet::new()), "");
    }

    #[test]
    fn scope_toggles_and_dir_label() {
        assert_eq!(SearchScope::CurrentDir.toggled(), SearchScope::Recursive);
        assert_eq!(SearchScope::Recursive.toggled(), SearchScope::CurrentDir);
        assert_eq!(hit_dir_label(""), "当前目录");
        assert_eq!(hit_dir_label("src/ui"), "src/ui");
    }

    #[test]
    fn selected_summary_counts_only_regular_files_and_missing_paths() {
        let visible = vec![
            entry("dir", "", EntryKind::Directory, None),
            entry("link", "", EntryKind::Symlink, Some(50)),
            entry("empty", "", EntryKind::File, Some(0)),
            entry("no-size", "", EntryKind::File, None),
        ];
        let mut selection = BTreeSet::new();
        selection.insert("/root/dir".to_string());
        selection.insert("/root/link".to_string());
        selection.insert("/root/missing".to_string());
        assert_eq!(selected_summary(&visible, &selection), "已选 3 项");

        selection.insert("/root/empty".to_string());
        selection.insert("/root/no-size".to_string());
        assert_eq!(selected_summary(&visible, &selection), "已选 5 项 (0 B)");
        assert_eq!(selected_summary(&visible, &BTreeSet::new()), "");
    }

    #[test]
    fn selected_summary_counts_duplicate_hits_and_later_files() {
        let visible = vec![
            entry("dup.bin", "", EntryKind::File, Some(10)),
            entry("dup.bin", "", EntryKind::File, Some(20)),
            entry("tail.bin", "", EntryKind::File, Some(30)),
        ];
        let selection: BTreeSet<String> =
            ["/root/dup.bin".to_string(), "/root/tail.bin".to_string()]
                .into_iter()
                .collect();
        assert_eq!(selected_summary(&visible, &selection), "已选 2 项 (60 B)");
        assert_eq!(selected_summary(&visible, &BTreeSet::new()), "");
    }
}
