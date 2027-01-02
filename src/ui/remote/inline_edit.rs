//! Remote inline creation and rename flows: new folder/file requests, the
//! toolbar 新建 dropdown and the inline name editor lifecycle.

use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::app::{AppShell, MenuAction, MenuKind, OpenMenu};
use crate::sftp::{FsCommand, join_remote, validate_entry_name};
use crate::ui::remote::files::{InlineEdit, InlineEditKind};
use crate::ui::shell::notifications::ToastKind;

impl AppShell {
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

    pub(super) fn inline_edit_pending(&self) -> bool {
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
}
