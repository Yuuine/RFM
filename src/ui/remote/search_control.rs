//! Remote search and filter controls, plus the per-tab recursive scan
//! lifecycle helpers shared with session coordination.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use crate::app::AppShell;
use crate::sftp::{FsCommand, FsError, FsErrorKind, SearchHit, normalize_remote};
use crate::ui::remote::files::RemoteBrowser;
use crate::ui::remote::search::{SearchScope, SearchState};
use crate::ui::shell::tabs::{TabId, TabSlot};

/// Pause after the last keystroke before a recursive scan starts.
pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

// -- per-tab search helpers --------------------------------------------------

/// Cancels the in-flight recursive scan of a tab (if any) and clears its
/// index/progress while keeping the scope and the request-id counter.
pub(super) fn cancel_slot_search(slot: &mut TabSlot) {
    slot.search_debounce_task = None;
    if let Some(request_id) = slot.search.request_id.take() {
        let _ = slot.fs.send(FsCommand::CancelSearch { request_id });
    }
    slot.search.reset_scan();
}

/// Starts a recursive scan for the tab's current directory and `query`.
pub(super) fn start_slot_search(slot: &mut TabSlot, query: &str) {
    let query = query.trim();
    if slot.search.scope != SearchScope::Recursive || query.is_empty() {
        return;
    }
    if let Some(request_id) = slot.search.request_id.take() {
        let _ = slot.fs.send(FsCommand::CancelSearch { request_id });
    }
    let root = slot.remote.path.clone();
    let show_hidden = slot.remote.show_hidden;
    let request_id = slot.search.begin_scan(&root, query);
    slot.remote.clear_selection();
    if !slot.fs.send(FsCommand::StartSearch {
        request_id,
        root,
        show_hidden,
        query: query.to_string(),
    }) {
        slot.search
            .fail_scan(request_id, FsError::new(FsErrorKind::NotConnected));
    }
}

/// Restarts the recursive scan of a tab when it is still in recursive search
/// mode (used after a refresh or a hidden-files change).
pub(super) fn restart_slot_search(slot: &mut TabSlot) {
    if slot.search.scope == SearchScope::Recursive && !slot.remote.filter.trim().is_empty() {
        slot.search_debounce_task = None;
        let query = slot.remote.filter.clone();
        start_slot_search(slot, &query);
    }
}

/// True when a listing event belongs to the tab's pending path probe.
pub(super) fn is_pending_probe_listing(
    remote: &RemoteBrowser,
    request_id: u64,
    path: &str,
) -> bool {
    remote.pending_list.as_ref().is_some_and(|pending| {
        pending.probe && pending.request_id == request_id && pending.path == normalize_remote(path)
    })
}

/// True when a search engine event still belongs to the tab's displayed
/// recursive view (its own slot state, so inactive tabs keep working while a
/// background poll drains their events).
pub(super) fn search_event_in_view(
    search: &SearchState,
    remote: &RemoteBrowser,
    request_id: u64,
) -> bool {
    search.accepts_event_for_view(request_id, &remote.path, &remote.filter)
}

/// Accepts a search snapshot only while its request and recursive view are
/// still current, so a late snapshot can never prune another directory's
/// selection.
pub(super) fn accept_search_snapshot_in_view(
    search: &mut SearchState,
    remote: &mut RemoteBrowser,
    request_id: u64,
    hits: Arc<[SearchHit]>,
    matched: usize,
    scanned: usize,
    truncated: bool,
) -> bool {
    if !search_event_in_view(search, remote, request_id) {
        return false;
    }
    search.accept_snapshot(
        request_id,
        hits,
        matched,
        scanned,
        truncated,
        &mut remote.selection,
        &mut remote.anchor,
    )
}

