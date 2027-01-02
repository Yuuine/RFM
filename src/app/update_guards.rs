//! Guards for the update notice/dialog: higher-priority modal layers win, and
//! automatic notices stay quiet while the window is inactive, the user is
//! typing/editing, dragging, using a menu or reading a toast.

use gpui_kit::*;

use super::AppShell;

impl AppShell {
    /// True while a higher-priority window/modal owns input: connection and
    /// host-key prompts, transfer conflicts, confirmations, native file dialogs,
    /// the font picker or an active reconnect. The update dialog/notice itself
    /// is not part of this check.
    pub(crate) fn update_prompt_blocked(&self) -> bool {
        self.active.pending_connect_dialog.is_some()
            || self.active.dialog.is_some()
            || self.active.ui.host_key.is_some()
            || self.active.ui.pending.is_some()
            || self.active.ui.reconnect.is_some()
            || self.active.transfer_snapshot.pending_conflict.is_some()
            || self.pending_close_confirm.is_some()
            || self.active.delete_confirm.is_some()
            || self.active.remote_delete.is_some()
            || self.active.paste_confirm.is_some()
            || self.active.remote_ui.file_dialog_pending
            || self.font_picker.is_some()
    }

    /// Whether the non-modal bottom-right update notice may be shown now.
    /// The centred update dialog and Settings entry are not gated by this.
    pub(crate) fn update_notice_allowed(&self, window: &Window, cx: &App) -> bool {
        if !window.is_visible() || !window.is_window_active() {
            return false;
        }
        if self.update_prompt_blocked() {
            return false;
        }
        if !self.toasts.is_empty()
            || self.active.menu.is_some()
            || self.log_console.filter_menu_open
        {
            return false;
        }
        if self.tab_drag.is_some()
            || self.pin_drag.is_some()
            || self.active.transfer_ui.drop_hover
            || cx.has_active_drag()
        {
            return false;
        }
        if self.active.remote.inline_edit.is_some()
            || self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some()
            || self.active.remote_ui.inline_input.is_some()
            || self.active.remote_ui.path_editing
        {
            return false;
        }
        window
            .focused(cx)
            .is_none_or(|focused| self.non_remote_shortcut_focus_allowed(&focused))
    }

    /// True while the modal update dialog is on screen and must shield the
    /// background from shortcuts and file drops.
    pub(super) fn update_layer_blocks_background(&self) -> bool {
        !self.update_prompt_blocked() && self.update_dialog_visible()
    }
}
