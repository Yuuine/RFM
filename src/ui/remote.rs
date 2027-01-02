//! Remote view: top bar (connection pill, breadcrumbs / path input, search
//! box), left navigation, view toolbar, virtualised file list,
//! empty/loading/error states and the status bar.
//!
//! The pure browser state lives in [`crate::ui::files`]; this module owns the
//! GPUI inputs, scrolling and event handlers (`impl AppShell`), forwarding
//! directory listings to [`crate::sftp::FsService`] and folding its events
//! back into the browser state.

mod details;
mod file_table;
mod navigation;
mod sidebar;
mod toolbar;
pub(crate) mod toolbar_menu;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, MenuAction, MenuKind, OpenMenu};
use crate::config::{ColumnWidths, DrawerPage, SettingsStore, SortColumn};
use crate::sftp::{
    EntryKind, FsCommand, FsEntry, FsError, FsErrorKind, SearchHit, expand_path_input,
    file_name_remote, join_remote, normalize_remote, parent_remote, validate_entry_name,
};
use crate::ssh::{ConnectionState, ConsoleRequest};
use crate::ui::console_command::{console_keyword, console_suggestion, sanitize_title};
use crate::ui::files::{
    Breadcrumb, Column, InlineEdit, InlineEditKind, ListOutcome, RemoteBrowser,
};
use crate::ui::font_scale::font_px;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::palette::*;
use crate::ui::search::{SearchScope, SearchState};
use crate::ui::state::{RemoteSession, Screen, ToastKind, reconnect_banner_message};
use crate::ui::tabs::{TabId, TabSlot};
use crate::ui::widgets::*;

use self::file_table::{
    InlineRowEdit, build_file_row, build_search_row, file_table_content_width, fitted_column_widths,
};
pub(crate) use self::sidebar::PinDragState;

/// Toolbar height below the top bar.
pub(crate) const REMOTE_TOOLBAR_HEIGHT: f32 = 52.0;
/// Delay before the loading indicator appears, to avoid flicker.
const LOADING_INDICATOR_DELAY: Duration = Duration::from_millis(100);
/// Pause after the last keystroke before a recursive scan starts.
pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
/// Scrollbar overlay hit width (fits inside the list's 24 px right padding).
const SCROLLBAR_WIDTH: f32 = 12.0;
/// Scrollbar thumb width at rest / on hover / while dragging.
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const SCROLLBAR_THUMB_WIDTH_ACTIVE: f32 = 8.0;
/// Minimum thumb height so it stays easy to grab on very long lists.
const SCROLLBAR_MIN_THUMB: f32 = 28.0;
/// Horizontal inset of the row selection surface (Playground `.data::before`
/// uses `inset: 1px 9px`). Without the overlay scrollbar it is also the row's
/// right inset; the 1 px surface border is added on top of it.
const ROW_INSET: f32 = 9.0;
/// Distance of the overlay scrollbar from the list area's right edge.
const SCROLLBAR_RIGHT_OFFSET: f32 = 4.0;
/// Gap between the overlay scrollbar and the selected-row border.
const SCROLLBAR_ROW_GAP: f32 = 4.0;

/// Right inset of list rows so the selected-row border stays clear of the
/// overlay scrollbar when it is visible.
fn row_right_inset(scrollbar_visible: bool) -> f32 {
    if scrollbar_visible {
        SCROLLBAR_RIGHT_OFFSET + SCROLLBAR_WIDTH + SCROLLBAR_ROW_GAP
    } else {
        ROW_INSET
    }
}

/// Width of the list column inside the workspace. The sidebar keeps using the
/// original window width; an open details panel reserves its actual width.
fn list_viewport_width(viewport_width: f32, details_width: f32) -> f32 {
    let main_width = (viewport_width - nav_width(viewport_width)).max(0.0);
    let details_width = if details_width.is_finite() {
        details_width.max(0.0)
    } else {
        0.0
    };
    (main_width - details_width).max(0.0)
}

/// Scrollbar-page distance for a list viewport: one viewport minus one row of
/// overlap (the row height follows the selected density).
fn page_scroll_step(viewport: f32, row_height: f32) -> f32 {
    (viewport - row_height).max(row_height)
}

/// Sub-pixel tolerance for treating a scroll offset as at the list's bottom
/// edge; matches the scrollbar visibility tolerance in `scrollbar_geometry`.
const SCROLL_BOTTOM_EPSILON: f32 = 0.5;

/// Converts a list's vertical scroll offset from one row height to another.
///
/// The old offset is split into the first visible row index and its intra-row
/// offset; the intra-row offset is rescaled with the new row height so the
/// same row stays at the top of the viewport. A list that was at its bottom
/// stays at the new bottom, a list that could not scroll stays at the top,
/// and the result is clamped to the new scrollable range.
fn remap_scroll_offset_for_density(
    old_row_height: f32,
    new_row_height: f32,
    old_offset: f32,
    viewport: f32,
    old_content_height: f32,
    new_content_height: f32,
) -> f32 {
    if !old_row_height.is_finite()
        || !new_row_height.is_finite()
        || old_row_height <= 0.0
        || new_row_height <= 0.0
        || !viewport.is_finite()
        || viewport <= 0.0
        || !old_content_height.is_finite()
        || !new_content_height.is_finite()
    {
        return 0.0;
    }
    let old_max_scroll = (old_content_height - viewport).max(0.0);
    let new_max_scroll = (new_content_height - viewport).max(0.0);
    if old_max_scroll <= SCROLL_BOTTOM_EPSILON || new_max_scroll <= SCROLL_BOTTOM_EPSILON {
        return 0.0;
    }
    let old_offset = if old_offset.is_finite() {
        old_offset.clamp(0.0, old_max_scroll)
    } else {
        0.0
    };
    if old_offset >= old_max_scroll - SCROLL_BOTTOM_EPSILON {
        return new_max_scroll;
    }
    let first_row = (old_offset / old_row_height).floor();
    let intra_row = old_offset - first_row * old_row_height;
    let new_offset = first_row * new_row_height + (intra_row / old_row_height) * new_row_height;
    new_offset.clamp(0.0, new_max_scroll)
}

/// Re-anchors one uniform list after a row-height change and updates GPUI's
/// cached list size in the same step.
///
/// GPUI's `UniformList::prepaint` stores the padded viewport size in
/// `last_item_size.item` (despite the field name) and the full scrollable
/// content size in `last_item_size.contents`. Rendering reads that cached size
/// before prepaint refreshes it, so replacing `contents.height` here makes the
/// next frame compute the scrollbar visibility, geometry and row right inset
/// from the new density immediately instead of showing a stale first frame.
fn remap_list_scroll_for_density(
    scroll: &UniformListScrollHandle,
    old_row_height: f32,
    new_row_height: f32,
    item_count: usize,
) {
    let mut state = scroll.0.borrow_mut();
    let Some(mut size) = state.last_item_size else {
        return;
    };
    let viewport = f32::from(size.item.height);
    let old_content = f32::from(size.contents.height);
    let new_content = new_row_height * item_count as f32;
    let old_offset = -f32::from(state.base_handle.offset().y);
    let new_offset = remap_scroll_offset_for_density(
        old_row_height,
        new_row_height,
        old_offset,
        viewport,
        old_content,
        new_content,
    );
    size.contents.height = px(new_content);
    state.last_item_size = Some(size);
    state.base_handle.set_offset(point(px(0.), px(-new_offset)));
}

/// Number of rows in the list a tab is currently showing: recursive search
/// hits while that view owns the list, otherwise the filtered directory rows.
fn slot_list_item_count(slot: &TabSlot) -> usize {
    if slot.search.recursive_active(&slot.remote.filter) {
        slot.search.visible.len()
    } else {
        slot.remote.visible_len()
    }
}

/// Remaps a tab's current remote list (file list or recursive search results).
fn remap_slot_scroll_for_density(slot: &mut TabSlot, old_row_height: f32, new_row_height: f32) {
    remap_list_scroll_for_density(
        &slot.remote_ui.scroll,
        old_row_height,
        new_row_height,
        slot_list_item_count(slot),
    );
}

/// Action a visible file-list row performs when clicked or opened with Enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowActivation {
    Select,
    EnterDirectory,
    OpenDetails,
}

fn row_activation(double_click: bool, ctrl: bool, shift: bool, enterable: bool) -> RowActivation {
    if !double_click || ctrl || shift {
        RowActivation::Select
    } else if enterable {
        RowActivation::EnterDirectory
    } else {
        RowActivation::OpenDetails
    }
}

/// Target visible index for ArrowUp/ArrowDown, matching Web `moveSelection`:
/// start from the last selected visible row; with no selection Down starts at
/// the first row and Up at the last; movement clamps without wrapping.
fn move_selection_target(
    count: usize,
    mut selected: impl FnMut(usize) -> bool,
    down: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let current = (0..count).rev().find(|&index| selected(index));
    Some(match current {
        None if down => 0,
        None => count - 1,
        Some(index) if down => (index + 1).min(count - 1),
        Some(index) => index.saturating_sub(1),
    })
}

/// Remote Esc precedence: close active edits/filter first, then the details
/// panel, and clear the selection only after the panel has closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemoteEscapeAction {
    CancelPathEdit,
    CancelInlineEdit,
    ClearFilter,
    LeaveFilter,
    CloseDetails,
    ClearSelection,
    None,
}

fn remote_escape_action(
    path_editing: bool,
    inline_editing: bool,
    filter_focused: bool,
    filter_non_empty: bool,
    details_open: bool,
    has_selection: bool,
) -> RemoteEscapeAction {
    if path_editing {
        RemoteEscapeAction::CancelPathEdit
    } else if inline_editing {
        RemoteEscapeAction::CancelInlineEdit
    } else if filter_focused {
        if filter_non_empty {
            RemoteEscapeAction::ClearFilter
        } else {
            RemoteEscapeAction::LeaveFilter
        }
    } else if details_open {
        RemoteEscapeAction::CloseDetails
    } else if has_selection {
        RemoteEscapeAction::ClearSelection
    } else {
        RemoteEscapeAction::None
    }
}

/// Ctrl+J in the remote view must defer while an editor, text input, popup
/// menu or transfer conflict owns the keyboard.
fn ctrl_j_blocked_by_editor_or_overlay(
    editing: bool,
    input_focused: bool,
    overlay: bool,
    conflict: bool,
) -> bool {
    editing || input_focused || overlay || conflict
}

/// Overlays that own the keyboard and block remote list shortcuts.
#[derive(Clone, Copy, Debug, Default)]
struct RemoteShortcutOverlays {
    menu: bool,
    dialog: bool,
    host_key: bool,
    pending_close_confirm: bool,
    delete_confirm: bool,
    remote_delete: bool,
    paste_confirm: bool,
    log_filter_menu: bool,
    font_picker: bool,
    file_dialog_pending: bool,
}

impl RemoteShortcutOverlays {
    fn is_blocking(self) -> bool {
        self.menu
            || self.dialog
            || self.host_key
            || self.pending_close_confirm
            || self.delete_confirm
            || self.remote_delete
            || self.paste_confirm
            || self.log_filter_menu
            || self.font_picker
            || self.file_dialog_pending
    }
}

/// The local details panel may be closed with Esc even while reconnect blocks
/// reopening it (or using the toolbar toggle).
fn details_change_allowed(open: bool, reconnecting: bool) -> bool {
    !(open && reconnecting)
}

/// Which toolbar button was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoteToolbarAction {
    UploadFile,
    UploadFolder,
    Paste,
    Download,
    Rename,
    Delete,
}

/// Origin of a column-resize drag in the list header.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ColumnResizeOrigin {
    pub(crate) column: Column,
    pub(crate) start_x: f32,
    pub(crate) start_width: f32,
    pub(crate) stored_start_width: f32,
}

/// Origin of a scrollbar thumb drag.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollbarDragOrigin {
    start_y: f32,
    start_offset: f32,
    track_height: f32,
    thumb_height: f32,
    max_scroll: f32,
}

/// Pure scrollbar geometry derived from the list viewport and content sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollbarGeometry {
    viewport: f32,
    max_scroll: f32,
    offset: f32,
    thumb_top: f32,
    thumb_height: f32,
}

/// Pending confirmation of a remote delete.
#[derive(Clone, Debug)]
pub(crate) struct RemoteDeleteConfirm {
    pub(crate) entries: Vec<FsEntry>,
}

/// GPUI-side state of the remote view (inputs, scrolling, editor handles).
pub(crate) struct RemoteUi {
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) path_input: Entity<InputState>,
    pub(crate) inline_input: Option<Entity<InputState>>,
    /// Subscriptions of the persistent filter/path inputs.
    _subscriptions: Vec<Subscription>,
    /// Subscription of the current inline editor (dropped when it closes).
    pub(crate) inline_subscription: Option<Subscription>,
    pub(crate) path_editing: bool,
    pub(crate) path_error: Option<String>,
    /// The candidate bar was dismissed with Esc for the current edit; typing
    /// re-opens it.
    pub(crate) path_suggestions_dismissed: bool,
    pub(crate) inline_focus_pending: bool,
    pub(crate) focus_root_pending: bool,
    pub(crate) scroll: UniformListScrollHandle,
    /// The right-hand details panel is visible for this tab.
    pub(crate) details_open: bool,
    /// In-flight details divider drag; cleared when the panel, session or tab
    /// changes so a drag cannot resume or write into another tab.
    details_resize: Option<details::DetailsResize>,
    pub(crate) loading_since: Option<Instant>,
    pub(crate) loading_spinner_shown: bool,
    pub(crate) column_resize: Option<ColumnResizeOrigin>,
    /// Active scrollbar thumb drag.
    pub(crate) scrollbar_drag: Option<ScrollbarDragOrigin>,
    /// Native file dialog is open (rfd background thread).
    pub(crate) file_dialog_pending: bool,
}

impl RemoteUi {
    pub(crate) fn new(
        filter_input: Entity<InputState>,
        path_input: Entity<InputState>,
        subscriptions: Vec<Subscription>,
        _settings: &SettingsStore,
    ) -> Self {
        Self {
            filter_input,
            path_input,
            inline_input: None,
            _subscriptions: subscriptions,
            inline_subscription: None,
            path_editing: false,
            path_error: None,
            path_suggestions_dismissed: false,
            inline_focus_pending: false,
            focus_root_pending: false,
            scroll: UniformListScrollHandle::new(),
            details_open: false,
            details_resize: None,
            loading_since: None,
            loading_spinner_shown: false,
            column_resize: None,
            scrollbar_drag: None,
            file_dialog_pending: false,
        }
    }

    /// Cancels an in-flight details divider drag without changing the panel's
    /// visibility or committed width.
    pub(crate) fn cancel_details_resize(&mut self) {
        self.details_resize = None;
    }