impl AppShell {
    pub(super) fn clear_filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cancel_slot_search(&mut self.active);
        // Clear the browser filter as well as the input: when navigating to
        // the current directory (e.g. opening a search hit located in the
        // search root), `navigate_request` degrades to a refresh and keeps
        // `remote.filter`, which would otherwise leave the recursive view
        // active and spinning after the search state was reset.
        if !self.active.remote.filter.is_empty() {
            self.active.remote.set_filter("");
        }
        if !self
            .active
            .remote_ui
            .filter_input
            .read(cx)
            .value()
            .is_empty()
        {
            self.active
                .remote_ui
                .filter_input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// True when the recursive search results view is shown for this tab.
    pub(crate) fn recursive_search_active(&self) -> bool {
        self.active
            .search
            .recursive_active(&self.active.remote.filter)
    }

    /// Schedules a debounced recursive scan for the active tab when the
    /// current state is not already valid for the query.
    fn schedule_recursive_scan(&mut self, cx: &mut Context<Self>) {
        if self.active.search.scope != SearchScope::Recursive
            || self.active.remote.filter.trim().is_empty()
        {
            return;
        }
        if self
            .active
            .search
            .is_current_for(&self.active.remote.path, &self.active.remote.filter)
        {
            self.active.search_debounce_task = None;
            return;
        }
        let tab_id = self.active.id;
        self.active.search_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                this.start_debounced_search(tab_id);
                cx.notify();
            });
        }));
    }

    fn start_debounced_search(&mut self, tab_id: TabId) {
        if self.active.id == tab_id {
            if self.active.search.scope != SearchScope::Recursive
                || self.active.remote.filter.trim().is_empty()
                || self
                    .active
                    .search
                    .is_current_for(&self.active.remote.path, &self.active.remote.filter)
            {
                return;
            }
            let query = self.active.remote.filter.clone();
            start_slot_search(&mut self.active, &query);
            return;
        }
        if let Some(slot) = self
            .tabs
            .iter_mut()
            .find(|entry| entry.id == tab_id)
            .and_then(|entry| entry.slot.as_mut())
            && slot.search.scope == SearchScope::Recursive
            && !slot.remote.filter.trim().is_empty()
            && !slot
                .search
                .is_current_for(&slot.remote.path, &slot.remote.filter)
        {
            let query = slot.remote.filter.clone();
            start_slot_search(slot, &query);
        }
    }

    /// Toggles the「包含子文件夹」scope of the active tab.
    pub(crate) fn toggle_search_scope(&mut self, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        let scope = self.active.search.scope.toggled();
        self.active.search_debounce_task = None;
        match scope {
            SearchScope::Recursive => {
                self.active.search.scope = SearchScope::Recursive;
                if !self.active.remote.filter.trim().is_empty() {
                    cancel_slot_search(&mut self.active);
                    self.active.remote.clear_selection();
                    self.active.remote_ui.scroll = UniformListScrollHandle::new();
                    self.schedule_recursive_scan(cx);
                }
            }
            SearchScope::CurrentDir => {
                self.active.search.scope = SearchScope::CurrentDir;
                cancel_slot_search(&mut self.active);
                let filter = self.active.remote.filter.clone();
                self.active.remote.set_filter(&filter);
            }
        }
        cx.notify();
    }

    /// Retries a failed recursive scan immediately.
    pub(super) fn retry_recursive_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        self.focus_root(window, cx);
        self.active.search_debounce_task = None;
        let query = self.active.remote.filter.clone();
        start_slot_search(&mut self.active, &query);
        cx.notify();
    }

    pub(crate) fn on_filter_input_event(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let value = self
                    .active
                    .remote_ui
                    .filter_input
                    .read(cx)
                    .value()
                    .to_string();
                let recursive_scope = self.active.search.scope == SearchScope::Recursive;
                if recursive_scope && !value.trim().is_empty() {
                    // While recursive results own the list, keep the typed
                    // fallback filter text without pruning the search selection.
                    self.active.remote.set_filter_text(&value);
                    let root = self.active.remote.path.clone();
                    if self.active.search.is_current_for(&root, &value) {
                        self.active.search_debounce_task = None;
                        if self.active.search.completed {
                            let (search, remote) =
                                (&mut self.active.search, &mut self.active.remote);
                            let _ =
                                search.narrow_to(&value, &mut remote.selection, &mut remote.anchor);
                        }
                    } else if self.active.search.can_narrow_locally(&root, &value) {
                        self.active.search_debounce_task = None;
                        let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                        let _ = search.narrow_to(&value, &mut remote.selection, &mut remote.anchor);
                    } else {
                        // Not a safe local narrowing: cancel the old scan, clear
                        // the snapshot and start a new debounced scan.
                        cancel_slot_search(&mut self.active);
                        self.active.remote.clear_selection();
                        self.active.remote_ui.scroll = UniformListScrollHandle::new();
                        self.schedule_recursive_scan(cx);
                    }
                } else if self.active.remote.filter != value
                    || self.active.search.scan_started
                    || self.active.search_debounce_task.is_some()
                {
                    cancel_slot_search(&mut self.active);
                    self.active.remote.set_filter(&value);
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.search_enter_select(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    /// Enter inside the search box: with nothing selected, selects the first
    /// result and returns focus to the list.
    fn search_enter_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.active.remote.selected_count() > 0 {
            return;
        }
        let first = if self.recursive_search_active() {
            self.active
                .search
                .visible
                .first()
                .map(|hit| hit.entry.path.clone())
        } else if self.active.remote.has_filter() {
            self.active
                .remote
                .visible
                .first()
                .map(|entry| entry.path.clone())
        } else {
            None
        };
        let Some(path) = first else {
            return;
        };
        self.active.remote.selection.clear();
        self.active.remote.selection.insert(path.clone());
        self.active.remote.anchor = Some(path);
        self.active
            .remote_ui
            .scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.focus_root(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::config::{ColumnWidths, SortPreference};
    use crate::sftp::{EntryKind, FsEntry, FsError, FsErrorKind, SearchHit};
    use crate::ui::remote::files::{ListOutcome, RemoteBrowser};
    use crate::ui::remote::search::{SearchScope, SearchState};

    use super::{accept_search_snapshot_in_view, is_pending_probe_listing, search_event_in_view};

    fn test_entry(path: &str, name: &str) -> FsEntry {
        FsEntry {
            name: name.to_string(),
            path: path.to_string(),
            kind: EntryKind::File,
            size: Some(1),
            modified: None,
            mode: None,
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        }
    }

    fn test_hit(name: &str, relative_dir: &str) -> SearchHit {
        let path = if relative_dir.is_empty() {
            format!("/root/{name}")
        } else {
            format!("/root/{relative_dir}/{name}")
        };
        SearchHit {
            entry: test_entry(&path, name),
            relative_dir: relative_dir.to_string(),
        }
    }

    fn test_browser(path: &str) -> RemoteBrowser {
        RemoteBrowser::new(
            path,
            SortPreference::default(),
            false,
            ColumnWidths::default(),
        )
    }

    #[test]
    fn late_snapshot_after_leaving_search_keeps_new_directory_selection() {
        let mut search = SearchState::default();
        search.scope = SearchScope::Recursive;
        let mut browser = test_browser("/root");
        browser.filter = "txt".to_string();
        let old_id = search.begin_scan("/root", "txt");

        // Leaving the recursive view cancels the old request before navigation
        // (cancel_slot_search calls reset_scan); locating a hit then selects
        // and reveals it once the destination listing arrives.
        search.reset_scan();
        let (list_id, list_path) = browser.navigate_request("/other");
        browser.pending_select = Some("/other/keep.txt".to_string());
        assert_eq!(
            browser.on_listed(
                list_id,
                &list_path,
                vec![test_entry("/other/keep.txt", "keep.txt")],
            ),
            ListOutcome::Listed { probe: false }
        );
        assert_eq!(browser.path, "/other");
        assert!(browser.selection.contains("/other/keep.txt"));
        assert_eq!(browser.anchor.as_deref(), Some("/other/keep.txt"));

        let late_hits: Arc<[SearchHit]> = Arc::from(vec![test_hit("old.txt", "src")]);
        assert!(!search_event_in_view(&search, &browser, old_id));
        assert!(!accept_search_snapshot_in_view(
            &mut search,
            &mut browser,
            old_id,
            late_hits,
            1,
            1,
            false,
        ));
        assert!(search.visible.is_empty());
        assert_eq!(
            browser.selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/other/keep.txt".to_string()],
            "late snapshot must not prune the new directory selection"
        );
        assert_eq!(browser.anchor.as_deref(), Some("/other/keep.txt"));
    }

    #[test]
    fn stale_request_with_same_id_is_ignored_after_view_changes() {
        let mut search = SearchState::default();
        search.scope = SearchScope::Recursive;
        let old_id = search.begin_scan("/root", "txt");
        let mut browser = test_browser("/other");
        browser.set_entries(vec![test_entry("/other/keep.txt", "keep.txt")]);
        browser.rebuild_visible();
        browser.selection.insert("/other/keep.txt".to_string());
        browser.anchor = Some("/other/keep.txt".to_string());

        // Even without resetting the old request, a different directory/query
        // is no longer the recursive view that owns this request.
        assert_eq!(search.request_id, Some(old_id));
        assert!(!search_event_in_view(&search, &browser, old_id));
        assert!(!accept_search_snapshot_in_view(
            &mut search,
            &mut browser,
            old_id,
            Arc::from(vec![test_hit("old.txt", "src")]),
            1,
            1,
            false,
        ));
        assert_eq!(
            browser.selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/other/keep.txt".to_string()]
        );
        assert_eq!(browser.anchor.as_deref(), Some("/other/keep.txt"));
    }

    #[test]
    fn active_recursive_scan_continues_and_local_narrowing_still_works() {
        let mut search = SearchState::default();
        search.scope = SearchScope::Recursive;
        let mut browser = test_browser("/root");
        browser.set_entries(vec![
            test_entry("/root/config", "config"),
            test_entry("/root/const.txt", "const.txt"),
        ]);
        browser.rebuild_visible();
        browser.filter = "co".to_string();
        browser.selection.insert("/root/config".to_string());
        browser.selection.insert("/root/old".to_string());
        browser.anchor = Some("/root/old".to_string());
        let id = search.begin_scan("/root", "co");

        // Case/whitespace-only query edits continue the same recursive scan.
        browser.filter = "  CO ".to_string();
        assert!(search_event_in_view(&search, &browser, id));
        let hits: Arc<[SearchHit]> =
            Arc::from(vec![test_hit("config", ""), test_hit("const.txt", "src")]);
        assert!(accept_search_snapshot_in_view(
            &mut search,
            &mut browser,
            id,
            hits,
            2,
            3,
            false,
        ));
        assert_eq!(
            browser.selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/root/config".to_string()]
        );
        assert_eq!(browser.anchor, None);

        let in_view = search_event_in_view(&search, &browser, id);
        assert!(in_view);
        assert!(search.accept_finished(id, 2, 3, false));

        let narrowed = "conf".to_string();
        browser.filter = narrowed.clone();
        assert!(search.can_narrow_locally("/root", &narrowed));
        assert!(search.narrow_to(&narrowed, &mut browser.selection, &mut browser.anchor));
        assert_eq!(search.visible.len(), 1);
        assert_eq!(search.visible[0].entry.name, "config");
        assert!(!search_event_in_view(&search, &browser, id));
    }

    #[test]
    fn failed_probe_keeps_recursive_search_and_selection() {
        let mut search = SearchState::default();
        search.scope = SearchScope::Recursive;
        let mut browser = test_browser("/root");
        let (list_id, list_path) = browser.navigate_request("/root");
        assert_eq!(
            browser.on_listed(
                list_id,
                &list_path,
                vec![test_entry("/root/a.txt", "a.txt")],
            ),
            ListOutcome::Listed { probe: false }
        );
        browser.filter = "txt".to_string();
        browser.rebuild_visible();
        browser.selection.insert("/root/a.txt".to_string());
        browser.anchor = Some("/root/a.txt".to_string());
        let scan_id = search.begin_scan("/root", "txt");

        let (probe_id, probe_path) = browser.probe_request("/missing");
        let outcome = browser.on_list_failed(
            probe_id,
            &probe_path,
            FsError::new(FsErrorKind::PermissionDenied),
        );
        assert!(matches!(outcome, ListOutcome::ProbeFailed(_)));
        assert_eq!(browser.path, "/root");
        assert_eq!(browser.filter, "txt");
        assert_eq!(
            browser.selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/root/a.txt".to_string()]
        );
        assert_eq!(browser.anchor.as_deref(), Some("/root/a.txt"));
        assert!(search_event_in_view(&search, &browser, scan_id));
        assert!(accept_search_snapshot_in_view(
            &mut search,
            &mut browser,
            scan_id,
            Arc::from(vec![test_hit("a.txt", "")]),
            1,
            1,
            false,
        ));
        assert_eq!(
            browser.selection.iter().cloned().collect::<Vec<_>>(),
            vec!["/root/a.txt".to_string()]
        );
    }

    #[test]
    fn pending_probe_detection_matches_only_the_live_probe() {
        let mut browser = test_browser("/root");
        let (probe_id, probe_path) = browser.probe_request("/other");
        assert!(is_pending_probe_listing(&browser, probe_id, &probe_path));
        assert!(!is_pending_probe_listing(
            &browser,
            probe_id + 1,
            &probe_path
        ));
        assert!(!is_pending_probe_listing(&browser, probe_id, "/elsewhere"));
        let (normal_id, normal_path) = browser.navigate_request("/other");
        assert!(!is_pending_probe_listing(&browser, normal_id, &normal_path));
    }
}
