//! Tab keyboard shortcuts and the guards that keep overlays in control.

use gpui_kit::*;

use crate::app::AppShell;

/// Cycles through `len` tabs from `current`; wraps around.
pub(crate) fn cycle_index(len: usize, current: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current % len;
    if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    }
}

/// Target index for `Ctrl+1`…`Ctrl+8` and `Ctrl+9` (last tab). Out-of-range
/// digits and `0` select nothing.
pub(crate) fn shortcut_index(len: usize, digit: u8) -> Option<usize> {
    match digit {
        1..=8 => {
            let index = digit as usize - 1;
            (index < len).then_some(index)
        }
        9 => (len > 0).then(|| len - 1),
        _ => None,
    }
}

/// Layers that must keep Ctrl+T/W, Ctrl+Tab and Ctrl+1…9 for themselves:
/// popup menus, modal confirmations, the font picker, the close guard,
/// transfer conflicts, native file dialogs and inline edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TabShortcutGuards {
    menu_open: bool,
    modal_open: bool,
    font_picker_open: bool,
    close_guard_open: bool,
    transfer_conflict_open: bool,
    file_dialog_open: bool,
    inline_edit_active: bool,
}

impl TabShortcutGuards {
    fn any_open(self) -> bool {
        self.menu_open
            || self.modal_open
            || self.font_picker_open
            || self.close_guard_open
            || self.transfer_conflict_open
            || self.file_dialog_open
            || self.inline_edit_active
    }
}

impl AppShell {
    fn cycle_active_tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.tabs.len();
        if len <= 1 {
            return;
        }
        let current = self
            .tabs
            .iter()
            .position(|entry| entry.id == self.active_tab)
            .unwrap_or(0);
        let target = cycle_index(len, current, !backward);
        let id = self.tabs[target].id;
        self.activate_tab(id, window, cx);
    }

    fn shortcut_activate_tab(&mut self, digit: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = shortcut_index(self.tabs.len(), digit)
            && let Some(entry) = self.tabs.get(index)
        {
            let id = entry.id;
            self.activate_tab(id, window, cx);
        }
    }

    /// Global tab shortcuts (Ctrl+T, Ctrl+W, Ctrl+Tab / Ctrl+Shift+Tab,
    /// Ctrl+1…8, Ctrl+9). Returns `true` when handled. Modal layers and
    /// inline edits take precedence and suppress them.
    pub(crate) fn on_tab_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = event.keystroke.modifiers;
        if !m.control || m.alt || m.platform {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let is_tab_key = matches!(
            key,
            "t" | "w" | "tab" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
        );
        if !is_tab_key {
            return false;
        }
        if m.shift && key != "tab" {
            return false;
        }
        if self.tab_shortcuts_blocked() {
            return false;
        }
        match key {
            "t" => {
                self.new_tab_following_active(window, cx);
                true
            }
            "w" => {
                self.close_active_tab(window, cx);
                true
            }
            "tab" => {
                self.cycle_active_tab(m.shift, window, cx);
                true
            }
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                let digit = key.as_bytes()[0] - b'0';
                self.shortcut_activate_tab(digit, window, cx);
                true
            }
            _ => false,
        }
    }

    fn tab_shortcuts_blocked(&self) -> bool {
        TabShortcutGuards {
            menu_open: self.active.menu.is_some() || self.log_console.filter_menu_open,
            modal_open: self.active.dialog.is_some()
                || self.active.ui.host_key.is_some()
                || self.active.delete_confirm.is_some()
                || self.active.remote_delete.is_some()
                || self.active.paste_confirm.is_some(),
            font_picker_open: self.font_picker.is_some(),
            close_guard_open: self.pending_close_confirm.is_some(),
            transfer_conflict_open: self.active.transfer_snapshot.pending_conflict.is_some(),
            file_dialog_open: self.active.remote_ui.file_dialog_pending,
            inline_edit_active: self.active.remote.inline_edit.is_some()
                || self.active.remote_ui.inline_input.is_some()
                || self.active.remote.pending_new_folder.is_some()
                || self.active.remote.pending_new_file.is_some()
                || self.active.remote_ui.path_editing,
        }
        .any_open()
    }
}

#[cfg(test)]
mod tests {
    use super::{TabShortcutGuards, cycle_index, shortcut_index};

    #[test]
    fn cycling_wraps_in_both_directions() {
        assert_eq!(cycle_index(3, 0, true), 1);
        assert_eq!(cycle_index(3, 2, true), 0);
        assert_eq!(cycle_index(3, 0, false), 2);
        assert_eq!(cycle_index(1, 0, true), 0);
    }

    #[test]
    fn digit_shortcuts_select_nth_and_last_tab() {
        assert_eq!(shortcut_index(5, 1), Some(0));
        assert_eq!(shortcut_index(5, 5), Some(4));
        assert_eq!(shortcut_index(5, 6), None);
        assert_eq!(shortcut_index(5, 9), Some(4));
        assert_eq!(shortcut_index(0, 9), None);
        assert_eq!(shortcut_index(5, 0), None);
    }

    #[test]
    fn tab_shortcuts_yield_to_overlays_conflicts_and_editing() {
        let blocked = [
            (
                "popup menu or log filter menu",
                TabShortcutGuards {
                    menu_open: true,
                    ..Default::default()
                },
            ),
            (
                "connection dialog, host key, delete or paste confirmation",
                TabShortcutGuards {
                    modal_open: true,
                    ..Default::default()
                },
            ),
            (
                "font picker",
                TabShortcutGuards {
                    font_picker_open: true,
                    ..Default::default()
                },
            ),
            (
                "close confirmation",
                TabShortcutGuards {
                    close_guard_open: true,
                    ..Default::default()
                },
            ),
            (
                "transfer conflict",
                TabShortcutGuards {
                    transfer_conflict_open: true,
                    ..Default::default()
                },
            ),
            (
                "native file dialog",
                TabShortcutGuards {
                    file_dialog_open: true,
                    ..Default::default()
                },
            ),
            (
                "inline edit or pending creation",
                TabShortcutGuards {
                    inline_edit_active: true,
                    ..Default::default()
                },
            ),
        ];
        for (name, guards) in blocked {
            assert!(guards.any_open(), "{name} must block tab shortcuts");
        }
        assert!(
            !TabShortcutGuards::default().any_open(),
            "ordinary tabs keep Ctrl+T/W, Ctrl+Tab and Ctrl+1..9"
        );
    }
}