    /// Called by the poll timer: returns `true` when the delayed loading
    /// indicator just became visible.
    pub(crate) fn tick_loading_indicator(&mut self, browser: &RemoteBrowser) -> bool {
        if !browser.loading {
            self.loading_since = None;
            self.loading_spinner_shown = false;
            return false;
        }
        if let Some(since) = self.loading_since
            && !self.loading_spinner_shown
            && since.elapsed() >= LOADING_INDICATOR_DELAY
        {
            self.loading_spinner_shown = true;
            return true;
        }
        false
    }

    fn mark_loading_started(&mut self) {
        self.loading_since = Some(Instant::now());
        self.loading_spinner_shown = false;
    }

    fn mark_loading_finished(&mut self) {
        self.loading_since = None;
        self.loading_spinner_shown = false;
    }

    fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<AppShell>) {
        self.filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.path_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.path_editing = false;
        self.path_error = None;
        self.path_suggestions_dismissed = false;
    }

    fn close_inline_input(&mut self) {
        self.inline_input = None;
        self.inline_subscription = None;
        self.inline_focus_pending = false;
    }
}

// -- per-tab search helpers --------------------------------------------------

/// Cancels the in-flight recursive scan of a tab (if any) and clears its
/// index/progress while keeping the scope and the request-id counter.
fn cancel_slot_search(slot: &mut TabSlot) {
    slot.search_debounce_task = None;
    if let Some(request_id) = slot.search.request_id.take() {
        let _ = slot.fs.send(FsCommand::CancelSearch { request_id });
    }
    slot.search.reset_scan();
}

