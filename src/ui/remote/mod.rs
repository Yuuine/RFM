//! Remote view: top bar (connection pill, breadcrumbs / path input, search
//! box), left navigation, view toolbar, virtualised file list,
//! empty/loading/error states and the status bar.
//!
//! The pure browser state lives in [`crate::ui::remote::files`]; this module
//! owns workspace layout, session coordination and module wiring, forwarding
//! directory listings to [`crate::sftp::FsService`] and folding its events
//! back into the browser state.

mod actions;
pub(crate) mod clipboard;
pub(crate) mod console_command;
mod details;
mod file_table;
pub(crate) mod files;
mod inline_edit;
mod list;
mod navigation;
mod path;
mod scroll;
pub(crate) mod search;
mod search_control;
mod selection;
mod shortcuts;
mod sidebar;
mod state;
mod toolbar;
pub(crate) mod toolbar_menu;

use std::time::Instant;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::sftp::{EntryKind, FsEntry, FsError, FsErrorKind, file_name_remote};
use crate::ui::components::{BtnKind, btn, spinner};
use crate::ui::connection::state::reconnect_banner_message;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::remote::files::{InlineEditKind, ListOutcome, RemoteBrowser};
use crate::ui::remote::search::SearchScope;
use crate::ui::remote::search_control::{
    accept_search_snapshot_in_view, cancel_slot_search, is_pending_probe_listing,
    restart_slot_search, search_event_in_view,
};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::{RemoteSession, Screen};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

pub(crate) use self::actions::RemoteToolbarAction;
pub(crate) use self::list::match_count;
pub(crate) use self::sidebar::PinDragState;
pub(crate) use self::state::{RemoteDeleteConfirm, RemoteUi};

/// Toolbar height below the top bar.
pub(crate) const REMOTE_TOOLBAR_HEIGHT: f32 = 52.0;

impl AppShell {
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
        session: &crate::ui::shell::state::RemoteSession,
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
        self.active.remote.set_entries(entries);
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
                    crate::ui::remote::files::InlineEditKind::NewFolder => "正在重命名新建文件夹…",
                    crate::ui::remote::files::InlineEditKind::NewFile => "正在重命名新建文件…",
                    crate::ui::remote::files::InlineEditKind::Rename => "正在重命名…",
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
}
