//! Pure remote-file-browser state (no GPUI), unit tested.
//!
//! Owns the directory listing of the connected session and every view-level
//! decision that does not need a window: navigation history, listing
//! request/race tracking, sorting, filtering, hidden-file visibility,
//! selection (single / Ctrl / Shift / select-all), breadcrumb segments and
//! display formatting for the size, modification time, permissions and type
//! columns. [`RemoteBrowser`] is updated by [`crate::app::AppShell`] when
//! [`crate::sftp::FsEvent`]s arrive and drives the remote view rendering.

use std::collections::BTreeSet;

use crate::config::{ColumnWidths, PermissionFormat, SortColumn, SortPreference};
use crate::sftp::{EntryKind, FsEntry, FsError, is_hidden, normalize_remote, parent_remote};
use crate::ui::shell::time::format_local_minute;

/// Minimum column width accepted from resizing (px).
pub const MIN_COLUMN_WIDTH: f32 = 48.0;
/// Maximum column width accepted from resizing (px).
pub const MAX_COLUMN_WIDTH: f32 = 1200.0;

/// Request identifier echoed by the SFTP service.
pub type RequestId = u64;

/// Which column of the remote list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    /// Name (with icon).
    Name,
    /// Size (right aligned).
    Size,
    /// Modification time.
    Modified,
    /// Permissions.
    Permission,
    /// Entry type.
    Kind,
}

impl Column {
    /// All columns in display order.
    pub const ALL: [Column; 5] = [
        Column::Name,
        Column::Size,
        Column::Modified,
        Column::Permission,
        Column::Kind,
    ];

    /// Column label in the header.
    pub fn label(self) -> &'static str {
        match self {
            Column::Name => "名称",
            Column::Size => "大小",
            Column::Modified => "修改时间",
            Column::Permission => "权限",
            Column::Kind => "类型",
        }
    }

    /// Width stored in [`ColumnWidths`].
    pub fn width(self, widths: &ColumnWidths) -> f32 {
        match self {
            Column::Name => widths.name,
            Column::Size => widths.size,
            Column::Modified => widths.modified,
            Column::Permission => widths.permission,
            Column::Kind => widths.kind,
        }
    }

    /// Mutable width slot in [`ColumnWidths`].
    pub fn width_mut(self, widths: &mut ColumnWidths) -> &mut f32 {
        match self {
            Column::Name => &mut widths.name,
            Column::Size => &mut widths.size,
            Column::Modified => &mut widths.modified,
            Column::Permission => &mut widths.permission,
            Column::Kind => &mut widths.kind,
        }
    }

    /// Sortable column mapped to its sort key, if any.
    pub fn sort_column(self) -> Option<SortColumn> {
        match self {
            Column::Name => Some(SortColumn::Name),
            Column::Size => Some(SortColumn::Size),
            Column::Modified => Some(SortColumn::Modified),
            Column::Permission => Some(SortColumn::Permission),
            Column::Kind => None,
        }
    }
}

/// Kind of an active inline editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineEditKind {
    /// Naming a freshly created folder (Esc keeps the folder).
    NewFolder,
    /// Naming a freshly created empty file (Esc keeps the file).
    NewFile,
    /// Renaming an existing entry (F2 / menu).
    Rename,
}

/// Inline editor state for one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineEdit {
    /// New folder naming or rename.
    pub kind: InlineEditKind,
    /// Directory containing the entry.
    pub parent: String,
    /// Path of the entry being edited.
    pub original_path: String,
    /// Current/original name (shown in the input initially).
    pub original_name: String,
    /// Request id of the rename in flight.
    pub request_id: Option<RequestId>,
    /// A rename request is in flight.
    pub pending: bool,
    /// Validation / server error shown beside the editor.
    pub error: Option<String>,
}

/// A directory-listing request in flight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingList {
    /// Caller-chosen request id.
    pub request_id: RequestId,
    /// Target directory (normalized).
    pub path: String,
    /// `true` for path-input probes that must not leave the current directory
    /// when they fail.
    pub probe: bool,
}

/// Result of feeding a listing event into [`RemoteBrowser`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListOutcome {
    /// A stale response for a request that was superseded; ignored.
    Ignored,
    /// The listing was accepted (navigation, refresh or path probe).
    Listed {
        /// `true` when a path-input probe succeeded and switched directory.
        probe: bool,
    },
    /// A path-input probe failed; the current directory stays unchanged.
    ProbeFailed(FsError),
    /// A navigation/refresh listing failed; the error state is shown.
    Failed(FsError),
}

/// Persistent view state of the remote file browser.
#[derive(Clone, Debug)]
pub struct RemoteBrowser {
    /// Remote home directory (`realpath(".")`).
    pub home_dir: String,
    /// Current directory (normalized absolute path).
    pub path: String,
    /// Back history stack (most recent last).
    pub back: Vec<String>,
    /// Forward history stack (most recent last).
    pub forward: Vec<String>,
    /// All entries of the current directory in server order.
    entries: Vec<FsEntry>,
    /// Entries after hidden/filter/sort, paired with display order.
    pub visible: Vec<FsEntry>,
    /// A normal listing request is pending.
    pub loading: bool,
    /// Failure of the latest listing (shows the error state).
    pub load_error: Option<FsError>,
    /// At least one directory listing has completed for the current path.
    pub loaded_once: bool,
    /// Selected entry paths (intersected with visible entries).
    pub selection: BTreeSet<String>,
    /// Shift-selection anchor path.
    pub anchor: Option<String>,
    /// Filter text (case-insensitive substring of the name).
    pub filter: String,
    /// Show dot files.
    pub show_hidden: bool,
    /// Active sort column and direction.
    pub sort: SortPreference,
    /// Column widths.
    pub column_widths: ColumnWidths,
    /// Inline rename / new-folder editor.
    pub inline_edit: Option<InlineEdit>,
    /// Rows with a delete in flight.
    pub deleting: BTreeSet<String>,
    /// Active listing request (normal navigation/refresh or path probe).
    pub pending_list: Option<PendingList>,
    /// Request id of the in-flight "新建文件夹" creation.
    pub pending_new_folder: Option<RequestId>,
    /// Request id of the in-flight "新建文件" creation.
    pub pending_new_file: Option<RequestId>,
    /// Request id of the in-flight delete operation.
    pub pending_delete: Option<RequestId>,
    /// Top-level paths submitted for deletion.
    pub delete_paths: Vec<String>,
    /// Accumulated delete failures: `(name, reason)`.
    pub delete_failures: Vec<(String, String)>,
    /// Successful deletions in the active batch.
    pub deleted_count: usize,
    /// Path to select (and reveal) once the next normal listing arrives;
    /// set when opening a file from recursive search results.
    pub pending_select: Option<String>,
    /// Visible row index to scroll to after a pending selection was applied.
    pub reveal_index: Option<usize>,
    /// Number of non-hidden entries in `entries`, maintained by every
    /// mutation path for O(1) `visible_unfiltered_len` queries.
    non_hidden_len: usize,
    next_request_id: RequestId,
}

impl RemoteBrowser {
    /// Fresh browser for a connected session, opening at `home_dir`.
    pub fn new(
        home_dir: &str,
        sort: SortPreference,
        show_hidden: bool,
        column_widths: ColumnWidths,
    ) -> Self {
        let home_dir = normalize_remote(home_dir);
        Self {
            path: home_dir.clone(),
            home_dir,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            visible: Vec::new(),
            loading: false,
            load_error: None,
            loaded_once: false,
            selection: BTreeSet::new(),
            anchor: None,
            filter: String::new(),
            show_hidden,
            sort,
            column_widths,
            inline_edit: None,
            deleting: BTreeSet::new(),
            pending_list: None,
            pending_new_folder: None,
            pending_new_file: None,
            pending_delete: None,
            delete_paths: Vec::new(),
            delete_failures: Vec::new(),
            deleted_count: 0,
            pending_select: None,
            reveal_index: None,
            non_hidden_len: 0,
            next_request_id: 0,
        }
    }

    /// Applies a persisted location (path and history) before the restored
    /// directory is listed. The caller starts the listing via `refresh_request`.
    pub fn restore_location(&mut self, path: Option<&str>, back: &[String], forward: &[String]) {
        let target = path
            .filter(|path| path.trim().starts_with('/'))
            .map(normalize_remote)
            .unwrap_or_else(|| self.home_dir.clone());
        self.path = target.clone();
        self.back = back
            .iter()
            .filter(|entry| entry.trim().starts_with('/'))
            .map(|entry| normalize_remote(entry))
            .collect();
        self.forward = forward
            .iter()
            .filter(|entry| entry.trim().starts_with('/'))
            .map(|entry| normalize_remote(entry))
            .collect();
        self.reset_for_navigation(target);
    }

    /// Resets the location to `home` without pushing the failed path onto the
    /// back history; used when a restored directory no longer exists.
    pub fn reset_to_home(&mut self, home: &str) -> (RequestId, String) {
        let home = normalize_remote(home);
        self.home_dir = home.clone();
        self.back.clear();
        self.forward.clear();
        self.reset_for_navigation(home.clone());
        self.start_list(home, false)
    }

    /// Allocates the next request id.
    pub fn next_id(&mut self) -> RequestId {
        self.next_request_id += 1;
        self.next_request_id
    }

    /// Whether "后退" is available.
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether "前进" is available.
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Parent directory of the current path, if any.
    pub fn parent_path(&self) -> Option<String> {
        parent_remote(&self.path)
    }

