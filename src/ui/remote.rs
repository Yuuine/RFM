//! Remote view: top bar (connection pill, breadcrumbs / path input, search
//! box), left navigation, view toolbar, virtualised file list,
//! empty/loading/error states and the status bar.
//!
//! The pure browser state lives in [`crate::ui::files`]; this module owns the
//! GPUI inputs, scrolling and event handlers (`impl AppShell`), forwarding
//! directory listings to [`crate::sftp::FsService`] and folding its events
//! back into the browser state.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppShell, MenuAction, MenuKind, OpenMenu};
use crate::assets::{ExtraIcon, ToolbarGlyph, chevron_down, plus_circle};
use crate::config::{ColumnWidths, DrawerPage, PermissionFormat, SettingsStore, SortColumn};
use crate::sftp::{
    EntryKind, FsCommand, FsEntry, FsError, FsErrorKind, SearchHit, expand_path_input,
    file_name_remote, join_remote, normalize_remote, parent_remote, validate_entry_name,
};
use crate::ssh::{ConnectionState, ConsoleRequest};
use crate::ui::console_command::{
    CONSOLE_SUGGESTION_HINT, console_keyword, console_suggestion, sanitize_title,
};
use crate::ui::files::{
    Breadcrumb, Column, CrumbKind, InlineEdit, InlineEditKind, ListOutcome, MAX_COLUMN_WIDTH,
    MIN_COLUMN_WIDTH, RemoteBrowser, breadcrumbs, display_name, format_entry_mode,
    format_entry_modified, format_entry_size, layout_breadcrumbs,
};
use crate::ui::font_scale::font_px;
use crate::ui::home::click_position;
use crate::ui::palette::*;
use crate::ui::search::{SearchScope, highlighted_text, hit_dir_label};
use crate::ui::state::{RemoteSession, Screen, ToastKind, reconnect_banner_message};
use crate::ui::tabs::{TAB_BAR_HEIGHT, TabId, TabSlot};
use crate::ui::widgets::*;

/// Row height of the file list (design 02 / §3: 28 px).
const FILE_ROW_HEIGHT: f32 = 30.0;
/// Toolbar height below the top bar.
pub(crate) const REMOTE_TOOLBAR_HEIGHT: f32 = 52.0;
/// Delay before the loading indicator appears, to avoid flicker.
const LOADING_INDICATOR_DELAY: Duration = Duration::from_millis(100);
/// Pause after the last keystroke before a recursive scan starts.
pub(crate) const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
/// Width of the top-bar search box (input + embedded scope toggle).
pub(crate) const SEARCH_BOX_WIDTH: f32 = 240.0;
/// Scrollbar overlay hit width (fits inside the list's 24 px right padding).
const SCROLLBAR_WIDTH: f32 = 12.0;
/// Scrollbar thumb width at rest / on hover / while dragging.
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const SCROLLBAR_THUMB_WIDTH_ACTIVE: f32 = 8.0;
/// Minimum thumb height so it stays easy to grab on very long lists.
const SCROLLBAR_MIN_THUMB: f32 = 28.0;
/// Horizontal inset of list rows (left and, without the overlay scrollbar, right).
const ROW_INSET: f32 = 8.0;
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

/// Horizontal padding of the remote body around the sidebar and main area.
pub(crate) const REMOTE_BODY_PADDING: f32 = 10.0;
/// Gap between the sidebar and the main content area.
pub(crate) const REMOTE_BODY_GAP: f32 = 10.0;
/// Left edge of the remote body's main content area (padding + sidebar + gap);
/// the top bar path field aligns with this edge.
pub(crate) const REMOTE_CONTENT_LEFT: f32 = REMOTE_BODY_PADDING + NAV_WIDTH + REMOTE_BODY_GAP;
/// Top bar outer padding: left before the pill, right after the search box.
const TOP_BAR_LEFT_PADDING: f32 = 12.0;
const TOP_BAR_RIGHT_PADDING: f32 = 8.0;
/// Fixed left slot for the connection pill so the path bar starts exactly at
/// [`REMOTE_CONTENT_LEFT`].
const TOP_BAR_PILL_SLOT: f32 = REMOTE_CONTENT_LEFT - TOP_BAR_LEFT_PADDING;
/// Search box gap plus its fixed width at the right side of the top bar.
const TOP_BAR_FILTER_SLOT: f32 = 10.0 + SEARCH_BOX_WIDTH;
/// Path bar horizontal chrome: pl 4 + pr 4 + 1 px border on each side.
const PATH_BAR_CHROME: f32 = 10.0;

fn measure_text_width(window: &Window, font: &Font, text: &str, size: Pixels) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    f32::from(
        window
            .text_system()
            .layout_line(text, size, &[run], None)
            .width,
    )
}