/// Starts a recursive scan for the tab's current directory and `query`.
fn start_slot_search(slot: &mut TabSlot, query: &str) {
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
fn restart_slot_search(slot: &mut TabSlot) {
    if slot.search.scope == SearchScope::Recursive && !slot.remote.filter.trim().is_empty() {
        slot.search_debounce_task = None;
        let query = slot.remote.filter.clone();
        start_slot_search(slot, &query);
    }
}

/// True when a listing event belongs to the tab's pending path probe.
fn is_pending_probe_listing(remote: &RemoteBrowser, request_id: u64, path: &str) -> bool {
    remote.pending_list.as_ref().is_some_and(|pending| {
        pending.probe && pending.request_id == request_id && pending.path == normalize_remote(path)
    })
}

/// True when a search engine event still belongs to the tab's displayed
/// recursive view (its own slot state, so inactive tabs keep working while a
/// background poll drains their events).
fn search_event_in_view(search: &SearchState, remote: &RemoteBrowser, request_id: u64) -> bool {
    search.accepts_event_for_view(request_id, &remote.path, &remote.filter)
}

/// Accepts a search snapshot only while its request and recursive view are
/// still current, so a late snapshot can never prune another directory's
/// selection.
fn accept_search_snapshot_in_view(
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
    // -- session lifecycle --------------------------------------------------

    /// Called when the engine reports a connected session: bind the live
    /// SFTP session, reset the browser preferences from settings and request
    /// the home directory listing.
    pub(crate) fn begin_remote_session(
        &mut self,
        session: &RemoteSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.settings.settings();
        self.active.remote = RemoteBrowser::new(
            &session.home_dir,
            settings.sort,
            settings.show_hidden,
            settings.column_widths,
        );
        self.active.restore_fallback_home = None;
        if let Some(location) = self.active.restored_remote.take()
            && (location.path.is_some()
                || !location.back.is_empty()
                || !location.forward.is_empty())
        {
            self.active.remote.restore_location(
                location.path.as_deref(),
                &location.back,
                &location.forward,
            );
            if self.active.remote.path != self.active.remote.home_dir {
                self.active.restore_fallback_home = Some(self.active.remote.home_dir.clone());
            }
        }
        cancel_slot_search(&mut self.active);
        self.active.remote_ui.clear_inputs(window, cx);
        self.active.remote_ui.close_inline_input();
        self.active.remote_ui.scroll = UniformListScrollHandle::new();
        self.active.remote_ui.details_open = false;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.column_resize = None;
        self.active.remote_ui.scrollbar_drag = None;
        self.active.remote_ui.mark_loading_finished();
        self.active.remote_ui.focus_root_pending = true;
        self.active.remote_delete = None;
        self.active.paste_confirm = None;
        self.active.paste_focus_pending = false;

        if let Some(active) = self.active.ssh.active_sftp() {
            self.active.fs.attach(active);
            self.request_refresh(cx);
        } else {
            self.active.remote.load_error = Some(FsError::new(FsErrorKind::NotConnected));
            self.active.remote.loaded_once = true;
        }
        cx.notify();
    }

    /// Called when a session ends: detach the SFTP worker and drop transient
    /// remote-view UI state.
    pub(crate) fn end_remote_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cancel_slot_search(&mut self.active);
        self.active.fs.detach();
        self.active.restored_remote = None;
        self.active.restore_fallback_home = None;
        self.active.remote_delete = None;
        self.active.paste_confirm = None;
        self.active.paste_focus_pending = false;
        self.active.remote.pending_list = None;
        self.active.remote.loading = false;
        self.active.remote.inline_edit = None;
        self.active.remote.pending_new_folder = None;
        self.active.remote.pending_new_file = None;
        self.active.remote.pending_delete = None;
        self.active.remote.deleting.clear();
        self.active.remote_ui.close_inline_input();
        self.active.remote_ui.clear_inputs(window, cx);
        self.active.remote_ui.mark_loading_finished();
        self.active.remote_ui.details_open = false;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.column_resize = None;
        self.active.remote_ui.scrollbar_drag = None;
        self.active.remote_ui.focus_root_pending = true;
        cx.notify();
    }

    /// Keeps the remote snapshot visible but detaches all live SFTP work
    /// while automatic reconnect is in progress. Filter text, sorting,
    /// selection, entries and scroll position are preserved.
    pub(crate) fn suspend_remote_session_for_reconnect(&mut self, cx: &mut Context<Self>) {
        cancel_slot_search(&mut self.active);
        self.active.remote.pending_select = None;
        self.active.remote.reveal_index = None;
        self.active.fs.detach();
        self.active.reconnect_target = None;
        self.active.menu = None;
        self.active.delete_confirm = None;
        self.active.delete_focus_pending = false;
        self.active.remote_delete = None;
        self.active.paste_confirm = None;
        self.active.paste_focus_pending = false;
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote.pending_new_folder = None;
        self.active.remote.pending_new_file = None;
        self.active.remote.pending_delete = None;
        self.active.remote.deleting.clear();
        self.active.remote.delete_paths.clear();
        self.active.remote.delete_failures.clear();
        self.active.remote.deleted_count = 0;
        self.active.remote.pending_list = None;
        self.active.remote.loading = false;
        self.active.remote_ui.path_editing = false;
        self.active.remote_ui.path_error = None;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.column_resize = None;
        self.active.remote_ui.scrollbar_drag = None;
        self.active.remote_ui.file_dialog_pending = false;
        self.active.remote_ui.mark_loading_finished();
        self.log_console.filter_menu_open = false;
        cx.notify();
    }

    /// Rebinds a reconnected session to the existing remote snapshot and
    /// re-lists the current directory (sorting/filter/selection preserved).
    pub(crate) fn restore_remote_session_after_reconnect(
        &mut self,
        session: &crate::ui::state::RemoteSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.active.reconnect_target.take();
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote.pending_new_folder = None;
        self.active.remote.pending_new_file = None;
        self.active.remote.pending_delete = None;
        self.active.remote.deleting.clear();
        self.active.remote.delete_paths.clear();
        self.active.remote.delete_failures.clear();
        self.active.remote.deleted_count = 0;
        self.active.remote.pending_list = None;
        self.active.remote.home_dir = session.home_dir.clone();
        if let Some(active) = self.active.ssh.active_sftp() {
            self.active.fs.attach(active);
            if let Some(target) = target {
                let target = crate::sftp::normalize_remote(&target);
                if target != self.active.remote.path {
                    self.remote_navigate_to(&target, window, cx);
                } else {
                    let (id, path) = self.active.remote.refresh_request();
                    self.active.remote_ui.mark_loading_started();
                    self.send_list_dir(id, path, cx);
                }
            } else {
                let (id, path) = self.active.remote.refresh_request();
                self.active.remote_ui.mark_loading_started();
                self.send_list_dir(id, path, cx);
            }
            if self.active.search.scope == SearchScope::Recursive
                && !self.active.remote.filter.trim().is_empty()
            {
                restart_slot_search(&mut self.active);
            }
        } else {
            self.active.remote.loading = false;
            self.active.remote.loaded_once = true;
            self.active.remote.load_error = Some(crate::sftp::FsError::new(
                crate::sftp::FsErrorKind::NotConnected,
            ));
            self.active.remote.selection.clear();
            self.active.remote.anchor = None;
            self.active.remote_ui.details_open = false;
            self.active.remote_ui.details_resize = None;
            self.active.remote_ui.mark_loading_finished();
        }
        cx.notify();
    }

    /// Seeds the remote view with deterministic RFC 5737 demo data for the
    /// `--automation-scenario connected` screenshot path (no server needed).
    pub(crate) fn seed_demo_remote(&mut self, cx: &mut Context<Self>) {
        cancel_slot_search(&mut self.active);
        let mut entries = Vec::new();
        let mut push = |name: &str, kind: EntryKind, size: Option<u64>, mode: u32, mtime: u64| {
            let path = format!("/home/user/project/{}", name);
            entries.push(FsEntry {
                name: name.to_string(),
                path,
                kind,
                size,
                modified: Some(mtime),
                mode: Some(mode),
                symlink_target: None,
                symlink_resolved: None,
                symlink_is_dir: false,
            });
        };
        push(".git", EntryKind::Directory, None, 0o040_755, 1_766_209_320);
        push("src", EntryKind::Directory, None, 0o040_755, 1_766_229_000);
        push(
            "tests",
            EntryKind::Directory,
            None,
            0o040_755,
            1_766_123_500,
        );
        push(
            ".gitignore",
            EntryKind::File,
            Some(92),
            0o100_644,
            1_766_112_000,
        );
        push(
            "Cargo.lock",
            EntryKind::File,
            Some(12_700),
            0o100_644,
            1_766_229_000,
        );
        push(
            "Cargo.toml",
            EntryKind::File,
            Some(1_230),
            0o100_644,
            1_766_229_000,
        );
        push(
            "README.md",
            EntryKind::File,
            Some(3_890),
            0o100_644,
            1_766_345_100,
        );
        push(
            "Makefile",
            EntryKind::File,
            Some(2_150),
            0o100_644,
            1_766_068_320,
        );
        push(
            "config.yaml",
            EntryKind::File,
            Some(876),
            0o100_644,
            1_766_345_800,
        );
        push("data", EntryKind::Directory, None, 0o040_755, 1_766_346_000);
        push(
            "notes.md",
            EntryKind::File,
            Some(2_457),
            0o100_644,
            1_766_390_320,
        );
        push(
            "train.log",
            EntryKind::File,
            Some(47_400_000),
            0o100_644,
            1_766_386_500,
        );
        push(
            "results.csv",
            EntryKind::File,
            Some(131_072),
            0o100_644,
            1_766_386_500,
        );
        push(
            "old_config",
            EntryKind::Directory,
            None,
            0o040_755,
            1_765_392_000,
        );
        push(
            "backup.tar.gz",
            EntryKind::File,
            Some(1_932_735_283),
            0o100_644,
            1_766_250_300,
        );
        push(
            "run.sh",
            EntryKind::File,
            Some(620),
            0o100_755,
            1_766_257_200,
        );
        push(
            "tokenizer.py",
            EntryKind::File,
            Some(8_600),
            0o100_644,
            1_766_220_400,
        );
        push(".env", EntryKind::File, Some(412), 0o100_600, 1_766_150_800);
        push(
            "experiments",
            EntryKind::Directory,
            None,
            0o040_755,
            1_766_466_500,
        );
        let session_path = "/home/user/project";
        self.active.remote.home_dir = "/home/user".to_string();
        self.active.remote.path = session_path.to_string();
        self.active.remote.entries = entries;
        self.active.remote.loading = false;
        self.active.remote.load_error = None;
        self.active.remote.loaded_once = true;
        self.active.remote.selection.clear();
        self.active
            .remote
            .selection
            .insert("/home/user/project/notes.md".to_string());
        self.active
            .remote
            .selection
            .insert("/home/user/project/train.log".to_string());
        self.active.remote.anchor = Some("/home/user/project/notes.md".to_string());
        self.active.remote.rebuild_visible();
        self.active.remote_ui.details_open = false;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.mark_loading_finished();
        self.active.remote_ui.focus_root_pending = true;
        cx.notify();
    }

    // -- fs event handling --------------------------------------------------

    /// Folds one [`crate::sftp::FsEvent`] into the browser UI state.
    pub(crate) fn handle_fs_event(
        &mut self,
        event: crate::sftp::FsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::sftp::FsEvent;
        if self.active.ui.reconnect.is_some() {
            return;
        }
        match event {
            FsEvent::Listed {
                request_id,
                path,
                entries,
            } => {
                if is_pending_probe_listing(&self.active.remote, request_id, &path) {
                    cancel_slot_search(&mut self.active);
                }
                match self.active.remote.on_listed(request_id, &path, entries) {
                    ListOutcome::Ignored => {}
                    ListOutcome::Listed { probe } => {
                        self.active.remote_ui.mark_loading_finished();
                        self.active.restore_fallback_home = None;
                        self.schedule_tabs_save(cx);
                        if probe {
                            self.active.remote_ui.path_editing = false;
                            self.active.remote_ui.path_error = None;
                            self.active.remote_ui.scroll = UniformListScrollHandle::new();
                            self.clear_filter_input(window, cx);
                            self.focus_root(window, cx);
                        } else if !self.active.remote.has_filter() {
                            self.clear_filter_input(window, cx);
                        }
                        if let Some(index) = self.active.remote.reveal_index.take() {
                            self.active
                                .remote_ui
                                .scroll
                                .scroll_to_item(index, ScrollStrategy::Center);
                        }
                        cx.notify();
                    }
                    ListOutcome::ProbeFailed(error) | ListOutcome::Failed(error) => {
                        self.active.remote_ui.mark_loading_finished();
                        if self.active.remote_ui.path_editing {
                            self.active.remote_ui.path_error = Some(error.user_message());
                            self.toasts.push(
                                ToastKind::Error,
                                error.user_message(),
                                Instant::now(),
                            );
                        }
                        cx.notify();
                    }
                }
            }
            FsEvent::ListFailed {
                request_id,
                path,
                error,
            } => match self.active.remote.on_list_failed(request_id, &path, error) {
                ListOutcome::Ignored => {}
                ListOutcome::ProbeFailed(error) => {
                    self.active.remote_ui.mark_loading_finished();
                    self.active.remote_ui.path_error = Some(error.user_message());
                    self.toasts
                        .push(ToastKind::Error, error.user_message(), Instant::now());
                    cx.notify();
                }
                ListOutcome::Listed { .. } => {}
                ListOutcome::Failed(_) => {
                    self.active.remote_ui.mark_loading_finished();
                    self.active.remote_ui.close_inline_input();
                    self.active.remote.inline_edit = None;
                    if let Some(home) = self.active.restore_fallback_home.take() {
                        self.clear_filter_input(window, cx);
                        let (id, path) = self.active.remote.reset_to_home(&home);
                        self.active.remote_ui.mark_loading_started();
                        self.send_list_dir(id, path, cx);
                    }
                    self.schedule_tabs_save(cx);
                    cx.notify();
                }
            },
            FsEvent::FolderCreated {
                request_id,
                parent,
                path,
                name,
            } => {
                if self.active.remote.pending_new_folder == Some(request_id) {
                    self.active.remote.pending_new_folder = None;
                }
                if parent == self.active.remote.path {
                    self.active.remote.add_created_folder(&path, &name);
                    // Bring the freshly created row into view (bottom-aligned)
                    // so it is visible even when the list was scrolled up.
                    if let Some(index) = self.active.remote.visible_index_of(&path) {
                        self.active
                            .remote_ui
                            .scroll
                            .scroll_to_item(index, ScrollStrategy::Bottom);
                    }
                    self.start_inline_edit(
                        InlineEditKind::NewFolder,
                        &parent,
                        &path,
                        &name,
                        window,
                        cx,
                    );
                }
                cx.notify();
            }
            FsEvent::FolderCreateFailed {
                request_id,
                parent: _,
                requested_name: _,
                error,
            } => {
                if self.active.remote.pending_new_folder == Some(request_id) {
                    self.active.remote.pending_new_folder = None;
                }
                self.toasts.push(
                    ToastKind::Error,
                    format!("新建文件夹失败：{}", error.user_message()),
                    Instant::now(),
                );
                cx.notify();
            }
            FsEvent::FileCreated {
                request_id,
                parent,
                path,
                name,
            } => {
                if self.active.remote.pending_new_file == Some(request_id) {
                    self.active.remote.pending_new_file = None;
                }
                if parent == self.active.remote.path {
                    self.active.remote.add_created_file(&path, &name);
                    // Bring the freshly created row into view (bottom-aligned)
                    // so it is visible even when the list was scrolled up.
                    if let Some(index) = self.active.remote.visible_index_of(&path) {
                        self.active
                            .remote_ui
                            .scroll
                            .scroll_to_item(index, ScrollStrategy::Bottom);
                    }
                    self.start_inline_edit(
                        InlineEditKind::NewFile,
                        &parent,
                        &path,
                        &name,
                        window,
                        cx,
                    );
                }
                cx.notify();
            }
            FsEvent::FileCreateFailed {
                request_id,
                parent: _,
                requested_name: _,
                error,
            } => {
                if self.active.remote.pending_new_file == Some(request_id) {
                    self.active.remote.pending_new_file = None;
                }
                self.toasts.push(
                    ToastKind::Error,
                    format!("新建文件失败：{}", error.user_message()),
                    Instant::now(),
                );
                cx.notify();
            }
            FsEvent::Renamed {
                request_id,
                from,
                to,
            } => {
                let matches_edit = self
                    .active
                    .remote
                    .inline_edit
                    .as_ref()
                    .is_some_and(|edit| edit.request_id == Some(request_id))
                    || self
                        .active
                        .remote
                        .inline_edit
                        .as_ref()
                        .is_some_and(|edit| edit.original_path == from);
                self.active.remote.apply_renamed(&from, &to);
                if matches_edit {
                    self.active.remote_ui.close_inline_input();
                    self.active.remote.inline_edit = None;
                    self.focus_root(window, cx);
                }
                cx.notify();
            }
            FsEvent::RenameFailed {
                request_id,
                from: _,
                to: _,
                error,
            } => {
                let matches_edit = self
                    .active
                    .remote
                    .inline_edit
                    .as_ref()
                    .is_some_and(|edit| edit.request_id == Some(request_id));
                if matches_edit {
                    if let Some(edit) = self.active.remote.inline_edit.as_mut() {
                        edit.pending = false;
                        edit.error = Some(error.user_message());
                    }
                    self.active.remote_ui.inline_focus_pending = true;
                } else {
                    self.toasts.push(
                        ToastKind::Error,
                        format!("重命名失败：{}", error.user_message()),
                        Instant::now(),
                    );
                }
                cx.notify();
            }
            FsEvent::DeleteItem {
                request_id,
                path,
                result,
            } => {
                if self.active.remote.pending_delete != Some(request_id) {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.active.remote.deleted_count += 1;
                        self.active.remote.remove_entry(&path);
                        self.active.search.remove_path(&path);
                    }
                    Err(error) => {
                        self.active.remote.deleting.remove(&path);
                        let name = file_name_remote(&path);
                        let name = if name.is_empty() { path } else { name };
                        self.active
                            .remote
                            .delete_failures
                            .push((name, error.user_message()));
                    }
                }
                cx.notify();
            }
            FsEvent::DeleteFinished { request_id } => {
                if self.active.remote.pending_delete.take() != Some(request_id) {
                    return;
                }
                self.active.remote.deleting.clear();
                self.active.remote.delete_paths.clear();
                let failures = std::mem::take(&mut self.active.remote.delete_failures);
                let deleted = std::mem::take(&mut self.active.remote.deleted_count);
                if failures.is_empty() {
                    if deleted > 0 {
                        self.toasts.push(
                            ToastKind::Success,
                            format!("已删除 {deleted} 项"),
                            Instant::now(),
                        );
                    }
                } else {
                    let details: Vec<String> = failures
                        .iter()
                        .map(|(name, reason)| format!("{name}：{reason}"))
                        .collect();
                    let message = if deleted > 0 {
                        format!(
                            "已删除 {deleted} 项，{} 项失败：{}",
                            failures.len(),
                            details.join("；")
                        )
                    } else {
                        format!("删除失败（{} 项）：{}", failures.len(), details.join("；"))
                    };
                    self.toasts.push(ToastKind::Error, message, Instant::now());
                }
                cx.notify();
            }
            FsEvent::SearchSnapshot {
                request_id,
                hits,
                matched,
                scanned,
                truncated,
            } => {
                let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                if accept_search_snapshot_in_view(
                    search, remote, request_id, hits, matched, scanned, truncated,
                ) {
                    cx.notify();
                }
            }
            FsEvent::SearchFinished {
                request_id,
                matched,
                scanned,
                truncated,
            } => {
                let in_view =
                    search_event_in_view(&self.active.search, &self.active.remote, request_id);
                if in_view
                    && self
                        .active
                        .search
                        .accept_finished(request_id, matched, scanned, truncated)
                {
                    cx.notify();
                }
            }
            FsEvent::SearchFailed {
                request_id,
                root,
                error,
            } => {
                let in_view =
                    search_event_in_view(&self.active.search, &self.active.remote, request_id);
                if in_view && self.active.search.accept_failed(request_id, &root, error) {
                    cx.notify();
                }
            }
        }
    }

    // -- navigation actions -------------------------------------------------

    fn send_list_dir(&mut self, request_id: u64, path: String, cx: &mut Context<Self>) {
        if !self.active.fs.send(FsCommand::ListDir { request_id, path }) {
            self.active.remote.pending_list = None;
            self.active.remote.loading = false;
            self.active.remote.loaded_once = true;
            self.active.remote.load_error = Some(FsError::new(FsErrorKind::NotConnected));
            self.active.remote_ui.mark_loading_finished();
            self.toasts.push(
                ToastKind::Error,
                "文件服务不可用".to_string(),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(crate) fn request_refresh(&mut self, cx: &mut Context<Self>) {
        if self.active.search.scope == SearchScope::Recursive
            && !self.active.remote.filter.trim().is_empty()
        {
            self.active.search_debounce_task = None;
            let query = self.active.remote.filter.clone();
            start_slot_search(&mut self.active, &query);
        }
        let (id, path) = self.active.remote.refresh_request();
        self.active.remote_ui.mark_loading_started();
        self.send_list_dir(id, path, cx);
    }

    /// Navigates to a normalized or user-supplied absolute path.
    pub(crate) fn remote_navigate_to(
        &mut self,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            self.active.reconnect_target = Some(crate::sftp::normalize_remote(target));
            cx.notify();
            return;
        }
        if self.inline_edit_pending() {
            return;
        }
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote_ui.path_editing = false;
        self.active.remote_ui.path_error = None;
        let old_path = self.active.remote.path.clone();
        cancel_slot_search(&mut self.active);
        let (id, path) = self.active.remote.navigate_request(target);
        if path != old_path {
            self.active.remote_ui.scroll = UniformListScrollHandle::new();
        }
        self.active.remote_ui.mark_loading_started();
        self.clear_filter_input(window, cx);
        self.focus_root(window, cx);
        self.send_list_dir(id, path, cx);
    }

    pub(crate) fn remote_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        if !self.active.remote.can_back() {
            return;
        }
        cancel_slot_search(&mut self.active);
        if let Some((id, path)) = self.active.remote.back_request() {
            self.active.remote_ui.close_inline_input();
            self.active.remote.inline_edit = None;
            self.active.remote_ui.scroll = UniformListScrollHandle::new();
            self.active.remote_ui.mark_loading_started();
            self.clear_filter_input(window, cx);
            self.focus_root(window, cx);
            self.send_list_dir(id, path, cx);
        }
    }

    pub(crate) fn remote_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        if !self.active.remote.can_forward() {
            return;
        }
        cancel_slot_search(&mut self.active);
        if let Some((id, path)) = self.active.remote.forward_request() {
            self.active.remote_ui.close_inline_input();
            self.active.remote.inline_edit = None;
            self.active.remote_ui.scroll = UniformListScrollHandle::new();
            self.active.remote_ui.mark_loading_started();
            self.clear_filter_input(window, cx);
            self.focus_root(window, cx);
            self.send_list_dir(id, path, cx);
        }
    }

    pub(crate) fn remote_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        if !self.active.remote.can_up() {
            return;
        }
        cancel_slot_search(&mut self.active);
        if let Some((id, path)) = self.active.remote.up_request() {
            self.active.remote_ui.close_inline_input();
            self.active.remote.inline_edit = None;
            self.active.remote_ui.scroll = UniformListScrollHandle::new();
            self.active.remote_ui.mark_loading_started();
            self.clear_filter_input(window, cx);
            self.focus_root(window, cx);
            self.send_list_dir(id, path, cx);
        }
    }

    pub(crate) fn remote_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.focus_root(window, cx);
        self.request_refresh(cx);
    }

    fn clear_filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Background tabs' engine events must never steal the active tab's
        // focus; their focus flags are consumed when they become active.
        if self.background_poll {
            return;
        }
        window.focus(&self.root_focus, cx);
    }

    // -- path input ---------------------------------------------------------

    pub(crate) fn begin_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        if self.active.remote_ui.path_editing {
            return;
        }
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote_ui.path_editing = true;
        self.active.remote_ui.path_error = None;
        self.active.remote_ui.path_suggestions_dismissed = false;
        let current = self.active.remote.path.clone();
        self.active.remote_ui.path_input.update(cx, |state, cx| {
            state.set_value(current, window, cx);
            state.select_all(window, cx);
        });
        let handle = self.active.remote_ui.path_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(crate) fn cancel_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.path_editing || self.active.remote_ui.path_error.is_some() {
            self.active.remote_ui.path_editing = false;
            self.active.remote_ui.path_error = None;
            self.active.remote_ui.path_suggestions_dismissed = false;
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    /// Console-command completion currently offered under the path input
    /// (`None` when not editing, dismissed or nothing matches).
    fn current_path_suggestion(&self, cx: &Context<'_, Self>) -> Option<&'static str> {
        if !self.active.remote_ui.path_editing || self.active.remote_ui.path_suggestions_dismissed {
            return None;
        }
        let value = self
            .active
            .remote_ui
            .path_input
            .read(cx)
            .value()
            .to_string();
        console_suggestion(&value)
    }

    /// First Esc with the candidate bar visible only hides the bar; returns
    /// `true` when it did.
    fn dismiss_path_suggestions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.current_path_suggestion(cx).is_some() {
            self.active.remote_ui.path_suggestions_dismissed = true;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Tab or click on a candidate: complete the path input with `command`
    /// and keep editing (Enter then runs it).
    pub(crate) fn accept_path_suggestion(
        &mut self,
        command: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active.remote_ui.path_suggestions_dismissed = false;
        self.active.remote_ui.path_input.update(cx, |state, cx| {
            state.set_value(command, window, cx);
        });
        let handle = self.active.remote_ui.path_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(crate) fn on_path_input_event(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.active.remote_ui.path_suggestions_dismissed = false;
                self.active.remote_ui.path_error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.submit_path_input(window, cx),
            // Losing focus cancels the edit and restores the current path's
            // breadcrumbs instead of leaving the edited text on screen.
            InputEvent::Blur => {
                if self.active.remote_ui.path_editing {
                    self.active.remote_ui.path_editing = false;
                    self.active.remote_ui.path_error = None;
                    self.active.remote_ui.path_suggestions_dismissed = false;
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        }
    }

    fn submit_path_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self
            .active
            .remote_ui
            .path_input
            .read(cx)
            .value()
            .to_string();
        // Enter accepts the highlighted completion candidate (e.g. `cm` runs
        // `cmd`); a dismissed candidate bar leaves the raw input in charge.
        let candidate = if self.active.remote_ui.path_suggestions_dismissed {
            None
        } else {
            console_suggestion(&input)
        };
        if let Some(command) = candidate {
            self.active.remote_ui.path_input.update(cx, |state, cx| {
                state.set_value(command, window, cx);
            });
            self.open_remote_console(window, cx);
            return;
        }
        if console_keyword(&input) {
            self.open_remote_console(window, cx);
            return;
        }
        let target = match expand_path_input(&input, &self.active.remote.home_dir) {
            Ok(path) => path,
            Err(error) => {
                let message = error.user_message().to_string();
                self.active.remote_ui.path_error = Some(message.clone());
                self.toasts.push(ToastKind::Error, message, Instant::now());
                cx.notify();
                return;
            }
        };
        if target == self.active.remote.path {
            self.active.remote_ui.path_editing = false;
            self.active.remote_ui.path_error = None;
            self.focus_root(window, cx);
            cx.notify();
            return;
        }
        self.active.remote_ui.path_error = None;
        let (request_id, path) = self.active.remote.probe_request(&target);
        if !self.active.fs.send(FsCommand::ListDir { request_id, path }) {
            self.active.remote.pending_list = None;
            let message = "文件服务不可用".to_string();
            self.active.remote_ui.path_error = Some(message.clone());
            self.toasts.push(ToastKind::Error, message, Instant::now());
        }
        cx.notify();
    }

    /// `cmd` / `powershell` typed in the path bar: open a system console
    /// window running a login shell in the current remote directory on this
    /// tab's existing SSH connection.
    fn open_remote_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let connected = self.active.ui.reconnect.is_none()
            && self.active.ui.state == ConnectionState::Connected
            && matches!(self.active.ui.screen, Screen::Remote(_));
        if !connected {
            let message = "当前标签未连接，无法打开远程终端".to_string();
            self.active.remote_ui.path_error = Some(message.clone());
            self.toasts.push(ToastKind::Error, message, Instant::now());
            cx.notify();
            return;
        }
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let path = normalize_remote(&self.active.remote.path);
        let title = sanitize_title(&format!("{} — {}", session.display_name, path));
        if !self.active.ssh.open_console(ConsoleRequest { title, path }) {
            let message = "终端服务不可用".to_string();
            self.active.remote_ui.path_error = Some(message.clone());
            self.toasts.push(ToastKind::Error, message, Instant::now());
            cx.notify();
            return;
        }
        self.active.remote_ui.path_editing = false;
        self.active.remote_ui.path_error = None;
        self.active.remote_ui.path_suggestions_dismissed = false;
        self.focus_root(window, cx);
        cx.notify();
    }

    // -- search / filter / hidden / sort / columns ---------------------------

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
    fn retry_recursive_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(crate) fn toggle_show_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote.inline_edit.is_some() {
            self.cancel_inline_edit(window, cx);
        }
        // `settings.json` is the single source of truth; apply the change to
        // every open tab so the toolbar checkbox and the settings dialog stay
        // in sync across tabs.
        let show = !self.settings.settings().show_hidden;
        self.active.remote.set_show_hidden(show);
        restart_slot_search(&mut self.active);
        for entry in &mut self.tabs {
            if let Some(slot) = entry.slot.as_mut() {
                slot.remote.set_show_hidden(show);
                restart_slot_search(slot);
            }
        }
        if let Err(error) = self.settings.update(|settings| settings.show_hidden = show) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(crate) fn toggle_sort(
        &mut self,
        column: SortColumn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recursive_search_active() {
            return;
        }
        if self.active.remote.inline_edit.is_some() {
            self.cancel_inline_edit(window, cx);
        }
        let sort = self.active.remote.toggle_sort(column);
        if let Err(error) = self.settings.update(|settings| settings.sort = sort) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    fn finish_column_resize(&mut self, cx: &mut Context<Self>) {
        let Some(origin) = self.active.remote_ui.column_resize.take() else {
            return;
        };
        let current = origin.column.width(&self.active.remote.column_widths);
        if (current - origin.stored_start_width).abs() > 0.01 {
            let widths = self.active.remote.column_widths;
            self.persist_column_widths(widths, cx);
        }
    }

    pub(crate) fn persist_column_widths(&mut self, widths: ColumnWidths, cx: &mut Context<Self>) {
        if let Err(error) = self
            .settings
            .update(|settings| settings.column_widths = widths)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Current list scrollbar geometry, or `None` when the list fits without
    /// scrolling (or has not been laid out yet).
    fn current_scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        let state = self.active.remote_ui.scroll.0.borrow();
        // `ItemSize::item` is the padded list viewport in GPUI's UniformList
        // (not an individual row); its `contents` is only refreshed during
        // prepaint, so derive the current content height from the active
        // density and row count to keep the first post-change frame accurate.
        let size = state.last_item_size?;
        let row_height = self.settings.settings().list_density.row_height();
        let content_height = row_height * slot_list_item_count(&self.active) as f32;
        scrollbar_geometry(
            f32::from(size.item.height),
            content_height,
            -f32::from(state.base_handle.offset().y),
        )
    }

    /// Re-anchors every open remote tab's visible list after the row density
    /// changed, including retained background tabs and recursive search views.
    pub(crate) fn remap_remote_scrolls_for_density(
        &mut self,
        old_row_height: f32,
        new_row_height: f32,
    ) {
        remap_slot_scroll_for_density(&mut self.active, old_row_height, new_row_height);
        let active_id = self.active.id;
        for entry in &mut self.tabs {
            if entry.id == active_id {
                continue;
            }
            if let Some(slot) = entry.slot.as_mut() {
                remap_slot_scroll_for_density(slot, old_row_height, new_row_height);
            }
        }
    }

    fn set_list_scroll_offset(&mut self, offset: f32, cx: &mut Context<Self>) {
        let state = self.active.remote_ui.scroll.0.borrow();
        state
            .base_handle
            .set_offset(point(px(0.), px(-offset.max(0.))));
        drop(state);
        cx.notify();
    }

    /// Clicks above / below the scrollbar thumb page the list by one viewport
    /// (minus one row of overlap, like Explorer).
    pub(crate) fn page_list_scroll(&mut self, direction: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.current_scrollbar_geometry() else {
            return;
        };
        let row_height = self.settings.settings().list_density.row_height();
        let page = page_scroll_step(metrics.viewport, row_height);
        let target = (metrics.offset + direction * page).clamp(0., metrics.max_scroll);
        if (target - metrics.offset).abs() > 0.01 {
            self.set_list_scroll_offset(target, cx);
        }
    }

    pub(crate) fn begin_scrollbar_drag(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.current_scrollbar_geometry() else {
            return;
        };
        self.active.remote_ui.scrollbar_drag = Some(ScrollbarDragOrigin {
            start_y: pointer_y,
            start_offset: metrics.offset,
            track_height: metrics.viewport,
            thumb_height: metrics.thumb_height,
            max_scroll: metrics.max_scroll,
        });
        cx.notify();
    }

    pub(crate) fn drag_scrollbar_to(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(origin) = self.active.remote_ui.scrollbar_drag else {
            return;
        };
        let travel = (origin.track_height - origin.thumb_height).max(1.0);
        let delta = pointer_y - origin.start_y;
        let target =
            (origin.start_offset + delta / travel * origin.max_scroll).clamp(0., origin.max_scroll);
        if self
            .current_scrollbar_geometry()
            .is_some_and(|metrics| (target - metrics.offset).abs() > 0.01)
        {
            self.set_list_scroll_offset(target, cx);
        }
    }

    pub(crate) fn finish_scrollbar_drag(&mut self, cx: &mut Context<Self>) {
        if self.active.remote_ui.scrollbar_drag.take().is_some() {
            cx.notify();
        }
    }

    // -- selection / row clicks ---------------------------------------------

    pub(crate) fn on_file_row_click(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            // Clicking another row while inline-editing ends the editor and
            // lets the click select/open the row as usual.
            self.cancel_inline_edit(window, cx);
        }
        self.focus_root(window, cx);
        let activation =
            self.active.remote.row_at(index).map(|entry| {
                row_activation(double_click, ctrl, shift, entry.enter_path().is_some())
            });
        match activation {
            Some(RowActivation::EnterDirectory) => {
                let target = self
                    .active
                    .remote
                    .row_at(index)
                    .and_then(|entry| entry.enter_path().map(str::to_string));
                if let Some(target) = target {
                    self.remote_navigate_to(&target, window, cx);
                }
                return;
            }
            Some(RowActivation::OpenDetails) => {
                self.open_row_details(index, window, cx);
                return;
            }
            _ => {}
        }
        self.active.remote.click_row(index, ctrl, shift);
        cx.notify();
    }

    /// Selects the clicked row and opens the details panel for it.
    fn open_row_details(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active.remote.select_only_index(index);
        self.set_remote_details_open(true, window, cx);
        cx.notify();
    }

    /// Opens the current selection with Enter: directories navigate, single
    /// files open details, and recursive-search hits keep the locate behavior.
    fn open_remote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recursive_search_active() {
            if let Some(hit) = self
                .active
                .search
                .selected_hits(&self.active.remote.selection)
                .into_iter()
                .next()
            {
                self.open_search_entry(&hit.entry, window, cx);
            }
            return;
        }
        let Some(entry) = self.active.remote.selected_single() else {
            return;
        };
        match row_activation(true, false, false, entry.enter_path().is_some()) {
            RowActivation::EnterDirectory => {
                if let Some(target) = entry.enter_path() {
                    let target = target.to_string();
                    self.remote_navigate_to(&target, window, cx);
                }
            }
            RowActivation::OpenDetails => {
                if let Some(index) = self.active.remote.visible_index_of(&entry.path) {
                    self.open_row_details(index, window, cx);
                } else {
                    self.set_remote_details_open(true, window, cx);
                }
            }
            RowActivation::Select => {}
        }
    }

    /// Moves the single selection through the visible rows (file list or
    /// recursive-search results) without wrapping, then scrolls it into view.
    fn move_remote_selection(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let target =
            if self.recursive_search_active() {
                let count = self.active.search.visible.len();
                let target = move_selection_target(
                    count,
                    |index| {
                        self.active.search.visible.get(index).is_some_and(|hit| {
                            self.active.remote.selection.contains(&hit.entry.path)
                        })
                    },
                    down,
                );
                if let Some(index) = target {
                    let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                    search.select_only(index, &mut remote.selection, &mut remote.anchor);
                }
                target
            } else {
                let count = self.active.remote.visible.len();
                let target =
                    move_selection_target(
                        count,
                        |index| {
                            self.active.remote.visible.get(index).is_some_and(|entry| {
                                self.active.remote.selection.contains(&entry.path)
                            })
                        },
                        down,
                    );
                if let Some(index) = target {
                    self.active.remote.select_only_index(index);
                }
                target
            };
        if let Some(index) = target {
            self.active
                .remote_ui
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn on_file_row_right_click(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        let is_selected = self
            .active
            .remote
            .row_at(index)
            .is_some_and(|entry| self.active.remote.selection.contains(&entry.path));
        if !is_selected {
            self.active.remote.select_only_index(index);
        }
        self.focus_root(window, cx);
        self.open_file_menu(index, x, y, window, cx);
    }

    /// Entries the file actions (download / copy path / delete) apply to:
    /// selected recursive-search hits while the search results view is shown,
    /// otherwise the selected current-directory rows.
    fn selected_action_entries(&self) -> Vec<FsEntry> {
        if self.recursive_search_active() {
            self.active
                .search
                .selected_hits(&self.active.remote.selection)
                .into_iter()
                .map(|hit| hit.entry)
                .collect()
        } else {
            self.active.remote.selected_entries()
        }
    }

    pub(crate) fn open_file_menu(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        let Some(path) = self
            .active
            .remote
            .row_at(index)
            .map(|entry| entry.path.clone())
        else {
            return;
        };
        self.open_file_menu_path(path, x, y, window, cx);
    }

    /// Opens the file-row context menu for an explicit absolute `path`.
    pub(crate) fn open_file_menu_path(
        &mut self,
        path: String,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        self.focus_root(window, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::FileRow { path },
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    // -- recursive search rows ----------------------------------------------

    /// Left click / double-click on a recursive-search result row.
    pub(crate) fn on_search_row_click(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        self.focus_root(window, cx);
        if double_click
            && !ctrl
            && !shift
            && let Some(hit) = self.active.search.visible.get(index).cloned()
        {
            self.open_search_entry(&hit.entry, window, cx);
            return;
        }
        let (search, remote) = (&mut self.active.search, &mut self.active.remote);
        search.click_row(
            index,
            ctrl,
            shift,
            &mut remote.selection,
            &mut remote.anchor,
        );
        cx.notify();
    }

    /// Right click on a recursive-search result row.
    pub(crate) fn on_search_row_right_click(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        let Some(path) = self
            .active
            .search
            .visible
            .get(index)
            .map(|hit| hit.entry.path.clone())
        else {
            return;
        };
        if !self.active.remote.selection.contains(&path) {
            let (search, remote) = (&mut self.active.search, &mut self.active.remote);
            search.select_only(index, &mut remote.selection, &mut remote.anchor);
        }
        self.open_file_menu_path(path, x, y, window, cx);
    }

    /// Opens a recursive-search hit: enters its containing directory (the
    /// location shown in the 位置 column) and selects/reveals the hit once
    /// the listing arrives, highlighting files and folders alike.
    fn open_search_entry(&mut self, entry: &FsEntry, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        let Some(parent) = parent_remote(&entry.path) else {
            return;
        };
        let select = entry.path.clone();
        cancel_slot_search(&mut self.active);
        self.remote_navigate_to(&parent, window, cx);
        self.active.remote.pending_select = Some(select);
    }

    pub(crate) fn open_blank_menu(
        &mut self,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        self.focus_root(window, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Blank,
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    /// Opens the breadcrumb overflow dropdown below the path bar.
    pub(crate) fn open_breadcrumb_overflow_menu(
        &mut self,
        items: Vec<Breadcrumb>,
        x: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() || items.is_empty() {
            return;
        }
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::BreadcrumbOverflow { items },
            x,
            y: px(0.),
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn clear_remote_selection(&mut self, cx: &mut Context<Self>) {
        if self.active.remote.selected_count() > 0 {
            self.active.remote.clear_selection();
            cx.notify();
        }
    }

    /// Opens or closes the active tab's details panel. Toggling details never
    /// discards an uncommitted inline edit and never steals focus from a text
    /// input that is currently being edited.
    pub(crate) fn set_remote_details_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            self.active.remote_ui.cancel_details_resize();
        }
        if !matches!(self.active.ui.screen, Screen::Remote(_))
            || !details_change_allowed(open, self.active.ui.reconnect.is_some())
        {
            return;
        }
        if self.active.remote_ui.details_open == open {
            return;
        }
        self.active.remote_ui.details_open = open;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.column_resize = None;
        let editing = self.active.remote.inline_edit.is_some()
            || self.active.remote_ui.path_editing
            || self.input_focused(window, cx);
        if !editing {
            window.focus(&self.root_focus, cx);
        }
        cx.notify();
    }

    // -- toolbar ------------------------------------------------------------

    pub(crate) fn on_remote_toolbar(
        &mut self,
        action: RemoteToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            // While a rename request is in flight, ignore other toolbar
            // actions. Clicking elsewhere on the toolbar ends an idle inline
            // editor (except Rename itself, which keeps the current edit).
            if edit.pending || matches!(action, RemoteToolbarAction::Rename) {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        match action {
            RemoteToolbarAction::UploadFile => self.pick_upload_files(window, cx),
            RemoteToolbarAction::UploadFolder => self.pick_upload_folder(window, cx),
            RemoteToolbarAction::Paste => self.paste_from_clipboard(None, window, cx),
            RemoteToolbarAction::Download => self.pick_download_dir(window, cx),
            RemoteToolbarAction::Rename => self.begin_rename_selected(window, cx),
            RemoteToolbarAction::Delete => self.request_delete_selected(window, cx),
        }
    }

    // -- native file dialogs ------------------------------------------------

    /// Runs a blocking rfd dialog on a background thread and polls its result
    /// on the UI thread (rfd must never be called synchronously in a GPUI
    /// callback). While the dialog is open the toolbar buttons are disabled.
    fn run_native_dialog<T, F, Done>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: F,
        done: Done,
    ) where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        Done: FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let origin = self.active_tab;
        let (tx, rx) = mpsc::channel::<T>();
        let spawned = std::thread::Builder::new()
            .name("rfm-rfd".into())
            .spawn(move || {
                let result = work();
                let _ = tx.send(result);
            });
        if let Err(error) = spawned {
            self.toasts.push(
                ToastKind::Error,
                format!("无法打开文件选择对话框：{error}"),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote_ui.file_dialog_pending = true;
        cx.notify();
        let view = cx.entity();
        let mut done = Some(done);
        cx.spawn_in(window, async move |_this, cx| {
            loop {
                match rx.try_recv() {
                    Ok(value) => {
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active_tab == origin {
                                    this.active.remote_ui.file_dialog_pending = false;
                                    if let Some(done) = done.take() {
                                        done(this, value, window, cx);
                                    }
                                } else {
                                    for entry in &mut this.tabs {
                                        if entry.id == origin
                                            && let Some(slot) = entry.slot.as_mut()
                                        {
                                            slot.remote_ui.file_dialog_pending = false;
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = cx.update(|_window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active_tab == origin {
                                    this.active.remote_ui.file_dialog_pending = false;
                                } else {
                                    for entry in &mut this.tabs {
                                        if entry.id == origin
                                            && let Some(slot) = entry.slot.as_mut()
                                        {
                                            slot.remote_ui.file_dialog_pending = false;
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn pick_upload_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let remote_dir = match &self.active.ui.screen {
            Screen::Remote(_) => self.active.remote.path.clone(),
            Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => return,
        };
        let dialog = rfd::FileDialog::new()
            .set_title("选择要上传的文件")
            .set_parent(&*window);
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_files(),
            move |this, picked, window, cx| {
                if let Some(paths) = picked
                    && !paths.is_empty()
                    && matches!(this.active.ui.screen, Screen::Remote(_))
                {
                    this.active
                        .transfer
                        .enqueue_uploads(paths, remote_dir.clone());
                    this.open_drawer(DrawerPage::Transfer, window, cx);
                }
            },
        );
    }

    fn pick_upload_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let remote_dir = match &self.active.ui.screen {
            Screen::Remote(_) => self.active.remote.path.clone(),
            Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => return,
        };
        let dialog = rfd::FileDialog::new()
            .set_title("选择要上传的文件夹")
            .set_parent(&*window);
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_folder(),
            move |this, picked, window, cx| {
                if let Some(path) = picked
                    && matches!(this.active.ui.screen, Screen::Remote(_))
                {
                    this.active
                        .transfer
                        .enqueue_uploads(vec![path], remote_dir.clone());
                    this.open_drawer(DrawerPage::Transfer, window, cx);
                }
            },
        );
    }

    pub(crate) fn pick_download_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending || self.active.remote.selected_count() == 0 {
            return;
        }
        let paths: Vec<String> = self
            .selected_action_entries()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title("选择下载目录")
            .set_parent(&*window);
        if let Some(last) = self.settings.settings().last_download_dir.as_ref() {
            let path = PathBuf::from(last);
            if path.is_dir() {
                dialog = dialog.set_directory(path);
            }
        }
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_folder(),
            move |this, picked, window, cx| {
                if let Some(dir) = picked {
                    let dir_text = dir.display().to_string();
                    if let Err(error) = this
                        .settings
                        .update(|settings| settings.last_download_dir = Some(dir_text.clone()))
                    {
                        this.toasts.push(
                            ToastKind::Warning,
                            format!("无法保存设置：{}", error.user_message()),
                            Instant::now(),
                        );
                    }
                    if matches!(this.active.ui.screen, Screen::Remote(_)) {
                        this.active.transfer.enqueue_downloads(paths.clone(), dir);
                        this.open_drawer(DrawerPage::Transfer, window, cx);
                    }
                }
            },
        );
    }

    pub(crate) fn copy_remote_path(&mut self, fallback_path: Option<&str>, cx: &mut Context<Self>) {
        let mut paths: Vec<String> = self
            .selected_action_entries()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if paths.is_empty()
            && let Some(path) = fallback_path
        {
            paths.push(path.to_string());
        }
        if paths.is_empty() {
            return;
        }
        let text = paths.join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toasts.push(
            ToastKind::Success,
            "已复制远程路径".to_string(),
            Instant::now(),
        );
        cx.notify();
    }

    // -- keyboard -----------------------------------------------------------

    /// Esc handling when the remote view is active: closes the path input,
    /// inline editor, leaves the filter box, closes the details panel, then
    /// clears the selection.
    pub(crate) fn remote_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(self.active.ui.screen, Screen::Remote(_)) {
            return false;
        }
        let action = remote_escape_action(
            self.active.remote_ui.path_editing,
            self.active.remote.inline_edit.is_some(),
            self.filter_focused(window, cx),
            !self.active.remote.filter.trim().is_empty(),
            self.active.remote_ui.details_open,
            self.active.remote.selected_count() > 0,
        );
        match action {
            RemoteEscapeAction::CancelPathEdit => {
                self.cancel_path_edit(window, cx);
                true
            }
            RemoteEscapeAction::CancelInlineEdit => {
                self.cancel_inline_edit(window, cx);
                true
            }
            RemoteEscapeAction::ClearFilter => {
                // First Esc clears the query (and cancels a recursive scan)
                // while keeping the search box focused.
                cancel_slot_search(&mut self.active);
                self.active
                    .remote_ui
                    .filter_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                let value = self
                    .active
                    .remote_ui
                    .filter_input
                    .read(cx)
                    .value()
                    .to_string();
                if self.active.remote.filter != value {
                    self.active.remote.set_filter(&value);
                }
                cx.notify();
                true
            }
            RemoteEscapeAction::LeaveFilter => {
                self.focus_root(window, cx);
                true
            }
            RemoteEscapeAction::CloseDetails => {
                self.set_remote_details_open(false, window, cx);
                true
            }
            RemoteEscapeAction::ClearSelection => {
                self.active.remote.clear_selection();
                cx.notify();
                true
            }
            RemoteEscapeAction::None => false,
        }
    }

    fn input_focused(&self, window: &Window, cx: &App) -> bool {
        let is_focused =
            |input: &Entity<InputState>| input.read(cx).focus_handle(cx).is_focused(window);
        if self.active.remote_ui.path_editing {
            return true;
        }
        if let Some(input) = self.active.remote_ui.inline_input.as_ref()
            && is_focused(input)
        {
            return true;
        }
        is_focused(&self.active.remote_ui.filter_input)
            || is_focused(&self.active.remote_ui.path_input)
    }

    fn filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.active
            .remote_ui
            .filter_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }

    fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_edit_pending() {
            return;
        }
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote_ui.path_editing = false;
        let handle = self.active.remote_ui.filter_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.active
            .remote_ui
            .filter_input
            .update(cx, |state, cx| state.select_all(window, cx));
        cx.notify();
    }

    /// Remote-view shortcuts (root key handler). Returns `true` when handled.
    pub(crate) fn on_remote_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.active.ui.screen, Screen::Remote(_)) {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.shift && !m.platform;
        let ctrl = m.control && !m.alt && !m.shift && !m.platform;
        let alt = m.alt && !m.control && !m.shift && !m.platform;
        let ctrl_shift = m.control && m.shift && !m.alt && !m.platform;
        let editing = self.active.remote_ui.path_editing
            || self.active.remote.inline_edit.is_some()
            || self.active.remote_ui.inline_input.is_some()
            || self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some();
        let input_focused = self.input_focused(window, cx);
        let overlay = RemoteShortcutOverlays {
            menu: self.active.menu.is_some(),
            dialog: self.active.dialog.is_some(),
            host_key: self.active.ui.host_key.is_some(),
            pending_close_confirm: self.pending_close_confirm.is_some(),
            delete_confirm: self.active.delete_confirm.is_some(),
            remote_delete: self.active.remote_delete.is_some(),
            paste_confirm: self.active.paste_confirm.is_some(),
            log_filter_menu: self.log_console.filter_menu_open,
            font_picker: self.font_picker.is_some(),
            file_dialog_pending: self.active.remote_ui.file_dialog_pending,
        }
        .is_blocking();
        let conflict = self.active.transfer_snapshot.pending_conflict.is_some();
        let ctrl_j = ctrl && key.eq_ignore_ascii_case("j");
        if ctrl_j && ctrl_j_blocked_by_editor_or_overlay(editing, input_focused, overlay, conflict)
        {
            return false;
        }
        if overlay || conflict {
            return false;
        }

        if self.active.ui.reconnect.is_some() {
            if ctrl_j {
                self.toggle_drawer_page(DrawerPage::Transfer, window, cx);
                return true;
            }
            // Block file/navigation shortcuts while the snapshot is disabled.
            return true;
        }

        // Protect an uncommitted inline edit: the row input owns its keys.
        if self.active.remote.inline_edit.is_some() {
            return false;
        }
        if (ctrl && key == "l") || (alt && key == "d") {
            self.begin_path_edit(window, cx);
            return true;
        }
        if ctrl && key == "f" {
            self.focus_filter(window, cx);
            return true;
        }
        if ctrl_j {
            self.toggle_drawer_page(DrawerPage::Transfer, window, cx);
            return true;
        }
        if self.active.remote_ui.path_editing {
            return false;
        }
        if input_focused {
            return false;
        }

        match key {
            "down" if plain => {
                self.move_remote_selection(true, window, cx);
                true
            }
            "up" if plain => {
                self.move_remote_selection(false, window, cx);
                true
            }
            "f5" if plain => {
                self.remote_refresh(window, cx);
                true
            }
            "f2" if plain => {
                self.begin_rename_selected(window, cx);
                true
            }
            "delete" if plain => {
                self.request_delete_selected(window, cx);
                true
            }
            "enter" if plain => {
                self.open_remote_selection(window, cx);
                true
            }
            "backspace" if plain => {
                self.remote_back(window, cx);
                true
            }
            "left" if alt => {
                self.remote_back(window, cx);
                true
            }
            "right" if alt => {
                self.remote_forward(window, cx);
                true
            }
            "up" if alt => {
                self.remote_up(window, cx);
                true
            }
            "a" if ctrl => {
                if self.recursive_search_active() {
                    let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                    search.select_all(&mut remote.selection, &mut remote.anchor);
                } else {
                    self.active.remote.select_all_visible();
                }
                cx.notify();
                true
            }
            "n" if ctrl_shift => {
                self.start_new_folder(window, cx);
                true
            }
            "c" if ctrl_shift => {
                self.copy_remote_path(None, cx);
                true
            }
            "u" if ctrl_shift => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFolder, window, cx);
                true
            }
            "u" if ctrl => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx);
                true
            }
            "d" if ctrl => {
                self.on_remote_toolbar(RemoteToolbarAction::Download, window, cx);
                true
            }
            "v" if ctrl => {
                self.paste_from_clipboard(None, window, cx);
                true
            }
            _ => false,
        }
    }

    // -- file operations ----------------------------------------------------

    pub(crate) fn start_new_folder(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.recursive_search_active()
            || self.active.remote.pending_new_folder.is_some()
            || self.active.remote.inline_edit.is_some()
        {
            return;
        }
        let request_id = self.active.remote.next_id();
        if !self.active.fs.send(FsCommand::CreateFolder {
            request_id,
            parent: self.active.remote.path.clone(),
            name: "新建文件夹".to_string(),
        }) {
            self.toasts.push(
                ToastKind::Error,
                "新建文件夹失败：文件服务不可用".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote.pending_new_folder = Some(request_id);
        cx.notify();
    }

    /// Creates an empty file named `新建文件` (auto-numbered on clashes) in
    /// the current directory, then starts inline naming on the new row.
    pub(crate) fn start_new_file(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.recursive_search_active()
            || self.active.remote.pending_new_file.is_some()
            || self.active.remote.pending_new_folder.is_some()
            || self.active.remote.inline_edit.is_some()
        {
            return;
        }
        let request_id = self.active.remote.next_id();
        if !self.active.fs.send(FsCommand::CreateFile {
            request_id,
            parent: self.active.remote.path.clone(),
            name: "新建文件".to_string(),
        }) {
            self.toasts.push(
                ToastKind::Error,
                "新建文件失败：文件服务不可用".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote.pending_new_file = Some(request_id);
        cx.notify();
    }

    /// Opens or closes the toolbar `新建 ▾` dropdown.
    pub(crate) fn toggle_new_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.recursive_search_active() {
            return;
        }
        if self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarNew)
        {
            self.active.menu = None;
            cx.notify();
            return;
        }
        if self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some()
        {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::ToolbarNew,
            x: px(0.),
            y: px(0.),
            highlight: 0,
        });
        cx.notify();
    }

    /// Arrow/Enter navigation for the `新建 ▾` dropdown. Returns `true` when
    /// the key was consumed (the root handler then stops propagation).
    pub(crate) fn handle_new_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarNew)
        {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.shift || modifiers.platform {
            return false;
        }
        let can_create = self.active.remote.pending_new_folder.is_none()
            && self.active.remote.pending_new_file.is_none();
        match event.keystroke.key.as_str() {
            "down" | "up" => {
                if can_create && let Some(menu) = self.active.menu.as_mut() {
                    // Two items: both arrow keys toggle the highlight.
                    menu.highlight = (menu.highlight + 1) % 2;
                    cx.notify();
                }
                true
            }
            "enter" => {
                if can_create {
                    let highlight = self
                        .active
                        .menu
                        .as_ref()
                        .map(|menu| menu.highlight)
                        .unwrap_or(0);
                    let action = if highlight == 0 {
                        MenuAction::NewFolder
                    } else {
                        MenuAction::NewFile
                    };
                    self.on_menu_action(action, window, cx);
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn begin_rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recursive_search_active() || self.active.remote.inline_edit.is_some() {
            return;
        }
        let Some(entry) = self.active.remote.selected_single() else {
            return;
        };
        let parent = self.active.remote.path.clone();
        self.start_inline_edit(
            InlineEditKind::Rename,
            &parent,
            &entry.path,
            &entry.name,
            window,
            cx,
        );
    }

    pub(crate) fn start_inline_edit(
        &mut self,
        kind: InlineEditKind,
        parent: &str,
        path: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inline_edit_pending() {
            return;
        }
        self.active.remote_ui.close_inline_input();
        let value: SharedString = name.to_string().into();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let tab_id = self.active.id;
        let subscription = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            if this.active.id == tab_id {
                this.on_inline_input_event(event, window, cx)
            }
        });
        self.active.remote_ui.inline_input = Some(input);
        self.active.remote_ui.inline_subscription = Some(subscription);
        self.active.remote_ui.inline_focus_pending = true;
        self.active.remote.inline_edit = Some(InlineEdit {
            kind,
            parent: parent.to_string(),
            original_path: path.to_string(),
            original_name: name.to_string(),
            request_id: None,
            pending: false,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn on_inline_input_event(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                if let Some(edit) = self.active.remote.inline_edit.as_mut()
                    && edit.error.is_some()
                {
                    edit.error = None;
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => self.confirm_inline_edit(window, cx),
            InputEvent::Focus => {}
            // Losing focus (clicking a row, another input, the toolbar, …)
            // cancels the inline edit instead of leaving it stuck on screen.
            // A pending rename is allowed to finish first.
            InputEvent::Blur => self.dismiss_inline_edit(cx),
        }
    }

    pub(crate) fn confirm_inline_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.active.remote.inline_edit.as_ref() else {
            return;
        };
        if edit.pending {
            return;
        }
        let Some(input) = self.active.remote_ui.inline_input.as_ref() else {
            self.cancel_inline_edit(_window, cx);
            return;
        };
        let name = input.read(cx).value().to_string();
        if name == edit.original_name {
            self.cancel_inline_edit(_window, cx);
            return;
        }
        if let Err(error) = validate_entry_name(&name) {
            if let Some(edit) = self.active.remote.inline_edit.as_mut() {
                edit.error = Some(error.user_message());
            }
            cx.notify();
            return;
        }
        let from = edit.original_path.clone();
        let to = join_remote(&edit.parent, &name);
        let request_id = self.active.remote.next_id();
        if !self.active.fs.send(FsCommand::Rename {
            request_id,
            from,
            to,
        }) {
            if let Some(edit) = self.active.remote.inline_edit.as_mut() {
                edit.error = Some("重命名失败：文件服务不可用".to_string());
            }
            cx.notify();
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_mut() {
            edit.request_id = Some(request_id);
            edit.pending = true;
            edit.error = None;
        }
        cx.notify();
    }

    pub(crate) fn cancel_inline_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_edit_pending() {
            return;
        }
        self.active.remote_ui.close_inline_input();
        if self.active.remote.inline_edit.take().is_some() {
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    fn inline_edit_pending(&self) -> bool {
        self.active
            .remote
            .inline_edit
            .as_ref()
            .is_some_and(|edit| edit.pending)
    }

    /// Closes an idle inline editor without moving focus (the focus already
    /// moved elsewhere, e.g. to a clicked input or the root). Pending rename
    /// requests keep the editor until the server answers.
    pub(crate) fn dismiss_inline_edit(&mut self, cx: &mut Context<Self>) {
        if self
            .active
            .remote
            .inline_edit
            .as_ref()
            .is_some_and(|edit| !edit.pending)
        {
            self.active.remote_ui.close_inline_input();
            self.active.remote.inline_edit = None;
            cx.notify();
        }
    }

    pub(crate) fn request_delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_delete.is_some() || self.active.remote.inline_edit.is_some() {
            return;
        }
        let entries = self.selected_action_entries();
        if entries.is_empty() {
            return;
        }
        self.focus_root(window, cx);
        self.active.remote_delete = Some(RemoteDeleteConfirm { entries });
        self.active.delete_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn cancel_remote_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_delete.take().is_some() {
            self.active.delete_focus_pending = false;
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn confirm_remote_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.active.remote_delete.take() else {
            return;
        };
        self.active.delete_focus_pending = false;
        self.focus_root(window, cx);
        let paths: Vec<String> = confirm
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        self.active.remote.deleting = paths.iter().cloned().collect();
        self.active.remote.delete_paths = paths.clone();
        self.active.remote.delete_failures.clear();
        self.active.remote.deleted_count = 0;
        let request_id = self.active.remote.next_id();
        if !self.active.fs.send(FsCommand::Delete { request_id, paths }) {
            self.active.remote.deleting.clear();
            self.active.remote.delete_paths.clear();
            self.toasts.push(
                ToastKind::Error,
                "删除失败：文件服务不可用".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote.pending_delete = Some(request_id);
        cx.notify();
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// Small drag payload for resizing a list header column.
#[derive(Clone)]
struct ColumnResizeDrag(Column);

impl Render for ColumnResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Drag payload for the list scrollbar thumb (state lives in `RemoteUi`).
#[derive(Clone)]
struct ScrollbarDrag;

impl Render for ScrollbarDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Computes scrollbar thumb geometry for a vertical list. Returns `None` when
/// the content fits in the viewport.
fn scrollbar_geometry(viewport: f32, content: f32, offset: f32) -> Option<ScrollbarGeometry> {
    if !viewport.is_finite() || !content.is_finite() || viewport <= 0.0 {
        return None;
    }
    if content <= viewport + 0.5 {
        return None;
    }
    let max_scroll = content - viewport;
    let offset = if offset.is_finite() {
        offset.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let thumb_height = (viewport * viewport / content).clamp(SCROLLBAR_MIN_THUMB, viewport);
    let travel = (viewport - thumb_height).max(0.0);
    let thumb_top = if max_scroll > 0.0 {
        travel * (offset / max_scroll)
    } else {
        0.0
    };
    Some(ScrollbarGeometry {
        viewport,
        max_scroll,
        offset,
        thumb_top,
        thumb_height,
    })
}

fn state_button(
    view: Entity<AppShell>,
    id: &'static str,
    icon: UiIcon,
    label: &'static str,
    primary: bool,
    action: impl Fn(&mut AppShell, &mut Window, &mut Context<AppShell>) + 'static,
) -> Stateful<Div> {
    let (bg, bg_hover, bg_active, fg, border, border_color) = if primary {
        (
            PRIMARY,
            PRIMARY_HOVER,
            PRIMARY_ACTIVE,
            WHITE,
            false,
            INPUT_BORDER,
        )
    } else {
        (WHITE, 0xF2F7FC, 0xE7F0F9, TEXT, true, INPUT_BORDER)
    };
    h_flex()
        .id(id)
        .h(px(32.))
        .px(px(16.))
        .gap(px(6.))
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(rgb(bg))
        .when(border, |el| el.border_1().border_color(rgb(border_color)))
        .text_color(rgb(fg))
        .occlude()
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(bg_hover)))
        .active(move |s| s.bg(rgb(bg_active)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(render_icon(icon, IconSlot::Inline).text_color(rgb(fg)))
        .child(
            div()
                .text_size(font_px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        )
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| action(this, window, cx));
        })
}

pub(crate) fn match_count(browser: &RemoteBrowser) -> String {
    format!(
        "找到 {} / 共 {} 项",
        browser.visible_len(),
        browser.visible_unfiltered_len()
    )
}

impl AppShell {
    /// Placeholder page for a restored remote tab that has not connected yet.
    pub(crate) fn render_pending_remote_page(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let Screen::RemotePending(pending) = &self.active.ui.screen else {
            return div().id("pending-remote-empty");
        };
        let name = pending.display_name.clone();
        let endpoint = pending.endpoint.clone();
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .id("pending-remote-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(rgb(BAR_BG))
            .items_center()
            .justify_center()
            .child(
                v_flex().w(px(420.)).child(
                    crate::ui::components::surface_card("pending-remote-card")
                        .p(px(28.))
                        .items_center()
                        .child(crate::ui::components::icon_tile(
                            UiIcon::Server,
                            56.,
                            IconSlot::Custom(28.),
                            16.,
                            PRIMARY_SOFT,
                            PRIMARY,
                        ))
                        .child(
                            div()
                                .mt(px(16.))
                                .text_size(font_px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .whitespace_nowrap()
                                .child(name),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .font_family(mono)
                                .text_size(font_px(12.5))
                                .text_color(rgb(TEXT_SECONDARY))
                                .whitespace_nowrap()
                                .child(endpoint),
                        )
                        .child(
                            div()
                                .mt(px(14.))
                                .text_size(font_px(13.))
                                .line_height(font_px(19.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(
                                    "这个远程标签已从上次会话恢复。连接后可继续上次打开的目录。",
                                ),
                        )
                        .child(
                            btn("pending-remote-connect", "连接", BtnKind::Primary, 34., 24.)
                                .mt(px(18.))
                                .on_click(move |_, window, cx| {
                                    view.update(cx, |this, cx| {
                                        this.connect_pending_remote_tab(window, cx);
                                    });
                                }),
                        ),
                ),
            )
    }

    /// Below the top bar: left navigation rail and white main workspace.
    pub(crate) fn render_remote_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.active.remote_ui.focus_root_pending {
            self.active.remote_ui.focus_root_pending = false;
            window.focus(&self.root_focus, cx);
        }
        if self.active.remote_ui.inline_focus_pending {
            self.active.remote_ui.inline_focus_pending = false;
            if let Some(input) = self.active.remote_ui.inline_input.clone() {
                let handle = input.read(cx).focus_handle(cx);
                window.on_next_frame(move |window, cx| {
                    window.focus(&handle, cx);
                    input.update(cx, |state, cx| state.select_all(window, cx));
                });
            }
        }
        if !matches!(self.active.ui.screen, Screen::Remote(_)) {
            return div();
        }
        let mono = cx.theme().mono_font_family.clone();
        let reconnecting = self.active.ui.reconnect.is_some();
        let sidebar = self.render_remote_sidebar(window, cx);

        let mut main = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(WHITE))
            .overflow_hidden();
        main = main.child(self.render_remote_top_bar(window, cx));
        if let Some(banner) = self.render_reconnect_banner(cx) {
            main = main.child(banner);
        }
        main = main.child(self.render_remote_toolbar(window, cx));
        if let Some(edit) = self.active.remote.inline_edit.as_ref()
            && let Some(error) = edit.error.as_ref()
        {
            main = main.child(
                h_flex()
                    .id("remote-inline-error")
                    .w_full()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(16.))
                    .gap(px(6.))
                    .items_center()
                    .bg(rgb(DANGER_BG))
                    .child(render_icon(UiIcon::Alert, IconSlot::Inline).text_color(rgb(DANGER)))
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(DANGER))
                            .whitespace_nowrap()
                            .truncate()
                            .child(error.clone()),
                    ),
            );
        }
        if let Some(error) = self.active.remote.inline_edit.as_ref().and_then(|e| {
            if e.pending {
                Some(match e.kind {
                    crate::ui::files::InlineEditKind::NewFolder => "正在重命名新建文件夹…",
                    crate::ui::files::InlineEditKind::NewFile => "正在重命名新建文件…",
                    crate::ui::files::InlineEditKind::Rename => "正在重命名…",
                })
            } else {
                None
            }
        }) {
            main = main.child(
                div()
                    .px(px(16.))
                    .py(px(3.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(error),
            );
        }
        let header = if self.recursive_search_active() {
            self.render_search_file_header(window)
        } else {
            self.render_file_header(window, cx)
        };
        let details_open = self.active.remote_ui.details_open;
        let table = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(header)
            .child(self.render_list_area(&mono, window, cx));
        let mut content = h_flex().relative().flex_1().min_h_0().w_full().child(table);
        if details_open {
            content = content.child(self.render_remote_details(window, cx));
        }
        if reconnecting {
            content = content.child(
                div()
                    .id("remote-reconnect-mask")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgba(0xFFFFFFB3))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_mouse_down(MouseButton::Right, |_, window, _| window.prevent_default()),
            );
        }
        main = main.child(content);

        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .child(sidebar)
            .child(main)
    }

    /// Amber banner shown above the remote toolbar during automatic
    /// reconnect. `立即重试` skips the backoff wait; `断开` confirms when
    /// unfinished transfers exist.
    fn render_reconnect_banner(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let snapshot = self.active.ui.reconnect.as_ref()?;
        let message = reconnect_banner_message(snapshot, Instant::now());
        let attempting = matches!(snapshot.phase, crate::ssh::ReconnectPhase::Attempting);
        let view = cx.entity();
        let retry_view = view.clone();
        let disconnect_view = view.clone();

        let retry_color = if attempting { TEXT_DISABLED } else { TEXT };
        let retry = h_flex()
            .id("reconnect-retry")
            .h(px(28.))
            .px(px(12.))
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(INPUT_BORDER))
            .bg(rgb(WHITE))
            .when(!attempting, |el| {
                el.occlude()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xEDF4FC)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| {
                        retry_view.update(cx, |this, cx| {
                            if this.active.ui.reconnect.as_ref().is_some_and(|s| {
                                matches!(s.phase, crate::ssh::ReconnectPhase::Waiting { .. })
                            }) {
                                let _ = this.active.ssh.retry_now();
                            }
                            cx.notify();
                        });
                    })
            })
            .child(
                div()
                    .text_size(font_px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(retry_color))
                    .whitespace_nowrap()
                    .child("立即重试"),
            );

        let disconnect = h_flex()
            .id("reconnect-disconnect")
            .h(px(28.))
            .px(px(12.))
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(INPUT_BORDER))
            .bg(rgb(WHITE))
            .occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xEDF4FC)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _, cx| {
                disconnect_view.update(cx, |this, cx| this.disconnect(cx));
            })
            .child(
                div()
                    .text_size(font_px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child("断开"),
            );

        Some(
            h_flex()
                .id("reconnect-banner")
                .w_full()
                .h(px(40.))
                .flex_shrink_0()
                .px(px(16.))
                .gap(px(8.))
                .items_center()
                .bg(rgb(WARNING_BG))
                .border_b_1()
                .border_color(rgb(0xF1D08A))
                .child(spinner("spinner-reconnect-banner", 16., rgb(WARNING)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(font_px(13.))
                        .text_color(rgb(WARNING))
                        .whitespace_nowrap()
                        .truncate()
                        .child(message),
                )
                .child(retry)
                .child(disconnect),
        )
    }

    fn render_list_area(
        &mut self,
        mono: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity();
        let offset = crate::ui::state::local_offset_secs();
        let area = div()
            .id("remote-list-area")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.inline_edit_pending() {
                        return;
                    }
                    if this.active.remote.inline_edit.is_some() {
                        this.cancel_inline_edit(window, cx);
                    } else {
                        window.focus(&this.root_focus, cx);
                    }
                    this.clear_remote_selection(cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.inline_edit_pending() {
                        return;
                    }
                    if this.active.remote.inline_edit.is_some() {
                        this.cancel_inline_edit(window, cx);
                    } else {
                        window.focus(&this.root_focus, cx);
                    }
                    this.open_blank_menu(event.position.x, event.position.y, window, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ScrollbarDrag>, _window, cx| {
                    if this.active.remote_ui.scrollbar_drag.is_some() {
                        this.drag_scrollbar_to(f32::from(event.event.position.y), cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_scrollbar_drag(cx)),
            );

        if self.active.remote.loading && !self.active.remote.loaded_once {
            return area.child(v_flex().size_full().items_center().justify_center().when(
                self.active.remote_ui.loading_spinner_shown,
                |el| {
                    el.child(
                        h_flex()
                            .items_center()
                            .gap(px(8.))
                            .child(spinner("spinner-remote-loading", 18., rgb(PRIMARY)))
                            .child(
                                div()
                                    .text_size(font_px(13.))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child("正在加载…"),
                            ),
                    )
                },
            ));
        }

        if let Some(error) = self.active.remote.load_error.clone() {
            return area.child(self.render_list_error_state(&error, &view, cx));
        }

        if self.recursive_search_active() {
            return area.child(self.render_search_list_content(window, cx));
        }

        if self.active.remote.loaded_once && self.active.remote.visible.is_empty() {
            if self.active.remote.has_filter() {
                return area.child(self.render_filter_empty_state(&view, cx));
            }
            return area.child(self.render_empty_state(&view, cx));
        }

        let count = self.active.remote.visible_len();
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_column_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let row_height = self.settings.settings().list_density.row_height();
        let scroll = self.active.remote_ui.scroll.clone();
        let row_view = view.clone();
        let row_mono = mono.clone();
        let row_query: SharedString = self.active.remote.filter.trim().to_string().into();
        let list = uniform_list("remote-file-list", count, move |range, _window, cx| {
            let mut rows: Vec<AnyElement> = Vec::with_capacity(range.len());
            for index in range {
                let this = row_view.read(cx);
                let Some(entry) = this.active.remote.visible.get(index).cloned() else {
                    continue;
                };
                let selected = this.active.remote.selection.contains(&entry.path);
                let deleting = this.active.remote.deleting.contains(&entry.path);
                let editing = this
                    .active
                    .remote
                    .inline_edit
                    .as_ref()
                    .filter(|edit| edit.original_path == entry.path)
                    .and_then(|edit| {
                        let input = this.active.remote_ui.inline_input.clone()?;
                        Some(InlineRowEdit {
                            input,
                            pending: edit.pending,
                            error: edit.error.is_some(),
                        })
                    });
                let show_permission = this.settings.settings().show_permission_column;
                let permission_format = this.settings.settings().permission_format;
                let widths = fitted_column_widths(
                    this.active.remote.column_widths,
                    show_permission,
                    available_column_width,
                );
                rows.push(build_file_row(
                    row_view.clone(),
                    index,
                    entry,
                    selected,
                    deleting,
                    editing,
                    row_height,
                    widths,
                    show_permission,
                    permission_format,
                    row_mono.clone(),
                    offset,
                    row_query.clone(),
                    scrollbar_visible,
                ));
            }
            rows
        })
        .track_scroll(&scroll)
        .size_full();

        let content = div()
            .id("remote-list-content")
            .relative()
            .size_full()
            .when(
                self.active.remote.loading && self.active.remote.loaded_once,
                |el| el.opacity(0.55),
            )
            .child(list);
        let area = area.child(content);
        match self.render_remote_scrollbar(cx) {
            Some(bar) => area.child(bar),
            None => area,
        }
    }

    /// Renders the always-visible overlay scrollbar when the list overflows.
    fn render_remote_scrollbar(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let metrics = self.current_scrollbar_geometry()?;
        let view = cx.entity();
        let dragging = self.active.remote_ui.scrollbar_drag.is_some();
        let thumb_size = if dragging {
            SCROLLBAR_THUMB_WIDTH_ACTIVE
        } else {
            SCROLLBAR_THUMB_WIDTH
        };
        let thumb_color = if dragging {
            SCROLLBAR_THUMB_ACTIVE
        } else {
            SCROLLBAR_THUMB
        };

        // Clicking above the thumb pages up; clicking below pages down.
        let mut up = div()
            .id("remote-scrollbar-up")
            .w_full()
            .h(px(metrics.thumb_top));
        if metrics.thumb_top > 0.5 {
            let view_up = view.clone();
            up = up
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_up.update(cx, |this, cx| this.page_list_scroll(-1.0, cx));
                });
        }
        let mut down = div()
            .id("remote-scrollbar-down")
            .w_full()
            .flex_1()
            .min_h_0();
        if metrics.thumb_top + metrics.thumb_height < metrics.viewport - 0.5 {
            let view_down = view.clone();
            down = down
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_down.update(cx, |this, cx| this.page_list_scroll(1.0, cx));
                });
        }

        let view_down = view.clone();
        let view_up = view.clone();
        let view_up_out = view.clone();
        let mut thumb = div()
            .id("remote-scrollbar-thumb")
            .flex_shrink_0()
            .w(px(thumb_size))
            .h(px(metrics.thumb_height))
            .rounded_full()
            .bg(rgb(thumb_color))
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                let pointer_y = f32::from(event.position.y);
                view_down.update(cx, |this, cx| this.begin_scrollbar_drag(pointer_y, cx));
            })
            .on_drag(ScrollbarDrag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                view_up.update(cx, |this, cx| this.finish_scrollbar_drag(cx));
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _window, cx| {
                view_up_out.update(cx, |this, cx| this.finish_scrollbar_drag(cx));
            });
        if !dragging {
            thumb = thumb.hover(|style| {
                style
                    .w(px(SCROLLBAR_THUMB_WIDTH_ACTIVE))
                    .bg(rgb(SCROLLBAR_THUMB_HOVER))
            });
        }

        Some(
            v_flex()
                .id("remote-scrollbar")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(SCROLLBAR_RIGHT_OFFSET))
                .w(px(SCROLLBAR_WIDTH))
                .items_center()
                .rounded_full()
                .when(dragging, |el| el.bg(rgb(SCROLLBAR_TRACK_ACTIVE)))
                .child(up)
                .child(thumb)
                .child(down),
        )
    }

    fn render_empty_state(&self, view: &Entity<AppShell>, _cx: &mut Context<Self>) -> Div {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(ICON_TILE_BG))
                    .child(
                        render_icon(UiIcon::Folder, IconSlot::Custom(28.))
                            .text_color(rgb(ICON_TILE_FG)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("此文件夹为空"),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("此远程目录中还没有文件。"),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "empty-upload",
                UiIcon::Upload,
                "上传文件…",
                true,
                |this, window, cx| {
                    this.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx)
                },
            )))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("也可以把文件从资源管理器拖到窗口中"),
            )
    }

    /// Content of the list area while the recursive search results view is
    /// shown: scan error, scanning placeholder, empty state or result rows
    /// (with a progress/limit banner when needed).
    fn render_search_list_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let offset = crate::ui::state::local_offset_secs();
        let query = self.active.remote.filter.trim().to_string();
        if let Some(error) = self.active.search.error.as_ref() {
            let message = error.user_message();
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(56.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(WARNING_BG))
                        .child(
                            render_icon(UiIcon::Warning, IconSlot::Custom(26.))
                                .text_color(rgb(WARNING)),
                        ),
                )
                .child(
                    div()
                        .mt(px(16.))
                        .text_size(font_px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("搜索失败"),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(message),
                )
                .child(h_flex().mt(px(18.)).child(state_button(
                    view.clone(),
                    "search-retry",
                    UiIcon::Refresh,
                    "重试搜索",
                    true,
                    move |this, window, cx| this.retry_recursive_search(window, cx),
                )))
                .into_any_element();
        }

        let visible_count = self.active.search.visible.len();
        if visible_count == 0 {
            if self.active.search.is_pending() {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(spinner("spinner-search-scanning", 22., rgb(PRIMARY)))
                    .child(
                        div()
                            .mt(px(14.))
                            .text_size(font_px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(format!("正在搜索「{query}」…")),
                    )
                    .into_any_element();
            }
            return self
                .render_search_empty_state(&view, &query)
                .into_any_element();
        }

        let scroll = self.active.remote_ui.scroll.clone();
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_column_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let row_height = self.settings.settings().list_density.row_height();
        let row_view = view.clone();
        let row_query: SharedString = query.into();
        let list = uniform_list(
            "remote-search-list",
            visible_count,
            move |range, _window, cx| {
                let mut rows: Vec<AnyElement> = Vec::with_capacity(range.len());
                for index in range {
                    let this = row_view.read(cx);
                    let Some(hit) = this.active.search.visible.get(index).cloned() else {
                        continue;
                    };
                    let selected = this.active.remote.selection.contains(&hit.entry.path);
                    let deleting = this.active.remote.deleting.contains(&hit.entry.path);
                    let widths = this.active.remote.column_widths;
                    rows.push(build_search_row(
                        row_view.clone(),
                        index,
                        hit,
                        selected,
                        deleting,
                        row_height,
                        widths,
                        available_column_width,
                        offset,
                        row_query.clone(),
                        scrollbar_visible,
                    ));
                }
                rows
            },
        )
        .track_scroll(&scroll)
        .size_full();

        let mut column = v_flex().size_full();
        if !self.active.search.is_pending() && self.active.search.truncated {
            column = column.child(
                h_flex()
                    .id("remote-search-truncated")
                    .w_full()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(20.))
                    .gap(px(6.))
                    .items_center()
                    .bg(rgb(WARNING_BG))
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(0xF1D08A))
                    .child(
                        render_icon(UiIcon::Warning, IconSlot::Custom(12.))
                            .text_color(rgb(WARNING)),
                    )
                    .child(
                        div()
                            .text_size(font_px(12.))
                            .text_color(rgb(WARNING))
                            .whitespace_nowrap()
                            .truncate()
                            .child("结果可能不完整（远程目录超出遍历限制或数据流过大）"),
                    ),
            );
        }
        let mut list_wrap = div().relative().flex_1().min_h_0().w_full().child(list);
        if let Some(bar) = self.render_remote_scrollbar(cx) {
            list_wrap = list_wrap.child(bar);
        }
        column.child(list_wrap).into_any_element()
    }

    fn render_search_empty_state(&self, view: &Entity<AppShell>, query: &str) -> Div {
        let subtitle = if self.active.search.truncated {
            "未找到匹配项，远程目录超出遍历限制或数据流过大，可以尝试更精确的关键词。".to_string()
        } else {
            "未在当前文件夹及其子文件夹中找到匹配的项目。".to_string()
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(PRIMARY_SOFT))
                    .child(
                        render_icon(UiIcon::Search, IconSlot::Custom(26.)).text_color(rgb(PRIMARY)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(format!("没有找到「{query}」")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(subtitle),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "search-clear",
                UiIcon::Close,
                "清除搜索",
                false,
                move |this, window, cx| {
                    cancel_slot_search(&mut this.active);
                    this.active
                        .remote_ui
                        .filter_input
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.active.remote.set_filter("");
                    cx.notify();
                },
            )))
    }

    fn render_filter_empty_state(&self, view: &Entity<AppShell>, _cx: &mut Context<Self>) -> Div {
        let filter = self.active.remote.filter.trim().to_string();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(PRIMARY_SOFT))
                    .child(
                        render_icon(UiIcon::Search, IconSlot::Custom(26.)).text_color(rgb(PRIMARY)),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(format!("没有找到「{filter}」")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("试试其他关键词，或打开搜索框右侧的「包含子文件夹」搜索子文件夹。"),
            )
            .child(h_flex().mt(px(18.)).child(state_button(
                view.clone(),
                "filter-clear",
                UiIcon::Close,
                "清除搜索",
                false,
                move |this, window, cx| {
                    cancel_slot_search(&mut this.active);
                    this.active
                        .remote_ui
                        .filter_input
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.active.remote.set_filter("");
                    cx.notify();
                },
            )))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child(match_count(&self.active.remote)),
            )
    }

    fn render_list_error_state(
        &self,
        error: &FsError,
        view: &Entity<AppShell>,
        _cx: &mut Context<Self>,
    ) -> Div {
        let (icon, tile_bg, tile_fg, title, subtitle): (UiIcon, u32, u32, String, String) =
            match error.kind() {
                FsErrorKind::PermissionDenied => (
                    UiIcon::Lock,
                    DANGER_BG,
                    DANGER,
                    "权限不足，无法读取此目录".to_string(),
                    "请检查该目录的权限设置，或返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotFound => (
                    UiIcon::FolderOpen,
                    ICON_TILE_BG,
                    ICON_TILE_FG,
                    "文件夹不存在".to_string(),
                    "该目录可能已被移动或删除，请返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotConnected | FsErrorKind::ConnectionLost => (
                    UiIcon::Alert,
                    WARNING_BG,
                    WARNING,
                    "连接已断开".to_string(),
                    "请重新连接后再试。".to_string(),
                ),
                _ => (
                    UiIcon::Warning,
                    WARNING_BG,
                    WARNING,
                    "无法读取此目录".to_string(),
                    error.user_message(),
                ),
            };
        let can_up = self.active.remote.can_up();
        let view_retry = view.clone();
        let retry = state_button(
            view.clone(),
            "error-retry",
            UiIcon::Refresh,
            "重试",
            true,
            |this, window, cx| this.remote_refresh(window, cx),
        );
        let up = if can_up {
            Some(state_button(
                view_retry.clone(),
                "error-up",
                UiIcon::Up,
                "上一级",
                false,
                |this, window, cx| this.remote_up(window, cx),
            ))
        } else {
            None
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(tile_bg))
                    .child(render_icon(icon, IconSlot::Custom(26.)).text_color(rgb(tile_fg))),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(subtitle),
            )
            .child(
                h_flex()
                    .mt(px(18.))
                    .gap(px(8.))
                    .child(retry)
                    .when_some(up, |el, up| el.child(up)),
            )
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("错误码与原始信息已写入日志（不含凭据）"),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{ItemSize, UniformListScrollHandle, point, px};

    use crate::config::{
        ColumnWidths, DEFAULT_DETAILS_WIDTH, MAX_DETAILS_WIDTH, MIN_DETAILS_WIDTH, SortPreference,
    };
    use crate::sftp::{EntryKind, FsEntry, FsError, FsErrorKind, SearchHit};
    use crate::ui::files::{ListOutcome, RemoteBrowser};
    use crate::ui::search::{SearchScope, SearchState};

    use super::{
        ROW_INSET, RemoteEscapeAction, RemoteShortcutOverlays, RowActivation, SCROLLBAR_MIN_THUMB,
        SCROLLBAR_RIGHT_OFFSET, SCROLLBAR_WIDTH, accept_search_snapshot_in_view,
        ctrl_j_blocked_by_editor_or_overlay, details_change_allowed, is_pending_probe_listing,
        list_viewport_width, move_selection_target, page_scroll_step,
        remap_list_scroll_for_density, remap_scroll_offset_for_density, remote_escape_action,
        row_activation, row_right_inset, scrollbar_geometry, search_event_in_view,
    };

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
    fn scrollbar_hidden_when_content_fits() {
        assert!(scrollbar_geometry(560.0, 560.0, 0.0).is_none());
        assert!(scrollbar_geometry(560.0, 532.0, 0.0).is_none());
        assert!(scrollbar_geometry(0.0, 100.0, 0.0).is_none());
        assert!(scrollbar_geometry(f32::NAN, 100.0, 0.0).is_none());
    }

    #[test]
    fn scrollbar_thumb_tracks_offset_and_clamps() {
        let top = scrollbar_geometry(560.0, 1120.0, 0.0).unwrap();
        assert_eq!(top.max_scroll, 560.0);
        assert_eq!(top.offset, 0.0);
        assert_eq!(top.thumb_height, 280.0);
        assert_eq!(top.thumb_top, 0.0);

        let half = scrollbar_geometry(560.0, 1120.0, 280.0).unwrap();
        assert_eq!(half.thumb_top, 140.0);

        let bottom = scrollbar_geometry(560.0, 1120.0, 9999.0).unwrap();
        assert_eq!(bottom.offset, 560.0);
        assert_eq!(bottom.thumb_top, 280.0);

        let above = scrollbar_geometry(560.0, 1120.0, -40.0).unwrap();
        assert_eq!(above.offset, 0.0);
        assert_eq!(above.thumb_top, 0.0);
    }

    #[test]
    fn selected_row_border_clears_the_overlay_scrollbar() {
        assert_eq!(row_right_inset(false), ROW_INSET);
        assert!(
            row_right_inset(true) >= SCROLLBAR_RIGHT_OFFSET + SCROLLBAR_WIDTH + 2.0,
            "row border must stay visible to the left of the overlay scrollbar"
        );
    }

    #[test]
    fn scrollbar_thumb_has_minimum_height() {
        let geometry = scrollbar_geometry(560.0, 56_000.0, 0.0).unwrap();
        assert_eq!(geometry.thumb_height, SCROLLBAR_MIN_THUMB);
        let bottom = scrollbar_geometry(560.0, 56_000.0, 55_440.0).unwrap();
        assert_eq!(bottom.thumb_top, 560.0 - SCROLLBAR_MIN_THUMB);
    }

    #[test]
    fn page_scroll_step_follows_density_row_height() {
        assert_eq!(page_scroll_step(350.0, 30.0), 320.0);
        assert_eq!(page_scroll_step(350.0, 35.0), 315.0);
        assert_eq!(page_scroll_step(350.0, 42.0), 308.0);
        assert_eq!(page_scroll_step(28.0, 30.0), 30.0);
    }

    #[test]
    fn density_change_keeps_first_visible_row_and_partial_offset() {
        // 12 complete rows + 10 px into row 12 at 35 px -> same row and 2/7
        // intra-row fraction at 42 px.
        let cropped = remap_scroll_offset_for_density(35.0, 42.0, 430.0, 350.0, 3500.0, 4200.0);
        assert!((cropped - 516.0).abs() < 0.001, "{cropped}");
        assert_eq!((cropped / 42.0).floor(), 12.0);
        assert!(((cropped - 12.0 * 42.0) / 42.0 - 10.0 / 35.0).abs() < 0.001);

        // 42 -> 30: row 7, half a row down (21 px) -> row 7, 15 px down.
        let compact = remap_scroll_offset_for_density(42.0, 30.0, 315.0, 350.0, 4200.0, 3000.0);
        assert!((compact - 225.0).abs() < 0.001, "{compact}");
        assert_eq!((compact / 30.0).floor(), 7.0);
        assert!(((compact - 7.0 * 30.0) / 30.0 - 0.5).abs() < 0.001);

        // A mostly-clipped first row stays the same row when rows shrink.
        let clipped = remap_scroll_offset_for_density(42.0, 30.0, 35.0, 350.0, 4200.0, 3000.0);
        assert!((clipped - 25.0).abs() < 0.001, "{clipped}");
        assert_eq!((clipped / 30.0).floor(), 0.0);
    }

    #[test]
    fn density_change_pins_bottom_to_the_new_bottom() {
        let compact = remap_scroll_offset_for_density(42.0, 30.0, 3850.0, 350.0, 4200.0, 3000.0);
        assert_eq!(compact, 2650.0);

        let comfortable =
            remap_scroll_offset_for_density(30.0, 42.0, 2650.0, 350.0, 3000.0, 4200.0);
        assert_eq!(comfortable, 3850.0);

        // Bottom of a short comfortable list becomes non-scrollable compact.
        let fits = remap_scroll_offset_for_density(42.0, 30.0, 28.0, 350.0, 378.0, 270.0);
        assert_eq!(fits, 0.0);
    }

    #[test]
    fn density_change_clamps_to_the_new_scroll_range() {
        // Row 90 is visible at 42 px, but the remapped offset would exceed
        // compact's smaller maximum scroll offset.
        let clamped = remap_scroll_offset_for_density(42.0, 30.0, 3800.0, 350.0, 4200.0, 3000.0);
        assert_eq!(clamped, 2650.0);
    }

    #[test]
    fn density_change_keeps_non_scrolling_list_at_the_top() {
        // A list that fit before stays at 0 even if the denser mode overflows.
        assert_eq!(
            remap_scroll_offset_for_density(30.0, 42.0, 0.0, 350.0, 300.0, 420.0),
            0.0
        );
        // Stale non-zero offsets on a list that never scrolled are ignored.
        assert_eq!(
            remap_scroll_offset_for_density(30.0, 42.0, 120.0, 350.0, 300.0, 420.0),
            0.0
        );
        // A list that fits after the change always lands at the top.
        assert_eq!(
            remap_scroll_offset_for_density(42.0, 30.0, 28.0, 350.0, 378.0, 270.0),
            0.0
        );
    }

    #[test]
    fn density_change_updates_cached_content_and_offset_for_first_frame() {
        let scroll = UniformListScrollHandle::new();
        {
            let mut state = scroll.0.borrow_mut();
            state.last_item_size = Some(ItemSize {
                item: gpui_kit::size(px(800.0), px(350.0)),
                contents: gpui_kit::size(px(800.0), px(3500.0)),
            });
            state.base_handle.set_offset(point(px(0.0), px(-430.0)));
        }
        remap_list_scroll_for_density(&scroll, 35.0, 42.0, 100);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            // `item` remains the viewport; `contents` is refreshed synchronously.
            assert_eq!(f32::from(cached.item.height), 350.0);
            assert_eq!(f32::from(cached.contents.height), 4200.0);
            assert!((f32::from(state.base_handle.offset().y) + 516.0).abs() < 0.001);
            let geometry = scrollbar_geometry(
                f32::from(cached.item.height),
                f32::from(cached.contents.height),
                -f32::from(state.base_handle.offset().y),
            )
            .expect("scrollbar geometry is ready in the first frame");
            assert!(
                (geometry.offset - 516.0).abs() < 0.001,
                "{}",
                geometry.offset
            );
            assert_eq!(geometry.max_scroll, 3850.0);
        }

        // 9 comfortable rows overflow by 28 px; compact fits and hides the bar.
        {
            let mut state = scroll.0.borrow_mut();
            state.last_item_size = Some(ItemSize {
                item: gpui_kit::size(px(800.0), px(350.0)),
                contents: gpui_kit::size(px(800.0), px(378.0)),
            });
            state.base_handle.set_offset(point(px(0.0), px(-28.0)));
        }
        remap_list_scroll_for_density(&scroll, 42.0, 30.0, 9);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            assert_eq!(f32::from(cached.contents.height), 270.0);
            assert_eq!(f32::from(state.base_handle.offset().y), 0.0);
            assert!(
                scrollbar_geometry(
                    f32::from(cached.item.height),
                    f32::from(cached.contents.height),
                    -f32::from(state.base_handle.offset().y),
                )
                .is_none()
            );
            // Hiding the bar also restores the row's 11 px right inset in that frame.
            assert_eq!(row_right_inset(true) - row_right_inset(false), 11.0);
        }

        // Back to comfortable: the visible geometry is ready without a second frame.
        remap_list_scroll_for_density(&scroll, 30.0, 42.0, 9);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            assert_eq!(f32::from(cached.contents.height), 378.0);
            let geometry = scrollbar_geometry(
                f32::from(cached.item.height),
                f32::from(cached.contents.height),
                -f32::from(state.base_handle.offset().y),
            )
            .expect("scrollbar is visible again in the first frame");
            assert_eq!(geometry.max_scroll, 28.0);
        }
    }

    #[test]
    fn details_width_keeps_sidebar_on_original_window_width() {
        assert_eq!(list_viewport_width(1120.0, 0.0), 924.0);
        assert_eq!(list_viewport_width(1120.0, DEFAULT_DETAILS_WIDTH), 682.0);
        assert_eq!(list_viewport_width(1080.0, 0.0), 903.0);
        assert_eq!(list_viewport_width(1080.0, DEFAULT_DETAILS_WIDTH), 661.0);
        assert_eq!(list_viewport_width(1040.0, 0.0), 863.0);
        assert_eq!(list_viewport_width(1040.0, DEFAULT_DETAILS_WIDTH), 621.0);
        assert_eq!(list_viewport_width(300.0, DEFAULT_DETAILS_WIDTH), 0.0);
    }

    #[test]
    fn custom_details_width_and_narrow_window_clamp_the_list_viewport() {
        assert_eq!(DEFAULT_DETAILS_WIDTH, 242.0);
        assert_eq!(MIN_DETAILS_WIDTH, 220.0);
        assert_eq!(MAX_DETAILS_WIDTH, 480.0);
        assert_eq!(list_viewport_width(1120.0, MIN_DETAILS_WIDTH), 704.0);
        assert_eq!(list_viewport_width(1120.0, 320.0), 604.0);
        assert_eq!(list_viewport_width(1120.0, MAX_DETAILS_WIDTH), 444.0);
        assert_eq!(list_viewport_width(1040.0, 320.0), 543.0);
        assert_eq!(list_viewport_width(1040.0, MAX_DETAILS_WIDTH), 383.0);
        assert_eq!(list_viewport_width(1040.0, -20.0), 863.0);
        assert_eq!(list_viewport_width(1040.0, f32::NAN), 863.0);
        assert_eq!(list_viewport_width(720.0, DEFAULT_DETAILS_WIDTH), 301.0);
        assert_eq!(list_viewport_width(720.0, MAX_DETAILS_WIDTH), 63.0);
        assert_eq!(list_viewport_width(600.0, MAX_DETAILS_WIDTH), 0.0);
    }

    #[test]
    fn selection_move_matches_web_move_selection_without_wrapping() {
        let target =
            |flags: &[bool], down| move_selection_target(flags.len(), |index| flags[index], down);
        assert_eq!(target(&[], true), None);
        assert_eq!(target(&[], false), None);
        // Empty selection: Down starts at the first row, Up at the last.
        assert_eq!(target(&[false, false, false], true), Some(0));
        assert_eq!(target(&[false, false, false], false), Some(2));
        // Single selection moves one row and clamps at the boundaries.
        assert_eq!(target(&[true, false, false], true), Some(1));
        assert_eq!(target(&[true, false, false], false), Some(0));
        assert_eq!(target(&[false, true, false], true), Some(2));
        assert_eq!(target(&[false, true, false], false), Some(0));
        assert_eq!(target(&[false, false, true], true), Some(2));
        assert_eq!(target(&[false, false, true], false), Some(1));
        // With multiple selected rows, the last selected visible row is the
        // anchor (Web `moveSelection` loop), including a selected tail row.
        assert_eq!(target(&[true, true, false], false), Some(0));
        assert_eq!(target(&[true, false, true], true), Some(2));
        assert_eq!(target(&[true, false, true], false), Some(1));
    }

    #[test]
    fn row_activation_enters_directories_opens_files_and_ignores_modifiers() {
        assert_eq!(
            row_activation(true, false, false, true),
            RowActivation::EnterDirectory
        );
        assert_eq!(
            row_activation(true, false, false, false),
            RowActivation::OpenDetails
        );
        assert_eq!(
            row_activation(false, false, false, false),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, true, false, true),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, false, true, true),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, true, false, false),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, false, true, false),
            RowActivation::Select
        );
    }

    #[test]
    fn remote_escape_closes_details_after_transients_and_before_selection() {
        assert_eq!(
            remote_escape_action(true, true, true, true, true, true),
            RemoteEscapeAction::CancelPathEdit
        );
        assert_eq!(
            remote_escape_action(false, true, true, true, true, true),
            RemoteEscapeAction::CancelInlineEdit
        );
        assert_eq!(
            remote_escape_action(false, false, true, true, true, true),
            RemoteEscapeAction::ClearFilter
        );
        assert_eq!(
            remote_escape_action(false, false, true, false, true, true),
            RemoteEscapeAction::LeaveFilter
        );
        assert_eq!(
            remote_escape_action(false, false, false, false, true, true),
            RemoteEscapeAction::CloseDetails
        );
        assert_eq!(
            remote_escape_action(false, false, false, false, false, true),
            RemoteEscapeAction::ClearSelection
        );
        assert_eq!(
            remote_escape_action(false, false, false, false, false, false),
            RemoteEscapeAction::None
        );
    }

    #[test]
    fn ctrl_j_defers_to_editors_inputs_overlays_and_conflicts() {
        assert!(!ctrl_j_blocked_by_editor_or_overlay(
            false, false, false, false
        ));
        assert!(ctrl_j_blocked_by_editor_or_overlay(
            true, false, false, false
        ));
        assert!(ctrl_j_blocked_by_editor_or_overlay(
            false, true, false, false
        ));
        assert!(ctrl_j_blocked_by_editor_or_overlay(
            false, false, true, false
        ));
        assert!(ctrl_j_blocked_by_editor_or_overlay(
            false, false, false, true
        ));
        assert!(ctrl_j_blocked_by_editor_or_overlay(true, true, true, true));
    }

    #[test]
    fn reconnect_blocks_opening_details_but_escape_can_close_it() {
        assert!(!details_change_allowed(true, true));
        assert!(details_change_allowed(false, true));
        assert!(details_change_allowed(true, false));
        assert!(details_change_allowed(false, false));

        // While reconnect is active, Esc still prioritises closing the local
        // details panel over clearing the selection, and that close is allowed.
        let mut details_open = true;
        let selection_present = true;
        let action =
            remote_escape_action(false, false, false, false, details_open, selection_present);
        assert_eq!(action, RemoteEscapeAction::CloseDetails);
        if details_change_allowed(false, true) {
            details_open = false;
        }
        assert!(!details_open);
        // The selection was not cleared by the details-close Esc step.
        assert_eq!(
            remote_escape_action(false, false, false, false, false, true),
            RemoteEscapeAction::ClearSelection
        );
    }

    #[test]
    fn file_dialog_pending_blocks_remote_shortcuts_like_other_overlays() {
        assert!(!RemoteShortcutOverlays::default().is_blocking());
        let file_dialog = RemoteShortcutOverlays {
            file_dialog_pending: true,
            ..Default::default()
        };
        assert!(file_dialog.is_blocking());
        // Ctrl+J and list shortcuts both defer through the shared overlay guard;
        // normal Esc (remote_escape_action) and reconnect handling are separate.
        assert!(ctrl_j_blocked_by_editor_or_overlay(
            false,
            false,
            file_dialog.is_blocking(),
            false
        ));
        assert!(
            RemoteShortcutOverlays {
                menu: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                dialog: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                host_key: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                pending_close_confirm: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                delete_confirm: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                remote_delete: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                paste_confirm: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                log_filter_menu: true,
                ..Default::default()
            }
            .is_blocking()
        );
        assert!(
            RemoteShortcutOverlays {
                font_picker: true,
                ..Default::default()
            }
            .is_blocking()
        );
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
        browser.entries = vec![test_entry("/other/keep.txt", "keep.txt")];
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
        browser.entries = vec![
            test_entry("/root/config", "config"),
            test_entry("/root/const.txt", "const.txt"),
        ];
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