    /// Whether "上一级" is available.
    pub fn can_up(&self) -> bool {
        self.parent_path().is_some()
    }

    /// Whether the browser is at the home directory.
    pub fn is_home(&self) -> bool {
        self.path == self.home_dir
    }

    /// Whether the browser is at the filesystem root.
    pub fn is_root(&self) -> bool {
        self.path == "/"
    }

    fn start_list(&mut self, path: String, probe: bool) -> (RequestId, String) {
        let request_id = self.next_id();
        self.pending_list = Some(PendingList {
            request_id,
            path: path.clone(),
            probe,
        });
        if !probe {
            self.loading = true;
            self.load_error = None;
        }
        (request_id, path)
    }

    fn reset_for_navigation(&mut self, target: String) {
        self.path = target;
        self.clear_entries();
        self.selection.clear();
        self.anchor = None;
        self.filter.clear();
        self.inline_edit = None;
        self.load_error = None;
        self.loaded_once = false;
        self.deleting.clear();
        self.pending_select = None;
        self.reveal_index = None;
    }

    /// Navigates to `target` (normalized), pushing the current path to the
    /// back history and clearing the forward history. Returns the request id
    /// and path for `FsCommand::ListDir`. Navigating to the current path is
    /// treated as a refresh.
    pub fn navigate_request(&mut self, target: &str) -> (RequestId, String) {
        let target = normalize_remote(target);
        if target == self.path {
            return self.refresh_request();
        }
        let old = std::mem::replace(&mut self.path, target.clone());
        self.back.push(old);
        self.forward.clear();
        self.reset_for_navigation(target.clone());
        self.start_list(target, false)
    }

    /// Back button / Alt+Left / Backspace.
    pub fn back_request(&mut self) -> Option<(RequestId, String)> {
        let target = self.back.pop()?;
        self.forward.push(self.path.clone());
        self.reset_for_navigation(target.clone());
        Some(self.start_list(target, false))
    }

    /// Forward button / Alt+Right.
    pub fn forward_request(&mut self) -> Option<(RequestId, String)> {
        let target = self.forward.pop()?;
        self.back.push(self.path.clone());
        self.reset_for_navigation(target.clone());
        Some(self.start_list(target, false))
    }

    /// Up button / Alt+Up: navigate to the parent directory (pushes history).
    pub fn up_request(&mut self) -> Option<(RequestId, String)> {
        let parent = self.parent_path()?;
        Some(self.navigate_request(&parent))
    }

    /// Re-lists the current directory, keeping the current rows and selection
    /// until the response arrives (US-203).
    pub fn refresh_request(&mut self) -> (RequestId, String) {
        let path = self.path.clone();
        self.start_list(path, false)
    }

    /// Sends a listing probe for a typed path without leaving the current
    /// directory; used by the path input so a bad path stays put (US-202 AC3).
    pub fn probe_request(&mut self, target: &str) -> (RequestId, String) {
        let target = normalize_remote(target);
        self.start_list(target, true)
    }

    /// Accepts a successful `ListDir` response. Stale responses return
    /// [`ListOutcome::Ignored`] so a slow request cannot overwrite a newer
    /// navigation (US-202 AC4).
    pub fn on_listed(
        &mut self,
        request_id: RequestId,
        path: &str,
        entries: Vec<FsEntry>,
    ) -> ListOutcome {
        let Some(pending) = self.pending_list.clone() else {
            return ListOutcome::Ignored;
        };
        if pending.request_id != request_id {
            return ListOutcome::Ignored;
        }
        let path = normalize_remote(path);
        if path != pending.path {
            return ListOutcome::Ignored;
        }
        self.pending_list = None;
        self.loading = false;
        self.load_error = None;
        self.loaded_once = true;
        // Both branches below call rebuild_visible immediately, which also
        // refreshes non_hidden_len, so only assign the list here.
        self.entries = entries;
        if pending.probe {
            let old = std::mem::replace(&mut self.path, path);
            self.back.push(old);
            self.forward.clear();
            self.selection.clear();
            self.anchor = None;
            self.filter.clear();
            self.inline_edit = None;
            self.deleting.clear();
            self.pending_select = None;
            self.reveal_index = None;
            self.rebuild_visible();
            return ListOutcome::Listed { probe: true };
        }
        self.rebuild_visible();
        // Refresh keeps selection of entries that still exist and are visible.
        let visible: BTreeSet<&str> = self.visible.iter().map(|e| e.path.as_str()).collect();
        self.selection.retain(|p| visible.contains(p.as_str()));
        if let Some(anchor) = &self.anchor
            && !visible.contains(anchor.as_str())
        {
            self.anchor = None;
        }
        self.reveal_index = None;
        if let Some(pending) = self.pending_select.take()
            && let Some(index) = self.visible_index_of(&pending)
        {
            self.selection.clear();
            self.selection.insert(pending.clone());
            self.anchor = Some(pending);
            self.reveal_index = Some(index);
        }
        ListOutcome::Listed { probe: false }
    }

    /// Feeds a `ListFailed` response. Stale responses are ignored; a failed
    /// probe keeps the current directory and returns [`ListOutcome::ProbeFailed`].
    pub fn on_list_failed(
        &mut self,
        request_id: RequestId,
        path: &str,
        error: FsError,
    ) -> ListOutcome {
        let Some(pending) = self.pending_list.clone() else {
            return ListOutcome::Ignored;
        };
        if pending.request_id != request_id || normalize_remote(path) != pending.path {
            return ListOutcome::Ignored;
        }
        self.pending_list = None;
        if pending.probe {
            return ListOutcome::ProbeFailed(error);
        }
        self.loading = false;
        self.loaded_once = true;
        self.load_error = Some(error.clone());
        self.pending_select = None;
        self.reveal_index = None;
        ListOutcome::Failed(error)
    }

    /// Recomputes `visible` from `entries`, `show_hidden`, `filter` and `sort`,
    /// then drops selected entries that are no longer visible.
    pub fn rebuild_visible(&mut self) {
        let needle = self.filter.trim().to_lowercase();
        let mut non_hidden_len = 0;
        let mut visible = Vec::new();
        for entry in &self.entries {
            let hidden = is_hidden(&entry.name);
            if !hidden {
                non_hidden_len += 1;
            }
            if hidden && !self.show_hidden {
                continue;
            }
            if !needle.is_empty() && !entry.name.to_lowercase().contains(needle.as_str()) {
                continue;
            }
            visible.push(entry.clone());
        }
        self.non_hidden_len = non_hidden_len;
        sort_entries(&mut visible, self.sort);
        self.visible = visible;
        let visible_paths: BTreeSet<&str> = self.visible.iter().map(|e| e.path.as_str()).collect();
        self.selection
            .retain(|p| visible_paths.contains(p.as_str()));
        if let Some(anchor) = &self.anchor
            && !visible_paths.contains(anchor.as_str())
        {
            self.anchor = None;
        }
    }

    /// Sets the filter text and recomputes the visible row set.
    pub fn set_filter(&mut self, filter: &str) {
        self.filter = filter.to_string();
        self.rebuild_visible();
    }

    /// Updates the filter text without recomputing the visible rows or
    /// pruning the selection (used while recursive search results own the
    /// list view; the text stays as the fallback current-directory filter).
    pub fn set_filter_text(&mut self, filter: &str) {
        self.filter = filter.to_string();
    }

    /// Toggles hidden-file visibility and recomputes the visible row set.
    pub fn set_show_hidden(&mut self, show_hidden: bool) {
        self.show_hidden = show_hidden;
        self.rebuild_visible();
    }

    /// Clicks a column header: cycles unselected -> ascending -> descending -> unselected.
    pub fn toggle_sort(&mut self, column: SortColumn) -> SortPreference {
        if self.sort.column == Some(column) {
            if self.sort.ascending {
                self.sort.ascending = false;
            } else {
                self.sort = SortPreference::default();
            }
        } else {
            self.sort = SortPreference {
                column: Some(column),
                ascending: true,
            };
        }
        self.rebuild_visible();
        self.sort
    }

    /// Sets a column width (clamped) and returns the new widths.
    pub fn set_column_width(&mut self, column: Column, width: f32) -> ColumnWidths {
        let width = if width.is_finite() {
            width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
        } else {
            MIN_COLUMN_WIDTH
        };
        *column.width_mut(&mut self.column_widths) = width;
        self.column_widths
    }

    /// All entries of the current directory in server order.
    pub fn entries(&self) -> &[FsEntry] {
        &self.entries
    }

    /// Replaces the current directory entries and refreshes the hidden-file
    /// count; callers still rebuild `visible` for filtering and sorting.
    pub fn set_entries(&mut self, entries: Vec<FsEntry>) {
        self.non_hidden_len = entries
            .iter()
            .filter(|entry| !is_hidden(&entry.name))
            .count();
        self.entries = entries;
    }

    /// Clears the full entry list and visible rows, resetting the hidden-file
    /// count. Selection and anchor cleanup stay with the caller.
    pub fn clear_entries(&mut self) {
        self.entries.clear();
        self.visible.clear();
        self.non_hidden_len = 0;
    }

    /// Number of rows currently displayed (after filtering / hidden files).
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Total number of entries in the current directory (before filtering).
    pub fn total_len(&self) -> usize {
        self.entries.len()
    }

