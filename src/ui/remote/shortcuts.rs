//! Remote keyboard handling: root shortcut dispatch, Esc precedence, focus
//! helpers and the overlay guard used while popups or dialogs own input.

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::DrawerPage;
use crate::ui::remote::actions::RemoteToolbarAction;
use crate::ui::remote::search_control::cancel_slot_search;
use crate::ui::shell::state::Screen;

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
pub(super) fn details_change_allowed(open: bool, reconnecting: bool) -> bool {
    !(open && reconnecting)
}

impl AppShell {
    pub(super) fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Background tabs' engine events must never steal the active tab's
        // focus; their focus flags are consumed when they become active.
        if self.background_poll {
            return;
        }
        window.focus(&self.root_focus, cx);
    }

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

    pub(super) fn input_focused(&self, window: &Window, cx: &App) -> bool {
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

    pub(super) fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}

#[cfg(test)]
mod tests {
    use super::{
        RemoteEscapeAction, RemoteShortcutOverlays, ctrl_j_blocked_by_editor_or_overlay,
        details_change_allowed, remote_escape_action,
    };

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
}