/// Inner content width of the remote path bar after subtracting the fixed
/// connection-pill slot, the right-aligned search box slot, outer padding and
/// bar chrome.
fn path_bar_content_width(window: &Window) -> f32 {
    let viewport = f32::from(window.viewport_size().width);
    (viewport
        - TOP_BAR_LEFT_PADDING
        - TOP_BAR_PILL_SLOT
        - TOP_BAR_FILTER_SLOT
        - TOP_BAR_RIGHT_PADDING
        - PATH_BAR_CHROME)
        .max(0.0)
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
            loading_since: None,
            loading_spinner_shown: false,
            column_resize: None,
            scrollbar_drag: None,
            file_dialog_pending: false,
        }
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
            self.active.remote_ui.mark_loading_finished();
        }
        cx.notify();
    }

    /// Seeds the remote view with deterministic RFC 5737 demo data for the
    /// `--automation-scenario connected` screenshot path (no server needed).
    pub(crate) fn seed_demo_remote(&mut self, cx: &mut Context<Self>) {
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
            } => match self.active.remote.on_listed(request_id, &path, entries) {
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
                        self.toasts
                            .push(ToastKind::Error, error.user_message(), Instant::now());
                    }
                    cx.notify();
                }
            },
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
                if search.accept_snapshot(
                    request_id,
                    hits,
                    matched,
                    scanned,
                    truncated,
                    &mut remote.selection,
                    &mut remote.anchor,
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
                if self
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
                if self.active.search.accept_failed(request_id, &root, error) {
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
        self.active.remote_ui.close_inline_input();
        self.active.remote.inline_edit = None;
        self.active.remote_ui.path_editing = false;
        self.active.remote_ui.path_error = None;
        let old_path = self.active.remote.path.clone();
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
        if self.active.ui.reconnect.is_some() {
            return;
        }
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
        if self.active.ui.reconnect.is_some() {
            return;
        }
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
        if self.active.ui.reconnect.is_some() {
            return;
        }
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
        if self.active.ui.reconnect.is_some() {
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
        if self.active.ui.reconnect.is_some() {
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
        if (current - origin.start_width).abs() > 0.01 {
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
        let size = state.last_item_size?;
        scrollbar_geometry(
            f32::from(size.item.height),
            f32::from(size.contents.height),
            -f32::from(state.base_handle.offset().y),
        )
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
        let page = (metrics.viewport - FILE_ROW_HEIGHT).max(FILE_ROW_HEIGHT);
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
        if double_click
            && !ctrl
            && !shift
            && let Some(entry) = self.active.remote.row_at(index).cloned()
            && let Some(target) = entry.enter_path()
        {
            let target = target.to_string();
            self.remote_navigate_to(&target, window, cx);
            return;
        }
        self.active.remote.click_row(index, ctrl, shift);
        cx.notify();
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
        if self.active.ui.reconnect.is_some() {
            return;
        }
        let Some(parent) = parent_remote(&entry.path) else {
            return;
        };
        let select = entry.path.clone();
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
    /// inline editor, leaves the filter box, then clears the selection.
    pub(crate) fn remote_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(self.active.ui.screen, Screen::Remote(_)) {
            return false;
        }
        if self.active.remote_ui.path_editing {
            self.cancel_path_edit(window, cx);
            return true;
        }
        if self.active.remote.inline_edit.is_some() {
            self.cancel_inline_edit(window, cx);
            return true;
        }
        if self.filter_focused(window, cx) {
            if !self.active.remote.filter.trim().is_empty() {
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
            } else {
                self.focus_root(window, cx);
            }
            return true;
        }
        if self.active.remote.selected_count() > 0 {
            self.active.remote.clear_selection();
            cx.notify();
            return true;
        }
        false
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
        if self.active.menu.is_some()
            || self.active.dialog.is_some()
            || self.active.ui.host_key.is_some()
            || self.pending_close_confirm.is_some()
            || self.active.delete_confirm.is_some()
            || self.active.remote_delete.is_some()
            || self.active.paste_confirm.is_some()
        {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.shift && !m.platform;
        let ctrl = m.control && !m.alt && !m.shift && !m.platform;
        let alt = m.alt && !m.control && !m.shift && !m.platform;
        let ctrl_shift = m.control && m.shift && !m.alt && !m.platform;

        if self.active.ui.reconnect.is_some() {
            if ctrl && key == "j" {
                self.toggle_drawer_page(DrawerPage::Transfer, window, cx);
                return true;
            }
            // Block file/navigation shortcuts while the snapshot is disabled.
            return true;
        }

        if (ctrl && key == "l") || (alt && key == "d") {
            self.begin_path_edit(window, cx);
            return true;
        }
        if ctrl && key == "f" {
            self.focus_filter(window, cx);
            return true;
        }
        if ctrl && key == "j" {
            self.toggle_drawer_page(DrawerPage::Transfer, window, cx);
            return true;
        }
        if self.active.remote_ui.path_editing || self.active.remote.inline_edit.is_some() {
            return false;
        }
        if self.input_focused(window, cx) {
            return false;
        }

        match key {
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
                } else if let Some(entry) = self.active.remote.selected_single()
                    && let Some(target) = entry.enter_path()
                {
                    let target = target.to_string();
                    self.remote_navigate_to(&target, window, cx);
                }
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
        self.active.remote_ui.close_inline_input();
        if self.active.remote.inline_edit.take().is_some() {
            self.focus_root(window, cx);
            cx.notify();
        }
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

/// Navigation bar button (34×32 hit area, 16 px icon).
enum NavAction {
    Back,
    Forward,
    Up,
    Refresh,
}

fn nav_button(
    view: Entity<AppShell>,
    id: &'static str,
    icon: IconName,
    enabled: bool,
    tooltip: &'static str,
    action: NavAction,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.));
    if enabled {
        base.occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xE8F1FA)))
            .active(|s| s.bg(rgb(0xDCE9F7)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| match action {
                    NavAction::Back => this.remote_back(window, cx),
                    NavAction::Forward => this.remote_forward(window, cx),
                    NavAction::Up => this.remote_up(window, cx),
                    NavAction::Refresh => this.remote_refresh(window, cx),
                });
            })
            .child(Icon::new(icon).size(px(16.)).text_color(rgb(TEXT)))
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
    } else {
        base.child(Icon::new(icon).size(px(16.)).text_color(rgb(TEXT_DISABLED)))
    }
}

/// `新建 ▾` dropdown trigger (design 17): plus circle 18 + label 13/500 +
/// chevron 12, 32 px high with 8 px side padding.
fn toolbar_new_button(view: Entity<AppShell>, enabled: bool, open: bool) -> Stateful<Div> {
    let (plus_color, text_color, chevron_color) = if enabled {
        (PRIMARY, PRIMARY, PRIMARY)
    } else {
        (TEXT_DISABLED, TEXT_DISABLED, TEXT_DISABLED)
    };
    let base = h_flex()
        .id("toolbar-new-menu")
        .h(px(34.))
        .flex_shrink_0()
        .items_center()
        .rounded(px(10.))
        .px(px(10.))
        .when(enabled, |el| el.bg(rgb(PRIMARY_SOFT)))
        .when(open, |el| el.bg(rgb(0xD4E6FA)))
        .child(plus_circle(plus_color).size(px(18.)).flex_shrink_0())
        .child(
            div()
                .ml(px(6.))
                .text_size(font_px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(text_color))
                .whitespace_nowrap()
                .child("新建"),
        )
        .child(
            div()
                .ml(px(4.))
                .flex()
                .items_center()
                .child(chevron_down(chevron_color).size(px(12.))),
        );
    if !enabled {
        return base;
    }
    base.occlude()
        .cursor_pointer()
        .when(!open, |el| {
            el.hover(|s| s.bg(rgb(0xD4E6FA)))
                .active(|s| s.bg(rgb(0xC9DFF8)))
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.toggle_new_menu(window, cx));
        })
}

/// Icon-only toolbar button (36×32, 20 px glyph) with a hover tooltip.
/// Disabled buttons show the muted glyph and no tooltip. `danger_hover` is
/// used by delete: light red background and a red glyph while hovered.
fn toolbar_icon_button(
    view: Entity<AppShell>,
    id: &'static str,
    glyph: ToolbarGlyph,
    tooltip: &'static str,
    action: RemoteToolbarAction,
    enabled: bool,
    danger_hover: bool,
) -> Stateful<Div> {
    let base = h_flex()
        .id(id)
        .w(px(36.))
        .h(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(9.));
    if !enabled {
        return base.child(layered_glyph(&glyph.disabled(), 20.0));
    }
    let button = base
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.on_remote_toolbar(action, window, cx));
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx));
    if danger_hover {
        let group = "toolbar-delete-hover";
        button.group(group).hover(|s| s.bg(rgb(DANGER_BG))).child(
            div()
                .relative()
                .w(px(20.))
                .h(px(20.))
                .child(
                    div()
                        .child(layered_glyph(&glyph.normal(), 20.0))
                        .group_hover(group, |s| s.invisible()),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .child(layered_glyph(&glyph.danger(), 20.0)),
                ),
        )
    } else {
        button
            .hover(|s| s.bg(rgb(0xE8F1FA)))
            .active(|s| s.bg(rgb(0xDCE9F7)))
            .child(layered_glyph(&glyph.normal(), 20.0))
    }
}