    /// Number of entries visible under the current hidden-file setting,
    /// before applying the search filter.
    pub fn visible_unfiltered_len(&self) -> usize {
        if self.show_hidden {
            self.total_len()
        } else {
            self.non_hidden_len
        }
    }

    /// Whether the filter input is non-empty.
    pub fn has_filter(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    /// Row at a visible index.
    pub fn row_at(&self, index: usize) -> Option<&FsEntry> {
        self.visible.get(index)
    }

    /// Index of a path in the visible rows.
    pub fn visible_index_of(&self, path: &str) -> Option<usize> {
        self.visible.iter().position(|entry| entry.path == path)
    }

    /// Handles a left click on visible row `index` (with Ctrl/Shift modifiers).
    pub fn click_row(&mut self, index: usize, ctrl: bool, shift: bool) {
        if index >= self.visible.len() {
            return;
        }
        let path = self.visible[index].path.clone();
        if shift {
            let anchor = self.anchor.clone().unwrap_or_else(|| path.clone());
            let anchor_index = self
                .visible_index_of(&anchor)
                .unwrap_or(index)
                .min(self.visible.len() - 1);
            let (lo, hi) = if anchor_index <= index {
                (anchor_index, index)
            } else {
                (index, anchor_index)
            };
            if !ctrl {
                self.selection.clear();
            }
            for entry in &self.visible[lo..=hi] {
                self.selection.insert(entry.path.clone());
            }
            self.anchor = Some(anchor);
        } else if ctrl {
            if !self.selection.remove(&path) {
                self.selection.insert(path.clone());
            }
            self.anchor = Some(path);
        } else {
            self.selection.clear();
            self.selection.insert(path.clone());
            self.anchor = Some(path);
        }
    }

    /// Selects a single row without modifiers (used before a right-click menu).
    pub fn select_only_index(&mut self, index: usize) {
        if let Some(entry) = self.visible.get(index) {
            self.selection.clear();
            self.selection.insert(entry.path.clone());
            self.anchor = Some(entry.path.clone());
        }
    }

    /// Selects every visible row (Ctrl+A); hidden-by-filter rows are not
    /// selected (US-205 AC2).
    pub fn select_all_visible(&mut self) {
        self.selection = self
            .visible
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        if self.anchor.is_none() {
            self.anchor = self.visible.first().map(|entry| entry.path.clone());
        }
    }

    /// Clears the selection (Esc / click on empty area).
    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.anchor = None;
    }

    /// Number of selected visible rows.
    pub fn selected_count(&self) -> usize {
        self.selection.len()
    }

    /// Sum of `size` for selected regular files (directories and links do
    /// not count, per US-208 AC2).
    #[cfg(test)]
    pub fn selected_file_bytes(&self) -> u64 {
        selected_file_totals(self.entries.iter(), &self.selection).1
    }

    /// Number of selected regular files (used to decide whether a size total
    /// is meaningful in the status bar).
    #[cfg(test)]
    pub fn selected_file_count(&self) -> usize {
        selected_file_totals(self.entries.iter(), &self.selection).0
    }

    /// The single selected entry, if exactly one is selected.
    pub fn selected_single(&self) -> Option<FsEntry> {
        if self.selection.len() != 1 {
            return None;
        }
        let path = self.selection.iter().next()?;
        self.entries
            .iter()
            .find(|entry| &entry.path == path)
            .cloned()
    }

    /// Selected entries in current visible order.
    pub fn selected_entries(&self) -> Vec<FsEntry> {
        self.visible
            .iter()
            .filter(|entry| self.selection.contains(&entry.path))
            .cloned()
            .collect()
    }

    /// Applies a successful inline rename to the local rows and selection.
    pub fn apply_renamed(&mut self, from: &str, to: &str) {
        let to = normalize_remote(to);
        let new_name = to.rsplit('/').next().unwrap_or("").to_string();
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.path == from) {
            entry.path = to.clone();
            entry.name = new_name;
        } else {
            return;
        }
        if self.selection.remove(from) {
            self.selection.insert(to.clone());
        }
        if self.anchor.as_deref() == Some(from) {
            self.anchor = Some(to.clone());
        }
        if let Some(edit) = self.inline_edit.as_mut()
            && edit.original_path == from
        {
            edit.original_path = to;
        }
        self.rebuild_visible();
    }

    /// Adds a freshly created folder placeholder row (metadata arrives on
    /// the next refresh) and returns its index in the visible rows.
    pub fn add_created_folder(&mut self, path: &str, name: &str) -> usize {
        self.add_created_entry(path, name, EntryKind::Directory, None)
    }

    /// Adds a freshly created empty file placeholder row (size 0 B; mtime and
    /// permissions are filled in on the next refresh) and returns its index.
    pub fn add_created_file(&mut self, path: &str, name: &str) -> usize {
        self.add_created_entry(path, name, EntryKind::File, Some(0))
    }

    fn add_created_entry(
        &mut self,
        path: &str,
        name: &str,
        kind: EntryKind,
        size: Option<u64>,
    ) -> usize {
        let entry = FsEntry {
            name: name.to_string(),
            path: path.to_string(),
            kind,
            size,
            modified: None,
            mode: None,
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        };
        self.entries.push(entry);
        self.rebuild_visible();
        self.visible_index_of(path).unwrap_or(0)
    }

    /// Removes a successfully deleted row and updates the selection. The
    /// remaining rows are already sorted, so only the removed paths are
    /// filtered out (no full re-sort per deleted item in a large batch).
    pub fn remove_entry(&mut self, path: &str) {
        let mut removed_non_hidden = 0usize;
        self.entries.retain(|entry| {
            if entry.path == path {
                if !is_hidden(&entry.name) {
                    removed_non_hidden += 1;
                }
                false
            } else {
                true
            }
        });
        self.non_hidden_len = self.non_hidden_len.saturating_sub(removed_non_hidden);
        self.visible.retain(|entry| entry.path != path);
        self.deleting.remove(path);
        self.selection.remove(path);
        if self.anchor.as_deref() == Some(path) {
            self.anchor = None;
        }
    }
}

/// Sorts entries in place using the Windows default grouping: folders (and
/// symlinks to folders) first, then the chosen column in the chosen direction
/// (or name ascending when no column is selected), with name ascending as a
/// stable tie-breaker. Hidden dot-entries are sorted together with all other
/// entries instead of being forced to the bottom.
pub fn sort_entries(entries: &mut [FsEntry], sort: SortPreference) {
    let column = sort.column.unwrap_or(SortColumn::Name);
    let ascending = sort.column.is_none() || sort.ascending;
    entries.sort_by(|a, b| {
        let folder_a = is_folder_like(a);
        let folder_b = is_folder_like(b);
        folder_b
            .cmp(&folder_a)
            .then_with(|| match column {
                SortColumn::Name => directional(compare_names(a, b), ascending),
                SortColumn::Size => directional(
                    compare_u64(a.size.unwrap_or(0), b.size.unwrap_or(0)),
                    ascending,
                ),
                SortColumn::Modified => directional(
                    compare_u64(a.modified.unwrap_or(0), b.modified.unwrap_or(0)),
                    ascending,
                ),
                SortColumn::Permission => directional(
                    compare_u64(
                        u64::from(a.mode.unwrap_or(0)),
                        u64::from(b.mode.unwrap_or(0)),
                    ),
                    ascending,
                ),
            })
            .then_with(|| compare_names(a, b))
    });
}

/// Folder-first then natural-name ordering used by recursive search result
/// rows inside one directory.
pub(crate) fn compare_entries_folder_then_name(a: &FsEntry, b: &FsEntry) -> std::cmp::Ordering {
    is_folder_like(b)
        .cmp(&is_folder_like(a))
        .then_with(|| compare_names(a, b))
}

fn directional(ordering: std::cmp::Ordering, ascending: bool) -> std::cmp::Ordering {
    if ascending {
        ordering
    } else {
        ordering.reverse()
    }
}

fn is_folder_like(entry: &FsEntry) -> bool {
    entry.kind == EntryKind::Directory || (entry.kind == EntryKind::Symlink && entry.symlink_is_dir)
}

fn compare_names(a: &FsEntry, b: &FsEntry) -> std::cmp::Ordering {
    compare_display_names(&a.name, &b.name)
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.path.cmp(&b.path))
}

#[cfg(windows)]
fn compare_display_names(a: &str, b: &str) -> std::cmp::Ordering {
    // Windows Explorer uses StrCmpLogicalW (natural numeric, case-insensitive
    // ordering) for its default file-list sorting.
    let a_wide: Vec<u16> = a.encode_utf16().chain(std::iter::once(0)).collect();
    let b_wide: Vec<u16> = b.encode_utf16().chain(std::iter::once(0)).collect();
    let ordering = unsafe { StrCmpLogicalW(a_wide.as_ptr(), b_wide.as_ptr()) };
    ordering.cmp(&0)
}

#[cfg(not(windows))]
fn compare_display_names(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

#[cfg(windows)]
#[link(name = "shlwapi")]
unsafe extern "system" {
    fn StrCmpLogicalW(first: *const u16, second: *const u16) -> i32;
}

fn compare_u64(a: u64, b: u64) -> std::cmp::Ordering {
    a.cmp(&b)
}

/// One symbol of the prefix breadcrumb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrumbKind {
    /// The home directory (`主目录`, shows the real path on hover).
    Home,
    /// The filesystem root (`根目录`).
    Root,
    /// A nested directory segment.
    Segment,
}

