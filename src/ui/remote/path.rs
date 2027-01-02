//! Remote path-bar editing, console command opening and directory navigation
//! actions.

use std::time::Instant;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use crate::app::AppShell;
use crate::sftp::{FsCommand, FsError, FsErrorKind, expand_path_input, normalize_remote};
use crate::ssh::{ConnectionState, ConsoleRequest};
use crate::ui::remote::console_command::{console_keyword, console_suggestion, sanitize_title};
use crate::ui::remote::search::SearchScope;
use crate::ui::remote::search_control::{cancel_slot_search, start_slot_search};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;

impl AppShell {
    pub(super) fn send_list_dir(&mut self, request_id: u64, path: String, cx: &mut Context<Self>) {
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
    pub(super) fn current_path_suggestion(&self, cx: &Context<'_, Self>) -> Option<&'static str> {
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
    pub(super) fn dismiss_path_suggestions(&mut self, cx: &mut Context<Self>) -> bool {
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
    pub(super) fn open_remote_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}