/// "包含子文件夹" toggle embedded at the right edge of the search box.
fn search_scope_button(view: Entity<AppShell>, active: bool, enabled: bool) -> Stateful<Div> {
    let icon_color = if !enabled {
        TEXT_DISABLED
    } else if active {
        PRIMARY
    } else {
        TEXT_SECONDARY
    };
    let base = h_flex()
        .id("remote-search-scope")
        .flex_shrink_0()
        .size(px(26.))
        .mr(px(4.))
        .items_center()
        .justify_center()
        .rounded(px(13.))
        .when(active, |el| el.bg(rgb(PRIMARY_SOFT)));
    if !enabled {
        return base.child(
            Icon::new(ExtraIcon::FolderTree)
                .size(px(15.))
                .text_color(rgb(icon_color)),
        );
    }
    base.occlude()
        .cursor_pointer()
        .hover(move |s| {
            if active {
                s.bg(rgb(PRIMARY_SOFT))
            } else {
                s.bg(rgb(0xEAF2FB))
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, _, cx| {
            view.update(cx, |this, cx| this.toggle_search_scope(cx));
        })
        .child(
            Icon::new(ExtraIcon::FolderTree)
                .size(px(15.))
                .text_color(rgb(icon_color)),
        )
        .tooltip(|window, cx| Tooltip::new("包含子文件夹").build(window, cx))
}

fn state_button(
    view: Entity<AppShell>,
    id: &'static str,
    icon: Icon,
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
        .child(Icon::new(icon).size(px(14.)).text_color(rgb(fg)))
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
    /// Floating completion bar under the path input while a console command
    /// keyword (`cmd` / `powershell`) is being typed.
    pub(crate) fn render_path_suggestion_layer(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let command = self.current_path_suggestion(cx)?;
        let viewport = f32::from(window.viewport_size().width);
        let width = (viewport - REMOTE_CONTENT_LEFT - TOP_BAR_FILTER_SLOT - TOP_BAR_RIGHT_PADDING)
            .max(160.0);
        let x = REMOTE_CONTENT_LEFT.min((viewport - width - 8.0).max(8.0));
        let y = TAB_BAR_HEIGHT + (REMOTE_TOP_BAR_HEIGHT - 34.0) / 2.0 + 34.0 + 4.0;
        let view = cx.entity();
        let row = h_flex()
            .id("path-suggestion-item")
            .h(px(34.))
            .w_full()
            .px(px(10.))
            .gap(px(8.))
            .items_center()
            .rounded(px(8.))
            .bg(rgb(PRIMARY_SOFT))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.accept_path_suggestion(command, window, cx);
                });
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(command),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(CONSOLE_SUGGESTION_HINT),
            );
        Some(
            v_flex()
                .id("path-suggestion-bar")
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .p(px(4.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .rounded(px(12.))
                .shadow_md()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(row)
                .into_any_element(),
        )
    }

    /// Remote top bar (48 px, #F3F3F3): connection pill, breadcrumb /
    /// path-input bar and the search box aligned to the right edge.
    pub(crate) fn render_remote_top_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = h_flex()
            .id("remote-top-bar")
            .w_full()
            .h(px(REMOTE_TOP_BAR_HEIGHT))
            .flex_shrink_0()
            .pl(px(TOP_BAR_LEFT_PADDING))
            .bg(rgb(BAR_BG))
            .border_b_1()
            .border_color(rgb(BAR_BG));

        if let Screen::Remote(session) = &self.active.ui.screen {
            let reconnecting = self.active.ui.reconnect.is_some();
            let view = cx.entity();
            let disconnecting = self.active.ui.state == ConnectionState::Disconnecting;
            let (dot_color, pill_label) = if disconnecting {
                (TEXT_DISABLED, "正在断开…".to_string())
            } else if reconnecting {
                (WARNING, "重连中…".to_string())
            } else {
                (SUCCESS, format!("已连接 · {}", session.display_name))
            };
            let ui_font = font(cx.theme().font_family.clone());

            let path_bar: AnyElement = if self.active.remote_ui.path_editing {
                let error = self.active.remote_ui.path_error.is_some();
                let input = Input::new(&self.active.remote_ui.path_input)
                    .id("remote-path-input")
                    .w_full()
                    .rounded(px(17.))
                    .bg(rgb(WHITE))
                    .border_color(rgb(if error { DANGER } else { PRIMARY }))
                    .text_color(rgb(TEXT))
                    .text_size(font_px(13.))
                    // Avoid the 1.25rem default clipping YaHei UI underscores.
                    .line_height(font_px(20.))
                    .prefix(
                        Icon::new(ExtraIcon::House)
                            .size(px(16.))
                            .text_color(rgb(TEXT)),
                    );
                let input = Styled::h(input, px(34.));
                div()
                    .id("remote-path-wrap")
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "escape" {
                            if !this.dismiss_path_suggestions(cx) {
                                this.cancel_path_edit(window, cx);
                            }
                            cx.stop_propagation();
                        } else if key == "tab"
                            && !event.keystroke.modifiers.modified()
                            && let Some(command) = this.current_path_suggestion(cx)
                        {
                            this.accept_path_suggestion(command, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(input)
                    .into_any_element()
            } else {
                let bar_view = view.clone();
                let crumbs = breadcrumbs(&self.active.remote.path, &self.active.remote.home_dir);
                let home_path = self.active.remote.home_dir.clone();
                let path_width = path_bar_content_width(window);
                let layout = layout_breadcrumbs(&crumbs, path_width, |label| {
                    measure_text_width(window, &ui_font, label, font_px(13.5))
                });
                let mut children: Vec<AnyElement> = Vec::new();
                let omitted = crumbs[..layout.start].to_vec();
                if layout.ellipsis {
                    let has_omitted = !omitted.is_empty();
                    let view_edit = view.clone();
                    let view_menu = view.clone();
                    children.push(
                        h_flex()
                            .id("remote-crumb-ellipsis")
                            .h(px(26.))
                            .px(px(8.))
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .occlude()
                            .when(!reconnecting, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(rgb(0xEAF2FB)))
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default()
                                    })
                                    .on_click(move |event: &ClickEvent, window, cx| {
                                        if has_omitted {
                                            let (x, _) = click_position(event);
                                            let items = omitted.clone();
                                            view_menu.update(cx, |this, cx| {
                                                this.open_breadcrumb_overflow_menu(
                                                    items,
                                                    x - px(12.),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        } else {
                                            view_edit.update(cx, |this, cx| {
                                                this.begin_path_edit(window, cx)
                                            });
                                        }
                                    })
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new("显示被省略的路径".to_string()).build(window, cx)
                            })
                            .child(
                                div()
                                    .text_size(font_px(13.5))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child("…"),
                            )
                            .into_any_element(),
                    );
                }
                let visible = &crumbs[layout.start..];
                let total = crumbs.len();
                for (offset, crumb) in visible.iter().enumerate() {
                    let index = layout.start + offset;
                    if offset > 0 || layout.ellipsis {
                        children.push(
                            Icon::new(IconName::ChevronRight)
                                .size(px(12.))
                                .text_color(rgb(TEXT_DISABLED))
                                .into_any_element(),
                        );
                    }
                    let crumb_view = view.clone();
                    let target = crumb.path.clone();
                    let icon = match crumb.kind {
                        CrumbKind::Home => Some(Icon::new(ExtraIcon::House).size(px(16.))),
                        CrumbKind::Root => Some(Icon::new(IconName::HardDrive).size(px(15.))),
                        CrumbKind::Segment => None,
                    };
                    let is_home = crumb.kind == CrumbKind::Home;
                    let is_last = index + 1 == total;
                    let mut seg = h_flex()
                        .id(format!("remote-crumb-{index}"))
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(8.))
                        .occlude()
                        .when(!reconnecting, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(rgb(0xEAF2FB)))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .on_click(move |_, window, cx| {
                                    let target = target.clone();
                                    crumb_view.update(cx, |this, cx| {
                                        this.remote_navigate_to(&target, window, cx)
                                    });
                                })
                        })
                        .when_some(icon, |el, icon| {
                            el.child(icon.text_color(rgb(if is_last {
                                TEXT
                            } else {
                                TEXT_SECONDARY
                            })))
                        })
                        .child(
                            div()
                                .text_size(font_px(13.5))
                                .text_color(rgb(if is_last { TEXT } else { TEXT_SECONDARY }))
                                .whitespace_nowrap()
                                .child(crumb.label.clone()),
                        );
                    if is_home {
                        let tip = home_path.clone();
                        seg = seg
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
                    }
                    children.push(seg.into_any_element());
                }
                // Blank space after the last crumb switches to the path input.
                let blank = |view: Entity<AppShell>| {
                    div()
                        .id("remote-crumb-blank")
                        .flex_1()
                        .h_full()
                        .min_w(px(0.))
                        .occlude()
                        .when(!reconnecting, |el| {
                            el.on_click(move |_, window, cx| {
                                view.update(cx, |this, cx| this.begin_path_edit(window, cx));
                            })
                        })
                };
                let _ = bar_view;
                h_flex()
                    .id("remote-path-bar")
                    .flex_1()
                    .min_w_0()
                    .h(px(34.))
                    .pl(px(4.))
                    .pr(px(4.))
                    .gap(px(2.))
                    .items_center()
                    .rounded(px(17.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .overflow_hidden()
                    .occlude()
                    .when(!reconnecting, |el| {
                        el.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                    })
                    .children(children)
                    .child(blank(view.clone()))
                    .into_any_element()
            };

            let view_filter = view.clone();
            let recursive = self.active.search.scope == SearchScope::Recursive;
            let filter = h_flex()
                .id("remote-filter-wrap")
                .flex_shrink_0()
                .w(px(SEARCH_BOX_WIDTH))
                .h(px(34.))
                .ml(px(10.))
                .items_center()
                .rounded(px(17.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .overflow_hidden()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.remote_escape(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(div().flex_1().min_w_0().child({
                    let input = Input::new(&self.active.remote_ui.filter_input)
                        .id("remote-filter-input")
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .text_color(rgb(TEXT))
                        .text_size(font_px(13.))
                        .line_height(font_px(20.))
                        .cleanable(true)
                        .prefix(
                            Icon::new(IconName::Search)
                                .size(px(15.))
                                .text_color(rgb(TEXT_SECONDARY)),
                        );
                    Styled::h(input, px(32.))
                }))
                .child(search_scope_button(view_filter, recursive, !reconnecting));

            let view_pill = cx.entity();
            let pill = h_flex()
                .id("remote-connection-pill")
                .min_w_0()
                .max_w_full()
                .items_center()
                .h(px(34.))
                .px(px(12.))
                .gap(px(7.))
                .rounded(px(17.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .hover(|s| s.bg(rgb(0xF2F7FC)))
                .active(|s| s.bg(rgb(0xE7F0F9)))
                .child(dot(7., dot_color).flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .truncate()
                        .child(pill_label),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(TEXT_SECONDARY)),
                )
                .on_click(move |event: &ClickEvent, window, cx| {
                    let (x, y) = click_position(event);
                    view_pill.update(cx, |this, cx| {
                        this.open_pill_menu(x - px(100.), y + px(8.), window, cx)
                    });
                });

            let pill_slot = h_flex()
                .w(px(TOP_BAR_PILL_SLOT))
                .h_full()
                .flex_shrink_0()
                .items_center()
                .pr(px(8.))
                .child(pill);

            bar = bar.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .pr(px(TOP_BAR_RIGHT_PADDING))
                    .child(pill_slot)
                    .child(path_bar)
                    .child(filter),
            );
        }
        bar
    }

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
                            ExtraIcon::Server,
                            56.,
                            28.,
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

    /// Below the top bar: 208 px navigation column, white main area and the
    /// 28 px status bar.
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
        let Screen::Remote(session) = &self.active.ui.screen else {
            return div();
        };
        let session = session.clone();
        let mono = cx.theme().mono_font_family.clone();
        let view = cx.entity();
        let reconnecting = self.active.ui.reconnect.is_some();
        let effective_path = self
            .active
            .reconnect_target
            .clone()
            .unwrap_or_else(|| self.active.remote.path.clone());

        // ---- left navigation (208 px, #F7F7F7) -----------------------------
        let home_target = self.active.remote.home_dir.clone();
        let home_selected = if reconnecting {
            effective_path == self.active.remote.home_dir
                || (self.active.remote.home_dir != "/"
                    && effective_path.starts_with(&format!("{}/", self.active.remote.home_dir)))
        } else {
            self.active.remote.is_home()
        };
        let root_selected = if reconnecting {
            effective_path == "/"
        } else {
            self.active.remote.is_root()
        };
        let profile_id = session.profile_id.as_str().to_string();
        let pinned_paths: Vec<String> = match self
            .pin_drag
            .as_ref()
            .filter(|drag| drag.profile_id == profile_id)
        {
            Some(drag) => drag.order.clone(),
            None => self
                .settings
                .settings()
                .pinned_paths
                .iter()
                .filter(|entry| entry.profile_id == profile_id)
                .map(|entry| entry.path.clone())
                .collect(),
        };
        let mut sidebar_nav = v_flex()
            .mt(px(6.))
            .child(sidebar_row(
                view.clone(),
                "remote-nav-home",
                Icon::new(ExtraIcon::House),
                "主目录".into(),
                home_selected,
                home_target,
            ))
            .child(sidebar_row(
                view.clone(),
                "remote-nav-root",
                Icon::new(IconName::HardDrive),
                "根目录 /".into(),
                root_selected,
                "/".to_string(),
            ));
        if !pinned_paths.is_empty() {
            sidebar_nav = sidebar_nav
                .child(div().mx(px(16.)).my(px(10.)).h(px(1.)).bg(rgb(DIVIDER)))
                .child(
                    div()
                        .pl(px(18.))
                        .pb(px(4.))
                        .text_size(font_px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(TEXT_MUTED))
                        .child("快捷访问"),
                );
            for (index, path) in pinned_paths.into_iter().enumerate() {
                let selected = effective_path == path;
                let lifted = self
                    .pin_drag
                    .as_ref()
                    .is_some_and(|drag| drag.profile_id == profile_id && drag.path == path);
                let over_path = path.clone();
                sidebar_nav = sidebar_nav.child(
                    div()
                        .id(format!("remote-pin-slot-{index}"))
                        .relative()
                        .w_full()
                        .h(px(36.))
                        .on_drag_move(cx.listener(
                            move |this, event: &DragMoveEvent<PinnedDrag>, _window, cx| {
                                this.on_pin_drag_move(&over_path, event, cx);
                            },
                        ))
                        .child(sidebar_pinned_row(
                            view.clone(),
                            index,
                            path,
                            selected,
                            lifted,
                        )),
                );
            }
        }
        let sidebar = v_flex()
            .w(px(NAV_WIDTH))
            .h_full()
            .flex_shrink_0()
            .rounded(px(14.))
            .bg(rgb(NAV_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden()
            .pt(px(16.))
            .child(
                h_flex()
                    .items_center()
                    .h(px(28.))
                    .pl(px(18.))
                    .pr(px(12.))
                    .gap(px(8.))
                    .child(dot(7., if reconnecting { WARNING } else { SUCCESS }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(font_px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .whitespace_nowrap()
                            .truncate()
                            .child(session.display_name.clone()),
                    )
                    .when(reconnecting, |el| {
                        el.child(
                            div()
                                .text_size(font_px(11.))
                                .text_color(rgb(WARNING))
                                .whitespace_nowrap()
                                .child("重连中…"),
                        )
                    }),
            )
            .child(sidebar_nav);

        // ---- main area ------------------------------------------------------
        let mut main = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .rounded(px(14.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden();
        if let Some(banner) = self.render_reconnect_banner(cx) {
            main = main.child(banner);
        }
        main = main.child(self.render_remote_toolbar(cx));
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
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .size(px(14.))
                            .text_color(rgb(DANGER)),
                    )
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
            self.render_search_file_header()
        } else {
            self.render_file_header(cx)
        };
        let mut content = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(header)
            .child(self.render_list_area(&mono, window, cx));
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

        let middle = h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .p(px(REMOTE_BODY_PADDING))
            .gap(px(REMOTE_BODY_GAP))
            .bg(rgb(BAR_BG))
            .child(sidebar)
            .child(main);

        v_flex().flex_1().min_w_0().min_h_0().w_full().child(middle)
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

    fn render_remote_toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = cx.entity();
        let selected = self.active.remote.selected_count();
        let uploading = self.active.remote_ui.file_dialog_pending;
        let reconnecting = self.active.ui.reconnect.is_some();
        let creating = self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some();
        let searching = self.recursive_search_active();
        let new_enabled = !reconnecting && !creating && !searching;
        let new_open = self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarNew);
        let nav = h_flex()
            .items_center()
            .flex_shrink_0()
            .child(nav_button(
                view.clone(),
                "remote-nav-back",
                IconName::ArrowLeft,
                !reconnecting && self.active.remote.can_back(),
                "后退 (Alt+← / Backspace)",
                NavAction::Back,
            ))
            .child(nav_button(
                view.clone(),
                "remote-nav-forward",
                IconName::ArrowRight,
                !reconnecting && self.active.remote.can_forward(),
                "前进 (Alt+→)",
                NavAction::Forward,
            ))
            .child(nav_button(
                view.clone(),
                "remote-nav-up",
                IconName::ArrowUp,
                !reconnecting && self.active.remote.can_up(),
                "上一级 (Alt+↑)",
                NavAction::Up,
            ))
            .child(nav_button(
                view.clone(),
                "remote-nav-refresh",
                IconName::RefreshCw,
                !reconnecting,
                "刷新 (F5)",
                NavAction::Refresh,
            ));
        h_flex()
            .id("remote-toolbar")
            .h(px(REMOTE_TOOLBAR_HEIGHT))
            .flex_shrink_0()
            .w_full()
            .px(px(20.))
            .items_center()
            .child(toolbar_new_button(view.clone(), new_enabled, new_open))
            .child(
                div()
                    .w(px(1.))
                    .h(px(20.))
                    .mx(px(10.))
                    .flex_shrink_0()
                    .bg(rgb(DIVIDER)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-upload-file",
                        ToolbarGlyph::UploadFile,
                        "上传文件 (Ctrl+U)",
                        RemoteToolbarAction::UploadFile,
                        !uploading && !reconnecting,
                        false,
                    ))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-upload-folder",
                        ToolbarGlyph::UploadFolder,
                        "上传文件夹 (Ctrl+Shift+U)",
                        RemoteToolbarAction::UploadFolder,
                        !uploading && !reconnecting,
                        false,
                    ))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-paste",
                        ToolbarGlyph::Paste,
                        "粘贴 (Ctrl+V)",
                        RemoteToolbarAction::Paste,
                        !uploading && !reconnecting,
                        false,
                    ))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-download",
                        ToolbarGlyph::Download,
                        "下载 (Ctrl+D)",
                        RemoteToolbarAction::Download,
                        selected >= 1 && !reconnecting,
                        false,
                    ))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-rename",
                        ToolbarGlyph::Rename,
                        "重命名 (F2)",
                        RemoteToolbarAction::Rename,
                        selected == 1 && !reconnecting && !searching,
                        false,
                    ))
                    .child(toolbar_icon_button(
                        view.clone(),
                        "toolbar-delete",
                        ToolbarGlyph::Delete,
                        "删除 (Delete)",
                        RemoteToolbarAction::Delete,
                        selected >= 1 && !reconnecting,
                        true,
                    )),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        h_flex().flex_shrink_0().child(
                            checkbox(
                                "remote-show-hidden",
                                "显示隐藏文件",
                                self.active.remote.show_hidden,
                            )
                            .on_click({
                                let view = view.clone();
                                move |_, window, cx| {
                                    view.update(cx, |this, cx| this.toggle_show_hidden(window, cx));
                                }
                            }),
                        ),
                    )
                    .child(nav),
            )
    }

    /// Header of the recursive-search results view: 名称、位置、修改时间、大小.
    fn render_search_file_header(&self) -> Stateful<Div> {
        let widths = self.active.remote.column_widths;
        let label = |text: &'static str| {
            div()
                .text_size(font_px(12.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(text)
        };
        h_flex()
            .id("remote-search-header")
            .w_full()
            .h(px(FILE_ROW_HEIGHT))
            .flex_shrink_0()
            .px(px(24.))
            .bg(rgb(SECONDARY_BG))
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .items_center()
            .child(
                h_flex()
                    .id("search-col-name")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .child(label("名称")),
            )
            .child(
                h_flex()
                    .id("search-col-location")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .px(px(8.))
                    .child(label("位置")),
            )
            .child(
                h_flex()
                    .id("search-col-modified")
                    .w(px(widths.modified.max(24.)))
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .px(px(8.))
                    .child(label("修改时间")),
            )
            .child(
                h_flex()
                    .id("search-col-size")
                    .w(px(widths.size.max(24.)))
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .justify_end()
                    .px(px(8.))
                    .child(label("大小")),
            )
    }

    fn render_file_header(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = cx.entity();
        let sort = self.active.remote.sort;
        let widths = self.active.remote.column_widths;
        let mut header = h_flex()
            .id("remote-file-header")
            .w_full()
            .h(px(FILE_ROW_HEIGHT))
            .flex_shrink_0()
            .px(px(24.))
            .bg(rgb(SECONDARY_BG))
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .items_center()
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(origin) = this.active.remote_ui.column_resize.take() {
                        let widths = this.active.remote.column_widths;
                        let _ = origin;
                        this.persist_column_widths(widths, cx);
                    }
                }),
            )
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<ColumnResizeDrag>, _window, cx| {
                    let Some(origin) = this.active.remote_ui.column_resize else {
                        return;
                    };
                    if event.drag(cx).0 != origin.column {
                        return;
                    }
                    let delta = f32::from(event.event.position.x) - origin.start_x;
                    this.active
                        .remote
                        .set_column_width(origin.column, origin.start_width + delta);
                    cx.notify();
                },
            ));
        let show_permission = self.settings.settings().show_permission_column;
        let columns = Column::ALL
            .into_iter()
            .filter(|column| *column != Column::Permission || show_permission);
        for (index, column) in columns.enumerate() {
            let width = column.width(&widths).max(24.);
            let sort_col = column.sort_column();
            let active = sort_col == sort.column;
            let align_right = column == Column::Size;
            let mut cell = h_flex()
                .id(format!("file-col-{index}"))
                .relative()
                .w(px(width))
                .h_full()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.))
                .rounded(px(7.))
                .when(column != Column::Name, |el| el.px(px(8.)));
            if align_right {
                cell = cell.justify_end();
            }
            if let Some(sort_col) = sort_col {
                let view_sort = view.clone();
                cell = cell
                    .occlude()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xEAF2FB)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        view_sort.update(cx, |this, cx| this.toggle_sort(sort_col, window, cx));
                    });
            }
            let color = if active { TEXT } else { TEXT_SECONDARY };
            let weight = if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            cell = cell.child(
                div()
                    .text_size(font_px(12.))
                    .font_weight(weight)
                    .text_color(rgb(color))
                    .whitespace_nowrap()
                    .child(column.label()),
            );
            if active {
                cell = cell.child(
                    div()
                        .text_size(font_px(8.))
                        .text_color(rgb(TEXT))
                        .child(if sort.ascending { "▲" } else { "▼" }),
                );
            }
            // Resize handle on the right edge of each column.
            let resize_col = column;
            let sort_click_guard = sort_col.is_some();
            let handle = div()
                .id(format!("file-col-resize-{index}"))
                .absolute()
                .right(px(0.))
                .top_0()
                .h_full()
                .w(px(6.))
                .flex()
                .items_center()
                .justify_end()
                .occlude()
                .cursor_col_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, _cx| {
                        let _ = sort_click_guard;
                        let start_width = resize_col
                            .width(&this.active.remote.column_widths)
                            .clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
                        this.active.remote_ui.column_resize = Some(ColumnResizeOrigin {
                            column: resize_col,
                            start_x: f32::from(event.position.x),
                            start_width,
                        });
                    }),
                )
                .on_drag(ColumnResizeDrag(resize_col), |drag, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| drag.clone())
                })
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_column_resize(cx)),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_column_resize(cx)),
                )
                .child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)));
            cell = cell.child(handle);
            header = header.child(cell);
        }
        header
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
                    window.focus(&this.root_focus, cx);
                    this.active.remote_ui.close_inline_input();
                    this.active.remote.inline_edit = None;
                    this.clear_remote_selection(cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.root_focus, cx);
                    this.active.remote_ui.close_inline_input();
                    this.active.remote.inline_edit = None;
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
            return area.child(self.render_search_list_content(mono, window, cx));
        }

        if self.active.remote.loaded_once && self.active.remote.visible.is_empty() {
            if self.active.remote.has_filter() {
                return area.child(self.render_filter_empty_state(&view, cx));
            }
            return area.child(self.render_empty_state(&view, cx));
        }

        let count = self.active.remote.visible_len();
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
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
                let widths = this.active.remote.column_widths;
                let show_permission = this.settings.settings().show_permission_column;
                let permission_format = this.settings.settings().permission_format;
                rows.push(build_file_row(
                    row_view.clone(),
                    index,
                    entry,
                    selected,
                    deleting,
                    editing,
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
                        Icon::new(ExtraIcon::Folder)
                            .size(px(28.))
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
                Icon::new(ExtraIcon::Upload),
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
        mono: &SharedString,
        _window: &mut Window,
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
                            Icon::new(IconName::TriangleAlert)
                                .size(px(26.))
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
                    Icon::new(IconName::RefreshCw),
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
        let row_view = view.clone();
        let row_mono = mono.clone();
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
                        widths,
                        row_mono.clone(),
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
                        Icon::new(IconName::TriangleAlert)
                            .size(px(12.))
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
                        Icon::new(IconName::Search)
                            .size(px(26.))
                            .text_color(rgb(PRIMARY)),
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
                Icon::new(ExtraIcon::X),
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
                        Icon::new(IconName::Search)
                            .size(px(26.))
                            .text_color(rgb(PRIMARY)),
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
                Icon::new(ExtraIcon::X),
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
        let (icon, tile_bg, tile_fg, title, subtitle): (Icon, u32, u32, String, String) =
            match error.kind() {
                FsErrorKind::PermissionDenied => (
                    Icon::new(ExtraIcon::Lock),
                    DANGER_BG,
                    DANGER,
                    "权限不足，无法读取此目录".to_string(),
                    "请检查该目录的权限设置，或返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotFound => (
                    Icon::new(IconName::FolderOpen),
                    ICON_TILE_BG,
                    ICON_TILE_FG,
                    "文件夹不存在".to_string(),
                    "该目录可能已被移动或删除，请返回上一级后重试。".to_string(),
                ),
                FsErrorKind::NotConnected | FsErrorKind::ConnectionLost => (
                    Icon::new(IconName::CircleAlert),
                    WARNING_BG,
                    WARNING,
                    "连接已断开".to_string(),
                    "请重新连接后再试。".to_string(),
                ),
                _ => (
                    Icon::new(IconName::TriangleAlert),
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
            Icon::new(IconName::RefreshCw),
            "重试",
            true,
            |this, window, cx| this.remote_refresh(window, cx),
        );
        let up = if can_up {
            Some(state_button(
                view_retry.clone(),
                "error-up",
                Icon::new(IconName::ArrowUp),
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
                    .child(icon.size(px(26.)).text_color(rgb(tile_fg))),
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

fn sidebar_row(
    view: Entity<AppShell>,
    id: &'static str,
    icon: Icon,
    label: SharedString,
    selected: bool,
    target: String,
) -> Stateful<Div> {
    let base = h_flex()
        .id(id)
        .relative()
        .mx(px(8.))
        .h(px(36.))
        .pl(px(12.))
        .pr(px(8.))
        .gap(px(10.))
        .items_center()
        .rounded(px(10.))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xEAF2FB)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
    let base = if selected {
        base.bg(rgb(PRIMARY_SOFT))
    } else {
        base
    };
    base.child(
        icon.size(px(16.))
            .text_color(rgb(if selected { PRIMARY } else { TEXT_SECONDARY })),
    )
    .child(
        div()
            .text_size(font_px(13.5))
            .font_weight(if selected {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgb(if selected { PRIMARY } else { TEXT }))
            .whitespace_nowrap()
            .child(label),
    )
    .on_click(move |_, window, cx| {
        let target = target.clone();
        view.update(cx, |this, cx| this.remote_navigate_to(&target, window, cx));
    })
}

/// Drag payload for reordering a pinned folder in 快捷访问.
#[derive(Clone)]
struct PinnedDrag {
    path: String,
    label: String,
}

/// Active 快捷访问 pin drag: dragged path, owning profile and the working
/// order of that profile's pins. The working order lives here (not in
/// `settings.json`) until the drop, so dragging never writes the file on every
/// swap; `moved` blocks more than one swap until the next frame.
#[derive(Clone, Debug)]
pub(crate) struct PinDragState {
    pub(crate) profile_id: String,
    pub(crate) path: String,
    pub(crate) order: Vec<String>,
    pub(crate) moved: bool,
    pub(crate) changed: bool,
}

impl AppShell {
    /// A pinned row drag started (`on_drag`): snapshot the visible pin order
    /// and hide the original row while its copy follows the pointer.
    fn begin_pin_drag(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        if self
            .pin_drag
            .as_ref()
            .is_some_and(|drag| drag.profile_id == profile_id && drag.path == path)
        {
            return;
        }
        let order: Vec<String> = self
            .settings
            .settings()
            .pinned_paths
            .iter()
            .filter(|entry| entry.profile_id == profile_id)
            .map(|entry| entry.path.clone())
            .collect();
        if !order.iter().any(|pinned| pinned == path) {
            return;
        }
        self.pin_drag = Some(PinDragState {
            profile_id,
            path: path.to_string(),
            order,
            moved: false,
            changed: false,
        });
        cx.notify();
    }

    /// `on_drag_move` for one pinned slot. Every slot listener is invoked on
    /// every mouse move, so it only reacts when the pointer is inside this
    /// slot and has crossed that row's midline in the direction of travel.
    fn on_pin_drag_move(
        &mut self,
        over_path: &str,
        event: &DragMoveEvent<PinnedDrag>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.pin_drag.as_ref() else {
            return;
        };
        if drag.moved || drag.path != event.drag(cx).path {
            return;
        }
        let position = event.event.position;
        if !event.bounds.contains(&position) {
            return;
        }
        let Some(from) = drag.order.iter().position(|pinned| *pinned == drag.path) else {
            return;
        };
        let Some(over) = drag.order.iter().position(|pinned| pinned == over_path) else {
            return;
        };
        if from == over {
            return;
        }
        let pos = f32::from(position.y);
        let start = f32::from(event.bounds.origin.y);
        let len = f32::from(event.bounds.size.height);
        if !crate::ui::tabs::crosses_midline(from, over, pos, start, len) {
            return;
        }
        if let Some(drag) = self.pin_drag.as_mut() {
            crate::ui::tabs::move_item(&mut drag.order, from, over);
            drag.moved = true;
            drag.changed = true;
        }
        cx.notify();
    }
}

impl Render for PinnedDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(px(32.))
            .max_w(px(180.))
            .px(px(10.))
            .gap(px(8.))
            .items_center()
            .rounded(px(9.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md()
            .child(crate::ui::file_icons::entry_icon(
                EntryKind::Directory,
                &self.label,
                16.,
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(font_px(12.5))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
    }
}

fn sidebar_pinned_row(
    view: Entity<AppShell>,
    index: usize,
    path: String,
    selected: bool,
    lifted: bool,
) -> Stateful<Div> {
    let view_open = view.clone();
    let view_remove = view.clone();
    let view_drag = view.clone();
    let target = path.clone();
    let remove_path = path.clone();
    let tooltip_path = path.clone();
    let label = if path == "/" {
        "/".to_string()
    } else {
        path.rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(path.as_str())
            .to_string()
    };
    let drag = PinnedDrag {
        path: path.clone(),
        label: label.clone(),
    };
    h_flex()
        .id(format!("remote-pin-{index}"))
        .relative()
        .mx(px(8.))
        .h(px(36.))
        .pl(px(12.))
        .pr(px(4.))
        .gap(px(10.))
        .items_center()
        .rounded(px(10.))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xEAF2FB)))
        .when(selected, |el| el.bg(rgb(PRIMARY_SOFT)))
        .when(lifted, |el| el.invisible())
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_drag(drag, move |drag, _, _, cx| {
            cx.stop_propagation();
            let payload = drag.clone();
            let path = payload.path.clone();
            view_drag.update(cx, |this, cx| this.begin_pin_drag(&path, cx));
            cx.new(|_| payload)
        })
        .child(crate::ui::file_icons::entry_icon(
            EntryKind::Directory,
            &label,
            16.,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(13.5))
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if selected { PRIMARY } else { TEXT }))
                .whitespace_nowrap()
                .truncate()
                .child(label),
        )
        .child(
            div()
                .id(format!("remote-pin-remove-{index}"))
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded(px(7.))
                .occlude()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(DANGER_BG)))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    view_remove.update(cx, |this, cx| {
                        this.remove_pinned_remote_path(&remove_path, cx);
                    });
                })
                .child(
                    Icon::new(ExtraIcon::X)
                        .size(px(12.))
                        .text_color(rgb(TEXT_SECONDARY)),
                ),
        )
        .on_click(move |_, window, cx| {
            view_open.update(cx, |this, cx| {
                this.remote_navigate_to(&target, window, cx);
            });
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip_path.clone()).build(window, cx))
}