/// One clickable breadcrumb segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breadcrumb {
    /// Visible label.
    pub label: String,
    /// Absolute path this segment navigates to.
    pub path: String,
    /// Visual kind (icon).
    pub kind: CrumbKind,
}

/// Builds breadcrumb segments for `path` relative to the home directory.
/// Paths under home start with "主目录"; other positions start with "根目录".
pub fn breadcrumbs(path: &str, home_dir: &str) -> Vec<Breadcrumb> {
    let path = normalize_remote(path);
    let home = normalize_remote(home_dir);
    let mut crumbs = Vec::new();
    if path == home {
        let kind = if home == "/" {
            CrumbKind::Root
        } else {
            CrumbKind::Home
        };
        crumbs.push(Breadcrumb {
            label: if home == "/" {
                "根目录"
            } else {
                "主目录"
            }
            .to_string(),
            path: home,
            kind,
        });
        return crumbs;
    }
    let relative = if home != "/" && path.starts_with(&format!("{home}/")) {
        crumbs.push(Breadcrumb {
            label: "主目录".to_string(),
            path: home.clone(),
            kind: CrumbKind::Home,
        });
        path.strip_prefix(&format!("{home}/")).unwrap_or("")
    } else {
        crumbs.push(Breadcrumb {
            label: "根目录".to_string(),
            path: "/".to_string(),
            kind: CrumbKind::Root,
        });
        path.strip_prefix('/').unwrap_or("")
    };
    let base = if crumbs[0].kind == CrumbKind::Home {
        home.as_str()
    } else {
        "/"
    };
    let mut current = base.to_string();
    for segment in relative.split('/').filter(|part| !part.is_empty()) {
        if current == "/" {
            current = format!("/{segment}");
        } else {
            current = format!("{current}/{segment}");
        }
        crumbs.push(Breadcrumb {
            label: segment.to_string(),
            path: current.clone(),
            kind: CrumbKind::Segment,
        });
    }
    crumbs
}

/// Horizontal padding (left and right) of one breadcrumb segment.
pub(crate) const CRUMB_PADDING_X: f32 = 8.0;
/// Icon (16 px) plus gap (5 px) before a Home/Root crumb label.
const CRUMB_ICON_AND_GAP: f32 = 21.0;
/// Width of a `›` separator icon.
const CRUMB_SEPARATOR_WIDTH: f32 = 12.0;
/// Gap between children in the path bar (`h_flex().gap(px(2.))`).
const CRUMB_BAR_GAP: f32 = 2.0;
/// Minimum empty distance kept between the last visible crumb and the right
/// content edge of the path bar.
pub(crate) const BREADCRUMB_RIGHT_GAP: f32 = 12.0;

/// Which trailing breadcrumbs remain visible after width-based truncation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreadcrumbLayout {
    /// Index of the first visible crumb in the original [`breadcrumbs`] list.
    pub start: usize,
    /// Whether a leading `…` segment is shown before `crumbs[start]`. Only set
    /// when at least one real ancestor is omitted.
    pub ellipsis: bool,
    /// Whether the last visible crumb is too wide for the remaining budget and
    /// its label must be ellipsized.
    pub last_truncated: bool,
    /// Maximum label width for the last crumb when `last_truncated`.
    pub last_text_width: Option<f32>,
    /// Maximum total width for the last crumb when `last_truncated`.
    pub last_max_width: Option<f32>,
}

fn crumb_fixed_width(crumb: &Breadcrumb) -> f32 {
    let icon = if crumb.kind == CrumbKind::Segment {
        0.0
    } else {
        CRUMB_ICON_AND_GAP
    };
    CRUMB_PADDING_X * 2.0 + icon
}

fn crumb_width(crumb: &Breadcrumb, measure: &impl Fn(&str) -> f32) -> f32 {
    crumb_fixed_width(crumb) + measure(&crumb.label).max(0.0)
}

fn crumbs_total_width(widths: &[f32], ellipsis_width: f32, ellipsis: bool) -> f32 {
    let count = widths.len();
    if count == 0 {
        return 0.0;
    }
    let separators = if ellipsis { count } else { count - 1 };
    let items = count + separators + usize::from(ellipsis);
    let labels: f32 = widths.iter().sum();
    let ellipsis_part = if ellipsis { ellipsis_width } else { 0.0 };
    let gaps = items.saturating_sub(1) as f32 * CRUMB_BAR_GAP;
    labels + ellipsis_part + separators as f32 * CRUMB_SEPARATOR_WIDTH + gaps
}

/// Chooses the trailing breadcrumbs that fit in `content_width` (the path
/// bar's inner width, before the trailing blank click area). When the full
/// trail does not fit, whole leading crumbs are omitted and replaced by a
/// leading `…` only if at least one real ancestor is hidden. If even the last
/// crumb is too wide, its label is ellipsized without showing a redundant
/// leading `…`; [`BREADCRUMB_RIGHT_GAP`] is always reserved on the right so
/// the last crumb never touches the border.
pub fn layout_breadcrumbs(
    crumbs: &[Breadcrumb],
    content_width: f32,
    measure: impl Fn(&str) -> f32,
) -> BreadcrumbLayout {
    let full = BreadcrumbLayout {
        start: 0,
        ellipsis: false,
        last_truncated: false,
        last_text_width: None,
        last_max_width: None,
    };
    if crumbs.is_empty() {
        return full;
    }
    let budget = (content_width - BREADCRUMB_RIGHT_GAP).max(0.0);
    let widths: Vec<f32> = crumbs
        .iter()
        .map(|crumb| crumb_width(crumb, &measure))
        .collect();
    if crumbs_total_width(&widths, 0.0, false) <= budget {
        return full;
    }
    let ellipsis_width = CRUMB_PADDING_X * 2.0 + measure("…").max(0.0);
    let last_index = crumbs.len() - 1;
    let last_fixed = crumb_fixed_width(&crumbs[last_index]);
    let truncated_last = |with_ellipsis: bool| {
        let chrome = if with_ellipsis {
            ellipsis_width + CRUMB_SEPARATOR_WIDTH + CRUMB_BAR_GAP * 2.0 + last_fixed
        } else {
            last_fixed
        };
        let text_width = (budget - chrome).max(0.0).floor();
        BreadcrumbLayout {
            start: last_index,
            ellipsis: with_ellipsis,
            last_truncated: true,
            last_text_width: Some(text_width),
            last_max_width: Some(last_fixed + text_width),
        }
    };
    if last_index == 0 {
        return truncated_last(false);
    }

    let mut start = last_index;
    while start > 0 {
        let candidate = start - 1;
        if crumbs_total_width(&widths[candidate..], ellipsis_width, true) <= budget {
            start = candidate;
        } else {
            break;
        }
    }
    if crumbs_total_width(&widths[start..], ellipsis_width, true) <= budget {
        return BreadcrumbLayout {
            start,
            ellipsis: true,
            last_truncated: false,
            last_text_width: None,
            last_max_width: None,
        };
    }
    let ellipsis_and_last_chrome =
        ellipsis_width + CRUMB_SEPARATOR_WIDTH + CRUMB_BAR_GAP * 2.0 + last_fixed;
    truncated_last(budget >= ellipsis_and_last_chrome)
}

/// Formats a size in bytes with B / KB / MB / GB / TB (1 decimal for >= KB).
pub fn format_size_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Size column text: bytes for regular files, "—" for everything else/missing.
pub fn format_entry_size(entry: &FsEntry) -> String {
    match (entry.kind, entry.size) {
        (EntryKind::File, Some(size)) => format_size_bytes(size),
        _ => "—".to_string(),
    }
}

/// Formats permission bits as an `ls`-style 10-character rwx string or a
/// four-digit octal value, depending on the selected display format.
pub fn format_entry_mode(entry: &FsEntry, format: PermissionFormat) -> String {
    let Some(mode) = entry.mode else {
        return "—".to_string();
    };
    if format == PermissionFormat::Numeric {
        return format!("{:04o}", mode & 0o7777);
    }
    let mut out = String::with_capacity(10);
    out.push(entry.kind.mode_char());
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    for (bit, ch) in bits {
        out.push(if mode & bit != 0 { ch } else { '-' });
    }
    // setuid / setgid / sticky replace the execute slot.
    let mut chars: Vec<char> = out.chars().collect();
    if mode & 0o4000 != 0 {
        chars[3] = if chars[3] == 'x' { 's' } else { 'S' };
    }
    if mode & 0o2000 != 0 {
        chars[6] = if chars[6] == 'x' { 's' } else { 'S' };
    }
    if mode & 0o1000 != 0 {
        chars[9] = if chars[9] == 'x' { 't' } else { 'T' };
    }
    chars.into_iter().collect()
}

/// Modification time column text (`YYYY-MM-DD HH:MM` local time).
pub fn format_entry_modified(entry: &FsEntry, offset_secs: i64) -> String {
    match entry.modified {
        Some(secs) => format_local_minute(secs as i64, offset_secs),
        None => "—".to_string(),
    }
}

/// Name text for a row: `name → target` for symlinks, plain name otherwise.
#[cfg(test)]
pub fn display_name(entry: &FsEntry) -> String {
    match (&entry.kind, &entry.symlink_target) {
        (EntryKind::Symlink, Some(target)) if !target.is_empty() => {
            format!("{} → {}", entry.name, target)
        }
        _ => entry.name.clone(),
    }
}