struct InlineRowEdit {
    input: Entity<InputState>,
    pending: bool,
    error: bool,
}

#[allow(clippy::too_many_arguments)]
fn build_file_row(
    view: Entity<AppShell>,
    index: usize,
    entry: FsEntry,
    selected: bool,
    deleting: bool,
    editing: Option<InlineRowEdit>,
    widths: ColumnWidths,
    show_permission: bool,
    permission_format: PermissionFormat,
    mono: SharedString,
    offset: i64,
    query: SharedString,
    scrollbar_visible: bool,
) -> AnyElement {
    let view_down = view.clone();
    let view_click = view.clone();
    let view_right = view.clone();
    let mut row = h_flex()
        .id(format!("file-row-{index}"))
        .w_full()
        .h(px(FILE_ROW_HEIGHT))
        .pl(px(ROW_INSET))
        .pr(px(row_right_inset(scrollbar_visible)))
        .items_center();
    // Inset the row surface vertically so adjacent selected rows keep a
    // visible gap (rounded pill look) instead of merging into one block.
    let mut inner = h_flex()
        .id(format!("file-row-inner-{index}"))
        .w_full()
        .h(px(FILE_ROW_HEIGHT - 4.))
        .px(px(14.))
        .items_center()
        .rounded(px(8.))
        .bg(rgb(if selected { PRIMARY_SOFT } else { WHITE }))
        .when(selected, |el| {
            el.border_1().border_color(rgb(SELECTED_ROW_BORDER))
        })
        .when(!selected, |el| el.hover(|s| s.bg(rgb(0xEDF4FC))))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_down.update(cx, |this, cx| {
                window.focus(&this.root_focus, cx);
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_right.update(cx, |this, cx| {
                this.on_file_row_right_click(index, event.position.x, event.position.y, window, cx)
            });
        })
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            let double = matches!(event, ClickEvent::Mouse(mouse) if mouse.down.click_count == 2);
            view_click.update(cx, |this, cx| {
                this.on_file_row_click(
                    index,
                    modifiers.control,
                    modifiers.shift,
                    double,
                    window,
                    cx,
                );
            });
        });

    // ---- name column ------------------------------------------------------
    let name_width = widths.name.max(24.);
    let mut name_cell = h_flex()
        .w(px(name_width))
        .h_full()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .overflow_hidden();
    if let Some(edit) = editing {
        let view_esc = view.clone();
        let input = Input::new(&edit.input)
            .id("remote-inline-input")
            .w(px((name_width - 24.).max(80.)))
            .rounded(px(7.))
            .bg(rgb(WHITE))
            .border_color(rgb(if edit.error { DANGER } else { PRIMARY }))
            .text_color(rgb(TEXT))
            .text_size(font_px(13.))
            .line_height(font_px(19.))
            .disabled(edit.pending);
        let input = Styled::h(input, px(24.));
        name_cell = name_cell.child(
            div()
                // Keep clicks inside the editor from reaching the row's
                // focus-root handler (which would blur and cancel it).
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        view_esc.update(cx, |this, cx| this.cancel_inline_edit(window, cx));
                        cx.stop_propagation();
                    }
                })
                .child(input),
        );
    } else {
        let icon_el = match entry.kind {
            EntryKind::Directory | EntryKind::File | EntryKind::Other => {
                crate::ui::file_icons::entry_icon(entry.kind, &entry.name, 16.).into_any_element()
            }
            EntryKind::Symlink => Icon::new(ExtraIcon::Link)
                .size(px(16.))
                .text_color(rgb(PRIMARY))
                .into_any_element(),
        };
        let display = display_name(&entry);
        name_cell = name_cell.child(icon_el).child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(13.))
                .text_color(rgb(if deleting { TEXT_DISABLED } else { TEXT }))
                .whitespace_nowrap()
                .truncate()
                .child(highlighted_text(&display, &query)),
        );
        if deleting {
            name_cell = name_cell.child(spinner(
                format!("spinner-deleting-{index}"),
                12.,
                rgb(PRIMARY),
            ));
        }
    }
    inner = inner.child(name_cell);

    // ---- size -------------------------------------------------------------
    inner = inner.child(
        h_flex()
            .w(px(widths.size.max(24.)))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .px(px(8.))
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format_entry_size(&entry)),
            ),
    );
    // ---- modified ---------------------------------------------------------
    inner = inner.child(
        h_flex()
            .w(px(widths.modified.max(24.)))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .px(px(8.))
            .child(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format_entry_modified(&entry, offset)),
            ),
    );
    // ---- permissions ------------------------------------------------------
    if show_permission {
        inner = inner.child(
            h_flex()
                .w(px(widths.permission.max(24.)))
                .h_full()
                .flex_shrink_0()
                .items_center()
                .px(px(8.))
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(font_px(12.))
                        .text_color(rgb(if entry.kind == EntryKind::Symlink {
                            PRIMARY
                        } else {
                            TEXT_SECONDARY
                        }))
                        .whitespace_nowrap()
                        .child(format_entry_mode(&entry, permission_format)),
                ),
        );
    }
    // ---- type -------------------------------------------------------------
    inner = inner.child(
        h_flex()
            .w(px(widths.kind.max(24.)))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .px(px(8.))
            .child(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(crate::ui::file_icons::entry_type_label(
                        entry.kind,
                        &entry.name,
                    )),
            ),
    );

    row = row.child(inner);
    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn build_search_row(
    view: Entity<AppShell>,
    index: usize,
    hit: SearchHit,
    selected: bool,
    deleting: bool,
    widths: ColumnWidths,
    mono: SharedString,
    offset: i64,
    query: SharedString,
    scrollbar_visible: bool,
) -> AnyElement {
    let SearchHit {
        entry,
        relative_dir,
    } = hit;
    let view_down = view.clone();
    let view_click = view.clone();
    let view_right = view.clone();
    let mut row = h_flex()
        .id(format!("search-row-{index}"))
        .w_full()
        .h(px(FILE_ROW_HEIGHT))
        .pl(px(ROW_INSET))
        .pr(px(row_right_inset(scrollbar_visible)))
        .items_center();
    let mut inner = h_flex()
        .id(format!("search-row-inner-{index}"))
        .w_full()
        .h(px(FILE_ROW_HEIGHT - 4.))
        .px(px(14.))
        .items_center()
        .rounded(px(8.))
        .bg(rgb(if selected { PRIMARY_SOFT } else { WHITE }))
        .when(selected, |el| {
            el.border_1().border_color(rgb(SELECTED_ROW_BORDER))
        })
        .when(!selected, |el| el.hover(|s| s.bg(rgb(0xEDF4FC))))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_down.update(cx, |this, cx| {
                window.focus(&this.root_focus, cx);
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_right.update(cx, |this, cx| {
                this.on_search_row_right_click(
                    index,
                    event.position.x,
                    event.position.y,
                    window,
                    cx,
                )
            });
        })
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            let double = matches!(event, ClickEvent::Mouse(mouse) if mouse.down.click_count == 2);
            view_click.update(cx, |this, cx| {
                this.on_search_row_click(
                    index,
                    modifiers.control,
                    modifiers.shift,
                    double,
                    window,
                    cx,
                );
            });
        });

    // ---- name -------------------------------------------------------------
    let icon_el = match entry.kind {
        EntryKind::Directory | EntryKind::File | EntryKind::Other => {
            crate::ui::file_icons::entry_icon(entry.kind, &entry.name, 16.).into_any_element()
        }
        EntryKind::Symlink => Icon::new(ExtraIcon::Link)
            .size(px(16.))
            .text_color(rgb(PRIMARY))
            .into_any_element(),
    };
    let display = display_name(&entry);
    let dir_label = hit_dir_label(&relative_dir);
    let tooltip_path = entry.path.clone();
    let mut name_cell = h_flex()
        .id(format!("search-name-{index}"))
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(6.))
        .overflow_hidden()
        .tooltip(move |window, cx| Tooltip::new(tooltip_path.clone()).build(window, cx))
        .child(icon_el)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(font_px(13.))
                .text_color(rgb(if deleting { TEXT_DISABLED } else { TEXT }))
                .whitespace_nowrap()
                .truncate()
                .child(highlighted_text(&display, &query)),
        );
    if deleting {
        name_cell = name_cell.child(spinner(
            format!("spinner-deleting-search-{index}"),
            12.,
            rgb(PRIMARY),
        ));
    }
    inner = inner.child(name_cell);

    // ---- location ---------------------------------------------------------
    inner = inner.child(
        h_flex()
            .id(format!("search-location-{index}"))
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .px(px(8.))
            .child(
                div()
                    .min_w_0()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .truncate()
                    .child(dir_label),
            ),
    );
    // ---- modified ---------------------------------------------------------
    inner = inner.child(
        h_flex()
            .w(px(widths.modified.max(24.)))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .px(px(8.))
            .child(
                div()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format_entry_modified(&entry, offset)),
            ),
    );
    // ---- size -------------------------------------------------------------
    inner = inner.child(
        h_flex()
            .w(px(widths.size.max(24.)))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .px(px(8.))
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(format_entry_size(&entry)),
            ),
    );

    row = row.child(inner);
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        REMOTE_BODY_GAP, REMOTE_BODY_PADDING, REMOTE_CONTENT_LEFT, ROW_INSET, SCROLLBAR_MIN_THUMB,
        SCROLLBAR_RIGHT_OFFSET, SCROLLBAR_WIDTH, SEARCH_BOX_WIDTH, TOP_BAR_FILTER_SLOT,
        TOP_BAR_LEFT_PADDING, TOP_BAR_PILL_SLOT, row_right_inset, scrollbar_geometry,
    };
    use crate::ui::palette::NAV_WIDTH;

    #[test]
    fn search_box_budget_matches_top_bar_slot() {
        assert_eq!(SEARCH_BOX_WIDTH, 240.0);
        assert_eq!(TOP_BAR_FILTER_SLOT, 10.0 + SEARCH_BOX_WIDTH);
    }

    #[test]
    fn path_bar_left_aligns_with_main_content() {
        assert_eq!(REMOTE_CONTENT_LEFT, 228.0);
        assert_eq!(
            REMOTE_CONTENT_LEFT,
            REMOTE_BODY_PADDING + NAV_WIDTH + REMOTE_BODY_GAP
        );
        assert_eq!(
            TOP_BAR_LEFT_PADDING + TOP_BAR_PILL_SLOT,
            REMOTE_CONTENT_LEFT
        );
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
}