/// Counts selected regular files and sums their sizes in one pass. Repeated
/// rows with the same path each contribute, matching the list rows shown.
pub(crate) fn selected_file_totals<'a>(
    entries: impl Iterator<Item = &'a FsEntry>,
    selection: &BTreeSet<String>,
) -> (usize, u64) {
    if selection.is_empty() {
        return (0, 0);
    }
    let mut file_count = 0usize;
    let mut file_bytes = 0u64;
    for entry in entries {
        if !entry.is_file() || !selection.contains(&entry.path) {
            continue;
        }
        file_count += 1;
        if let Some(size) = entry.size {
            file_bytes += size;
        }
    }
    (file_count, file_bytes)
}

/// Status-bar selection summary: `已选 N 项 (<size>)` or `已选 N 项` when no
/// regular files contribute a size.
pub fn selection_summary(browser: &RemoteBrowser) -> String {
    let count = browser.selected_count();
    if count == 0 {
        return String::new();
    }
    let (file_count, bytes) = selected_file_totals(browser.entries().iter(), &browser.selection);
    if file_count > 0 {
        format!("已选 {count} 项 ({})", format_size_bytes(bytes))
    } else {
        format!("已选 {count} 项")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::FsErrorKind;

    fn entry(name: &str, kind: EntryKind, size: Option<u64>, mtime: Option<u64>) -> FsEntry {
        FsEntry {
            name: name.to_string(),
            path: format!("/data/{name}"),
            kind,
            size,
            modified: mtime,
            mode: Some(match kind {
                EntryKind::Directory => 0o040_755,
                EntryKind::Symlink => 0o120_777,
                _ => 0o100_644,
            }),
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        }
    }

    fn browser() -> RemoteBrowser {
        RemoteBrowser::new(
            "/home/user",
            SortPreference::default(),
            true,
            ColumnWidths::default(),
        )
    }

    fn listed(browser: &mut RemoteBrowser, entries: Vec<FsEntry>) {
        let (id, path) = browser.refresh_request();
        assert!(matches!(
            browser.on_listed(id, &path, entries),
            ListOutcome::Listed { probe: false }
        ));
    }

    #[test]
    fn starts_at_home_with_no_history() {
        let b = browser();
        assert_eq!(b.path, "/home/user");
        assert!(b.is_home());
        assert!(!b.can_back());
        assert!(!b.can_forward());
        assert!(b.can_up());
        assert_eq!(b.parent_path().as_deref(), Some("/home"));
    }

    #[test]
    fn navigation_history_back_forward_up() {
        let mut b = browser();
        let (id, path) = b.navigate_request("/home/user/project");
        assert_eq!(path, "/home/user/project");
        b.on_listed(id, &path, vec![]);
        assert!(b.can_back());
        assert!(!b.can_forward());

        let (id, path) = b.navigate_request("/home/user/project/src");
        b.on_listed(id, &path, vec![]);
        assert_eq!(b.back, vec!["/home/user", "/home/user/project"]);

        let (id, path) = b.back_request().unwrap();
        assert_eq!(path, "/home/user/project");
        b.on_listed(id, &path, vec![]);
        assert_eq!(b.forward, vec!["/home/user/project/src"]);

        let (id, path) = b.forward_request().unwrap();
        assert_eq!(path, "/home/user/project/src");
        b.on_listed(id, &path, vec![]);
        assert!(!b.can_forward());

        let (id, path) = b.up_request().unwrap();
        assert_eq!(path, "/home/user/project");
        b.on_listed(id, &path, vec![]);
        assert_eq!(
            b.back,
            vec!["/home/user", "/home/user/project", "/home/user/project/src"]
        );
        assert!(b.forward.is_empty());
    }

    #[test]
    fn navigation_enters_loading_state_until_listing_arrives() {
        let mut b = browser();
        listed(&mut b, vec![entry("a.txt", EntryKind::File, Some(1), None)]);
        assert!(b.loaded_once);
        let (id, path) = b.navigate_request("/home/user/docs");
        assert_eq!(path, "/home/user/docs");
        assert!(b.loading);
        assert!(!b.loaded_once, "a fresh navigation is loading, not empty");
        assert!(b.load_error.is_none());
        assert!(b.entries().is_empty());
        assert!(matches!(
            b.on_listed(
                id,
                &path,
                vec![entry("b.md", EntryKind::File, Some(2), None)]
            ),
            ListOutcome::Listed { probe: false }
        ));
        assert!(b.loaded_once);
        assert!(!b.loading);

        // Back/forward/up also enter the loading state for the target path.
        let (back_id, back_path) = b.back_request().unwrap();
        assert!(b.loading && !b.loaded_once);
        let _ = b.on_listed(back_id, &back_path, vec![]);
        let (fwd_id, fwd_path) = b.forward_request().unwrap();
        assert!(b.loading && !b.loaded_once);
        let _ = b.on_listed(fwd_id, &fwd_path, vec![]);
        let (up_id, up_path) = b.up_request().unwrap();
        assert!(b.loading && !b.loaded_once);
        let error = FsError::new(FsErrorKind::PermissionDenied);
        assert_eq!(
            b.on_list_failed(up_id, &up_path, error.clone()),
            ListOutcome::Failed(error)
        );
        assert!(b.loaded_once && !b.loading);
        assert!(b.load_error.is_some());
    }

    #[test]
    fn rapid_navigation_ignores_stale_listing() {
        let mut b = browser();
        let (slow_id, slow_path) = b.navigate_request("/slow");
        let (fast_id, fast_path) = b.navigate_request("/fast");
        assert_ne!(slow_id, fast_id);
        assert_eq!(b.path, "/fast");
        assert!(matches!(
            b.on_listed(
                fast_id,
                &fast_path,
                vec![entry("a", EntryKind::File, Some(1), None)]
            ),
            ListOutcome::Listed { probe: false }
        ));
        assert!(matches!(
            b.on_listed(
                slow_id,
                &slow_path,
                vec![entry("old", EntryKind::File, Some(1), None)]
            ),
            ListOutcome::Ignored
        ));
        assert_eq!(b.visible_len(), 1);
        assert_eq!(b.visible[0].name, "a");
    }

    #[test]
    fn failed_probe_keeps_current_directory() {
        let mut b = browser();
        listed(
            &mut b,
            vec![entry("keep.txt", EntryKind::File, Some(4), None)],
        );
        let (id, target) = b.probe_request("/missing");
        assert_eq!(target, "/missing");
        assert_eq!(b.path, "/home/user");
        let error = FsError::new(FsErrorKind::NotFound);
        assert_eq!(
            b.on_list_failed(id, &target, error.clone()),
            ListOutcome::ProbeFailed(error)
        );
        assert_eq!(b.path, "/home/user");
        assert_eq!(b.visible_len(), 1);
        assert!(!b.loading);
    }

    #[test]
    fn successful_probe_navigates_and_clears_filter() {
        let mut b = browser();
        listed(&mut b, vec![entry("a.txt", EntryKind::File, Some(1), None)]);
        b.set_filter("a");
        let (id, target) = b.probe_request("/home/user/docs");
        assert_eq!(target, "/home/user/docs");
        assert!(matches!(
            b.on_listed(
                id,
                &target,
                vec![entry("b.md", EntryKind::File, Some(2), None)]
            ),
            ListOutcome::Listed { probe: true }
        ));
        assert_eq!(b.path, "/home/user/docs");
        assert!(b.filter.is_empty());
        assert_eq!(b.back, vec!["/home/user"]);
        assert_eq!(b.visible[0].name, "b.md");
    }

    #[test]
    fn pending_select_selects_and_reveals_entry_after_listing() {
        let mut b = browser();
        let (id, path) = b.navigate_request("/home/user/docs");
        let mut a = entry("a.txt", EntryKind::File, Some(1), None);
        a.path = "/home/user/docs/a.txt".to_string();
        let mut note = entry("note.txt", EntryKind::File, Some(2), None);
        note.path = "/home/user/docs/note.txt".to_string();
        b.pending_select = Some("/home/user/docs/note.txt".to_string());
        assert!(matches!(
            b.on_listed(id, &path, vec![a.clone(), note.clone()]),
            ListOutcome::Listed { probe: false }
        ));
        assert_eq!(b.selection.len(), 1);
        assert!(b.selection.contains("/home/user/docs/note.txt"));
        assert_eq!(b.anchor.as_deref(), Some("/home/user/docs/note.txt"));
        assert_eq!(
            b.reveal_index,
            Some(b.visible_index_of("/home/user/docs/note.txt").unwrap())
        );
        assert!(b.pending_select.is_none());

        // Missing pending paths are dropped without changing the selection.
        let (id, path) = b.refresh_request();
        b.pending_select = Some("/home/user/docs/missing.txt".to_string());
        assert!(matches!(
            b.on_listed(id, &path, vec![a, note]),
            ListOutcome::Listed { probe: false }
        ));
        assert!(b.pending_select.is_none());
        assert!(b.reveal_index.is_none());
        assert_eq!(b.selection.len(), 1);
    }

    #[test]
    fn set_filter_text_keeps_visible_rows_and_selection_until_rebuilt() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("a.txt", EntryKind::File, Some(1), None),
                entry("b.log", EntryKind::File, Some(2), None),
            ],
        );
        b.select_all_visible();
        b.set_filter_text("a");
        assert_eq!(b.filter, "a");
        // Recursive results own the view: rows/selection are not pruned yet.
        assert_eq!(b.visible_len(), 2);
        assert_eq!(b.selected_count(), 2);
        // Switching back to the current-directory filter prunes as usual.
        b.set_filter("a");
        assert_eq!(b.visible_len(), 1);
        assert_eq!(b.selected_count(), 1);
    }

    #[test]
    fn hidden_filter_and_windows_default_sorting() {
        let mut b = browser();
        let entries = vec![
            entry("b.txt", EntryKind::File, Some(20), Some(100)),
            entry(".hidden", EntryKind::File, Some(1), Some(300)),
            entry("adir", EntryKind::Directory, None, Some(200)),
            entry("a.txt", EntryKind::File, Some(10), Some(50)),
        ];
        listed(&mut b, entries);
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        // Hidden dot-entries use the normal Windows ordering, not a separate group.
        assert_eq!(names, vec!["adir", ".hidden", "a.txt", "b.txt"]);
        assert_eq!(b.visible_unfiltered_len(), 4);

        b.set_show_hidden(false);
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["adir", "a.txt", "b.txt"]);
        assert_eq!(b.total_len(), 4);
        assert_eq!(b.visible_len(), 3);
        assert_eq!(b.visible_unfiltered_len(), 3);

        b.set_filter("TXT");
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a.txt", "b.txt"]);
        assert_eq!(b.visible_len(), 2);
        assert_eq!(b.visible_unfiltered_len(), 3);
        assert!(b.has_filter());

        b.set_filter("");
        b.set_show_hidden(true);
        let sort = b.toggle_sort(SortColumn::Size);
        assert_eq!(sort.column, Some(SortColumn::Size));
        assert!(sort.ascending);
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["adir", ".hidden", "a.txt", "b.txt"]);

        let sort = b.toggle_sort(SortColumn::Size);
        assert_eq!(sort.column, Some(SortColumn::Size));
        assert!(!sort.ascending);
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        // Folders stay first in descending order; files sort by size descending.
        assert_eq!(names, vec!["adir", "b.txt", "a.txt", ".hidden"]);

        let sort = b.toggle_sort(SortColumn::Size);
        assert_eq!(sort, SortPreference::default());
        assert!(sort.column.is_none());
        let names: Vec<&str> = b.visible.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["adir", ".hidden", "a.txt", "b.txt"]);
    }

    #[test]
    fn sort_column_cycles_through_three_states() {
        let mut b = browser();
        assert_eq!(b.sort, SortPreference::default());

        // Unselected -> ascending -> descending -> unselected.
        let sort = b.toggle_sort(SortColumn::Modified);
        assert_eq!(sort.column, Some(SortColumn::Modified));
        assert!(sort.ascending);
        let sort = b.toggle_sort(SortColumn::Modified);
        assert_eq!(sort.column, Some(SortColumn::Modified));
        assert!(!sort.ascending);
        let sort = b.toggle_sort(SortColumn::Modified);
        assert_eq!(sort, SortPreference::default());

        // Switching to another column starts ascending.
        b.toggle_sort(SortColumn::Permission);
        b.toggle_sort(SortColumn::Permission);
        let sort = b.toggle_sort(SortColumn::Name);
        assert_eq!(sort.column, Some(SortColumn::Name));
        assert!(sort.ascending);
    }

    #[test]
    fn default_sort_uses_windows_natural_ordering_for_all_entries() {
        let mut entries = vec![
            entry("file10", EntryKind::File, Some(100), None),
            entry("file2", EntryKind::File, Some(20), None),
            entry("File1", EntryKind::File, Some(10), None),
            entry(".hidden", EntryKind::File, Some(1), None),
            entry("zdir", EntryKind::Directory, None, None),
            entry(".hdir", EntryKind::Directory, None, None),
        ];
        sort_entries(&mut entries, SortPreference::default());
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![".hdir", "zdir", ".hidden", "File1", "file2", "file10"]
        );

        sort_entries(
            &mut entries,
            SortPreference {
                column: Some(SortColumn::Size),
                ascending: false,
            },
        );
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![".hdir", "zdir", "file10", "file2", "File1", ".hidden"]
        );
    }

    #[test]
    fn descending_sort_keeps_name_order_for_ties() {
        let mut entries = vec![
            entry("b.txt", EntryKind::File, Some(10), Some(5)),
            entry("a.txt", EntryKind::File, Some(10), Some(5)),
            entry("dir_b", EntryKind::Directory, None, Some(5)),
            entry("dir_a", EntryKind::Directory, None, Some(5)),
        ];
        sort_entries(
            &mut entries,
            SortPreference {
                column: Some(SortColumn::Size),
                ascending: false,
            },
        );
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["dir_a", "dir_b", "a.txt", "b.txt"]);

        sort_entries(
            &mut entries,
            SortPreference {
                column: Some(SortColumn::Modified),
                ascending: false,
            },
        );
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["dir_a", "dir_b", "a.txt", "b.txt"]);
    }

    #[test]
    fn visible_unfiltered_len_tracks_filters_entries_and_mutations() {
        let mut b = browser();
        b.set_show_hidden(false);
        listed(
            &mut b,
            vec![
                entry("a.txt", EntryKind::File, Some(1), None),
                entry(".hidden", EntryKind::File, Some(1), None),
                entry("b.txt", EntryKind::File, Some(2), None),
                entry(".env", EntryKind::File, Some(3), None),
            ],
        );
        assert_eq!(b.visible_unfiltered_len(), 2);

        b.set_filter("a");
        assert_eq!(b.visible_len(), 1);
        assert_eq!(b.visible_unfiltered_len(), 2);

        // Recursive search updates only the filter text; the maintained
        // hidden-filtered count stays valid without a rebuild.
        b.set_filter_text("missing");
        assert_eq!(b.filter, "missing");
        assert_eq!(b.visible_len(), 1);
        assert_eq!(b.visible_unfiltered_len(), 2);

        b.set_filter_text("");
        b.remove_entry("/data/.hidden");
        assert_eq!(b.visible_unfiltered_len(), 2);
        b.remove_entry("/data/a.txt");
        assert_eq!(b.visible_unfiltered_len(), 1);
        assert_eq!(b.visible_len(), 0);

        b.add_created_file("/data/new.txt", "new.txt");
        assert_eq!(b.visible_unfiltered_len(), 2);
        assert_eq!(b.visible_len(), 2);

        // The maintained count is independent of toggling hidden-file
        // visibility directly.
        b.show_hidden = true;
        assert_eq!(b.visible_unfiltered_len(), 3);
        b.show_hidden = false;
        assert_eq!(b.visible_unfiltered_len(), 2);
    }

    #[test]
    fn visible_unfiltered_len_tracks_same_length_replacements_and_clear_refill() {
        let mut b = browser();
        b.set_show_hidden(false);
        b.set_entries(vec![
            entry("visible.txt", EntryKind::File, Some(1), None),
            entry(".hidden", EntryKind::File, Some(2), None),
        ]);
        assert_eq!(b.entries().len(), 2);
        assert_eq!(b.visible_unfiltered_len(), 1);

        // Same length, both hidden: hidden/non-hidden swap must update count.
        b.set_entries(vec![
            entry(".hidden-a", EntryKind::File, Some(1), None),
            entry(".hidden-b", EntryKind::File, Some(2), None),
        ]);
        assert_eq!(b.visible_unfiltered_len(), 0);

        // Same length, both non-hidden.
        b.set_entries(vec![
            entry("one.txt", EntryKind::File, Some(1), None),
            entry("two.txt", EntryKind::File, Some(2), None),
        ]);
        assert_eq!(b.visible_unfiltered_len(), 2);
        b.rebuild_visible();
        assert_eq!(b.visible_len(), 2);

        // Clear/refill keeps the count and visible rows in sync.
        b.clear_entries();
        assert_eq!(b.total_len(), 0);
        assert_eq!(b.visible_len(), 0);
        assert_eq!(b.visible_unfiltered_len(), 0);
        b.set_entries(vec![
            entry("again.txt", EntryKind::File, Some(3), None),
            entry(".dot", EntryKind::File, Some(4), None),
        ]);
        b.rebuild_visible();
        assert_eq!(b.visible_unfiltered_len(), 1);
        assert_eq!(b.visible_len(), 1);
    }

    #[test]
    fn rename_tracks_hidden_state_in_unfiltered_count() {
        let mut b = browser();
        b.set_show_hidden(false);
        listed(
            &mut b,
            vec![
                entry("visible.txt", EntryKind::File, Some(1), None),
                entry(".hidden", EntryKind::File, Some(2), None),
            ],
        );
        assert_eq!(b.visible_unfiltered_len(), 1);

        b.apply_renamed("/data/visible.txt", "/data/.visible.txt");
        assert_eq!(b.visible_unfiltered_len(), 0);
        assert_eq!(b.visible_len(), 0);

        b.apply_renamed("/data/.visible.txt", "/data/visible.txt");
        assert_eq!(b.visible_unfiltered_len(), 1);
        assert_eq!(b.visible_len(), 1);

        b.apply_renamed("/data/.hidden", "/data/shown.txt");
        assert_eq!(b.visible_unfiltered_len(), 2);
        assert_eq!(b.visible_len(), 2);
    }

    #[test]
    fn selection_summary_counts_only_regular_files_for_size() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("dir", EntryKind::Directory, None, None),
                entry("link", EntryKind::Symlink, Some(99), None),
                entry("empty", EntryKind::File, Some(0), None),
                entry("unknown-size", EntryKind::File, None, None),
            ],
        );

        b.selection.insert("/data/dir".to_string());
        b.selection.insert("/data/link".to_string());
        b.selection.insert("/data/missing".to_string());
        assert_eq!(b.selected_file_count(), 0);
        assert_eq!(b.selected_file_bytes(), 0);
        assert_eq!(selection_summary(&b), "已选 3 项");

        // Zero-byte and size-less regular files still count as files.
        b.selection.insert("/data/empty".to_string());
        b.selection.insert("/data/unknown-size".to_string());
        assert_eq!(b.selected_file_count(), 2);
        assert_eq!(b.selected_file_bytes(), 0);
        assert_eq!(selection_summary(&b), "已选 5 项 (0 B)");

        b.clear_selection();
        assert_eq!(b.selected_file_count(), 0);
        assert_eq!(b.selected_file_bytes(), 0);
        assert_eq!(selection_summary(&b), "");
    }

    #[test]
    fn selection_summary_counts_duplicate_rows_and_later_files() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("dup.bin", EntryKind::File, Some(10), None),
                entry("dup.bin", EntryKind::File, Some(20), None),
                entry("tail.bin", EntryKind::File, Some(30), None),
            ],
        );
        b.selection.insert("/data/dup.bin".to_string());
        b.selection.insert("/data/tail.bin".to_string());
        assert_eq!(b.selected_file_count(), 3);
        assert_eq!(b.selected_file_bytes(), 60);
        assert_eq!(selection_summary(&b), "已选 2 项 (60 B)");
    }

    #[test]
    fn selection_single_ctrl_shift_and_select_all_visible() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("a", EntryKind::File, Some(10), None),
                entry("b", EntryKind::File, Some(20), None),
                entry("c", EntryKind::Directory, None, None),
                entry("d", EntryKind::File, Some(30), None),
            ],
        );
        // Folder "c" sorts first: c, a, b, d.
        b.click_row(0, false, false);
        assert_eq!(b.selected_count(), 1);
        b.click_row(2, false, true);
        assert_eq!(b.selected_count(), 3, "range from anchor c to b");
        assert!(b.selection.contains("/data/c"));
        assert!(b.selection.contains("/data/a"));
        assert!(b.selection.contains("/data/b"));
        assert!(!b.selection.contains("/data/d"));
        // Only regular files count towards the selected size (10 + 20).
        assert_eq!(b.selected_file_bytes(), 30);
        assert_eq!(b.selected_file_count(), 2);
        assert_eq!(selection_summary(&b), "已选 3 项 (30 B)");

        b.click_row(3, true, false);
        assert_eq!(b.selected_count(), 4);
        b.click_row(3, true, false);
        assert_eq!(b.selected_count(), 3);

        b.set_filter("a");
        assert_eq!(b.selected_count(), 1, "selection is pruned when filtered");
        b.select_all_visible();
        assert_eq!(b.selected_count(), 1);
        b.clear_selection();
        assert_eq!(b.selected_count(), 0);
        assert_eq!(selection_summary(&b), "");
    }

    #[test]
    fn shift_click_range_uses_anchor() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("a", EntryKind::File, None, None),
                entry("b", EntryKind::File, None, None),
                entry("c", EntryKind::File, None, None),
                entry("d", EntryKind::File, None, None),
            ],
        );
        b.click_row(1, false, false);
        b.click_row(3, false, true);
        let selected = b.selected_entries();
        let names: Vec<&str> = selected.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["b", "c", "d"]);
    }

    #[test]
    fn refresh_keeps_selection_of_existing_items() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("a", EntryKind::File, None, None),
                entry("b", EntryKind::File, None, None),
            ],
        );
        b.click_row(0, false, false);
        b.click_row(1, true, false);
        let (id, path) = b.refresh_request();
        assert_eq!(path, "/home/user");
        assert!(b.loading);
        assert_eq!(b.visible_len(), 2, "old rows stay while refreshing");
        assert!(matches!(
            b.on_listed(id, &path, vec![entry("b", EntryKind::File, None, None)]),
            ListOutcome::Listed { probe: false }
        ));
        assert!(b.selection.contains("/data/b"));
        assert!(!b.selection.contains("/data/a"));
    }

    #[test]
    fn breadcrumbs_cover_home_root_and_outside_paths() {
        let crumb = |path: &str, home: &str| -> Vec<(String, String)> {
            breadcrumbs(path, home)
                .into_iter()
                .map(|c| (c.label, c.path))
                .collect()
        };
        assert_eq!(
            crumb("/home/user", "/home/user"),
            vec![("主目录".to_string(), "/home/user".to_string())]
        );
        assert_eq!(
            crumb("/home/user/project/src", "/home/user"),
            vec![
                ("主目录".to_string(), "/home/user".to_string()),
                ("project".to_string(), "/home/user/project".to_string()),
                ("src".to_string(), "/home/user/project/src".to_string()),
            ]
        );
        assert_eq!(
            crumb("/", "/home/user"),
            vec![("根目录".to_string(), "/".to_string())]
        );
        assert_eq!(
            crumb("/etc/nginx", "/home/user"),
            vec![
                ("根目录".to_string(), "/".to_string()),
                ("etc".to_string(), "/etc".to_string()),
                ("nginx".to_string(), "/etc/nginx".to_string()),
            ]
        );
        assert_eq!(
            crumb("/var/log", "/"),
            vec![
                ("根目录".to_string(), "/".to_string()),
                ("var".to_string(), "/var".to_string()),
                ("log".to_string(), "/var/log".to_string()),
            ]
        );
    }

    #[test]
    fn formats_sizes_and_modes() {
        assert_eq!(format_size_bytes(0), "0 B");
        assert_eq!(format_size_bytes(92), "92 B");
        assert_eq!(format_size_bytes(12_400), "12.1 KB");
        assert_eq!(format_size_bytes(45_200_000), "43.1 MB");
        assert_eq!(format_size_bytes(2_000_000_000), "1.9 GB");

        let mut f = entry("x", EntryKind::File, Some(10), Some(1_700_000_000));
        f.mode = Some(0o100_644);
        assert_eq!(format_entry_mode(&f, PermissionFormat::Rwx), "-rw-r--r--");
        assert_eq!(format_entry_mode(&f, PermissionFormat::Numeric), "0644");
        assert_eq!(format_entry_size(&f), "10 B");
        f.mode = Some(0o104_755);
        assert_eq!(format_entry_mode(&f, PermissionFormat::Numeric), "4755");
        f.mode = None;
        assert_eq!(format_entry_mode(&f, PermissionFormat::Rwx), "—");
        assert_eq!(format_entry_mode(&f, PermissionFormat::Numeric), "—");
        assert_eq!(
            format_entry_size(&entry("d", EntryKind::Directory, None, None)),
            "—"
        );
        let mut link = entry("latest", EntryKind::Symlink, None, None);
        link.mode = Some(0o120_777);
        link.symlink_target = Some("src".to_string());
        assert_eq!(
            format_entry_mode(&link, PermissionFormat::Rwx),
            "lrwxrwxrwx"
        );
        assert_eq!(display_name(&link), "latest → src");
        assert_eq!(format_entry_modified(&link, 0), "—");
        assert_eq!(format_entry_modified(&f, 0), "2023-11-14 22:13");
    }

    #[test]
    fn table_specs_keep_column_labels_permission_formats_and_kinds() {
        let labels: Vec<&str> = Column::ALL.into_iter().map(Column::label).collect();
        assert_eq!(labels, vec!["名称", "大小", "修改时间", "权限", "类型"]);

        let mut folder = entry("docs", EntryKind::Directory, None, None);
        folder.mode = Some(0o040_755);
        assert_eq!(
            format_entry_mode(&folder, PermissionFormat::Rwx),
            "drwxr-xr-x"
        );
        assert_eq!(
            format_entry_mode(&folder, PermissionFormat::Numeric),
            "0755"
        );
        assert_eq!(format_entry_size(&folder), "—");

        assert_eq!(EntryKind::Directory.label(), "文件夹");
        assert_eq!(EntryKind::File.label(), "文件");
        assert_eq!(EntryKind::Symlink.label(), "符号链接");
        assert_eq!(EntryKind::Other.label(), "其他");
    }

    #[test]
    fn rename_updates_row_selection_and_anchor() {
        let mut b = browser();
        listed(
            &mut b,
            vec![
                entry("a", EntryKind::File, None, None),
                entry("b", EntryKind::File, None, None),
            ],
        );
        b.click_row(0, false, false);
        b.apply_renamed("/data/a", "/data/z");
        let index = b
            .visible_index_of("/data/z")
            .expect("renamed row is visible");
        assert_eq!(b.visible[index].name, "z");
        assert_eq!(b.visible_index_of("/data/a"), None);
        assert!(b.selection.contains("/data/z"));
        assert_eq!(b.anchor.as_deref(), Some("/data/z"));
    }

    #[test]
    fn created_file_placeholder_shows_zero_bytes_and_is_a_file() {
        let mut b = browser();
        listed(&mut b, vec![entry("a", EntryKind::File, None, None)]);
        let index = b.add_created_file("/home/user/新建文件", "新建文件");
        assert_eq!(b.visible_index_of("/home/user/新建文件"), Some(index));
        let row = b.row_at(index).unwrap();
        assert_eq!(row.name, "新建文件");
        assert_eq!(row.kind, EntryKind::File);
        assert_eq!(row.size, Some(0));
        assert_eq!(format_entry_size(row), "0 B");
        assert_eq!(row.kind.label(), "文件");
        assert_eq!(format_entry_mode(row, PermissionFormat::Rwx), "—");
        assert_eq!(row.modified, None);
    }

    #[test]
    fn created_folder_is_added_and_removed_on_delete() {
        let mut b = browser();
        listed(&mut b, vec![entry("a", EntryKind::File, None, None)]);
        let index = b.add_created_folder("/home/user/新建文件夹", "新建文件夹");
        assert_eq!(b.visible[index].name, "新建文件夹");
        assert_eq!(b.row_at(index).unwrap().kind, EntryKind::Directory);
        b.deleting.insert("/home/user/新建文件夹".to_string());
        b.remove_entry("/home/user/新建文件夹");
        assert!(!b.deleting.contains("/home/user/新建文件夹"));
        assert_eq!(b.visible_len(), 1);
    }
    #[test]
    fn restored_location_applies_path_and_history() {
        let mut b = browser();
        b.restore_location(
            Some("/home/user/project/"),
            &["/home/user".to_string(), "relative".to_string()],
            &["/home/user/project/src".to_string()],
        );
        assert_eq!(b.path, "/home/user/project");
        assert_eq!(b.back, vec!["/home/user"]);
        assert_eq!(b.forward, vec!["/home/user/project/src"]);
        assert!(b.can_back());
        assert!(b.can_forward());
    }

    #[test]
    fn restored_location_without_path_opens_home() {
        let mut b = browser();
        b.restore_location(None, &[], &[]);
        assert_eq!(b.path, "/home/user");
        assert!(!b.can_back());
        assert!(!b.can_forward());
    }

    #[test]
    fn reset_to_home_clears_history_and_lists_home() {
        let mut b = browser();
        b.restore_location(Some("/missing/dir"), &["/home/user".to_string()], &[]);
        let (id, path) = b.reset_to_home("/home/user");
        assert_eq!(path, "/home/user");
        assert_eq!(b.path, "/home/user");
        assert!(b.back.is_empty());
        assert!(b.forward.is_empty());
        assert!(matches!(
            b.on_listed(id, &path, Vec::new()),
            ListOutcome::Listed { probe: false }
        ));
    }
    #[test]
    fn breadcrumb_layout_keeps_everything_when_it_fits() {
        let crumbs = breadcrumbs("/home/user/projects/rust", "/home/user");
        let layout =
            layout_breadcrumbs(&crumbs, 1000.0, |label| label.chars().count() as f32 * 10.0);
        assert_eq!(
            layout,
            BreadcrumbLayout {
                start: 0,
                ellipsis: false,
                last_truncated: false,
                last_text_width: None,
                last_max_width: None,
            }
        );
        let empty = layout_breadcrumbs(&[], 100.0, |label| label.chars().count() as f32 * 10.0);
        assert_eq!(
            empty,
            BreadcrumbLayout {
                start: 0,
                ellipsis: false,
                last_truncated: false,
                last_text_width: None,
                last_max_width: None,
            }
        );
    }

    #[test]
    fn breadcrumb_layout_truncates_from_the_left_with_ellipsis_when_narrow() {
        let crumbs = breadcrumbs(
            "/home/user/projects/markdown/W19-first/module/W19-L8-10/deep/current",
            "/home/user",
        );
        let measure = |label: &str| label.chars().count() as f32 * 10.0;
        let narrow = layout_breadcrumbs(&crumbs, 220.0, measure);
        assert!(narrow.ellipsis);
        assert!(narrow.start > 0);
        assert!(!narrow.last_truncated);
        assert_eq!(narrow.last_text_width, None);
        assert_eq!(narrow.last_max_width, None);
        assert_eq!(crumbs.last().unwrap().label, "current");
        assert_eq!(
            crumbs.last().unwrap().label,
            crumbs[narrow.start..].last().unwrap().label
        );
        // The visible suffix must fit inside the content width minus the right gap.
        let widths: Vec<f32> = crumbs[narrow.start..]
            .iter()
            .map(|crumb| {
                let icon = if crumb.kind == CrumbKind::Segment {
                    0.0
                } else {
                    CRUMB_ICON_AND_GAP
                };
                CRUMB_PADDING_X * 2.0 + icon + measure(&crumb.label)
            })
            .collect();
        let ellipsis_width = CRUMB_PADDING_X * 2.0 + measure("…");
        assert!(crumbs_total_width(&widths, ellipsis_width, true) <= 220.0 - BREADCRUMB_RIGHT_GAP);
    }

    #[test]
    fn breadcrumb_layout_truncates_a_single_overlong_crumb_without_ellipsis() {
        let measure = |label: &str| label.chars().count() as f32 * 10.0;
        let crumbs = vec![Breadcrumb {
            label: "very-long-directory-name".to_string(),
            path: "/very-long-directory-name".to_string(),
            kind: CrumbKind::Segment,
        }];
        // 24 chars = 240 plus 16 px padding = 256 total; budget is width - 12.
        let fits = layout_breadcrumbs(&crumbs, 268.0, measure);
        assert_eq!(
            fits,
            BreadcrumbLayout {
                start: 0,
                ellipsis: false,
                last_truncated: false,
                last_text_width: None,
                last_max_width: None,
            }
        );
        let truncated = layout_breadcrumbs(&crumbs, 267.0, measure);
        assert_eq!(
            truncated,
            BreadcrumbLayout {
                start: 0,
                ellipsis: false,
                last_truncated: true,
                last_text_width: Some(239.0),
                last_max_width: Some(255.0),
            }
        );
    }

    #[test]
    fn breadcrumb_layout_truncates_a_single_home_crumb_without_ellipsis() {
        let measure = |label: &str| label.chars().count() as f32 * 10.0;
        let home = breadcrumbs("/home/user", "/home/user");
        assert_eq!(home.len(), 1);
        // 主目录: 16 padding + 21 icon/gap + 30 text = 67; budget is width - 12.
        let fits = layout_breadcrumbs(&home, 79.0, measure);
        assert!(!fits.ellipsis);
        assert!(!fits.last_truncated);
        let narrow = layout_breadcrumbs(&home, 78.0, measure);
        assert_eq!(
            narrow,
            BreadcrumbLayout {
                start: 0,
                ellipsis: false,
                last_truncated: true,
                last_text_width: Some(29.0),
                last_max_width: Some(66.0),
            }
        );
    }

    #[test]
    fn breadcrumb_layout_keeps_ancestor_ellipsis_until_no_room_for_its_chrome() {
        let crumbs = breadcrumbs("/home/user/penpot/exports", "/home/user");
        let measure = |label: &str| label.chars().count() as f32 * 10.0;
        // Full trail 257; width 232 gives budget 220, exactly fitting `… + penpot + exports`.
        let at_232 = layout_breadcrumbs(&crumbs, 232.0, measure);
        assert_eq!(
            at_232,
            BreadcrumbLayout {
                start: 1,
                ellipsis: true,
                last_truncated: false,
                last_text_width: None,
                last_max_width: None,
            }
        );
        // One pixel narrower drops penpot but still keeps the leading ancestor menu.
        let at_231 = layout_breadcrumbs(&crumbs, 231.0, measure);
        assert_eq!(
            at_231,
            BreadcrumbLayout {
                start: 2,
                ellipsis: true,
                last_truncated: false,
                last_text_width: None,
                last_max_width: None,
            }
        );
        // Budget 128 (width 140) fits `… + exports` exactly; one pixel less truncates only exports.
        let at_140 = layout_breadcrumbs(&crumbs, 140.0, measure);
        assert!(!at_140.last_truncated);
        assert!(at_140.ellipsis);
        let at_139 = layout_breadcrumbs(&crumbs, 139.0, measure);
        assert_eq!(
            at_139,
            BreadcrumbLayout {
                start: 2,
                ellipsis: true,
                last_truncated: true,
                last_text_width: Some(69.0),
                last_max_width: Some(85.0),
            }
        );
        // Budget 58 (width 70) fits the ellipsis chrome plus the last crumb's fixed shell.
        let at_70 = layout_breadcrumbs(&crumbs, 70.0, measure);
        assert_eq!(
            at_70,
            BreadcrumbLayout {
                start: 2,
                ellipsis: true,
                last_truncated: true,
                last_text_width: Some(0.0),
                last_max_width: Some(16.0),
            }
        );
        // Budget 57 (width 69) cannot fit `…` anymore: only the truncated last crumb remains.
        let at_69 = layout_breadcrumbs(&crumbs, 69.0, measure);
        assert_eq!(
            at_69,
            BreadcrumbLayout {
                start: 2,
                ellipsis: false,
                last_truncated: true,
                last_text_width: Some(41.0),
                last_max_width: Some(57.0),
            }
        );
    }

    #[test]
    fn breadcrumb_layout_grows_the_visible_suffix_with_width() {
        let crumbs = breadcrumbs(
            "/home/user/projects/markdown/W19-first/module/W19-L8-10/deep/current",
            "/home/user",
        );
        let measure = |label: &str| label.chars().count() as f32 * 10.0;
        let narrow = layout_breadcrumbs(&crumbs, 180.0, measure);
        let wide = layout_breadcrumbs(&crumbs, 420.0, measure);
        assert!(narrow.ellipsis && wide.ellipsis);
        assert!(!narrow.last_truncated && !wide.last_truncated);
        assert!(wide.start <= narrow.start);
        assert!(wide.start < crumbs.len());
    }
}
