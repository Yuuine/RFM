//! Tab keyboard shortcuts and the guards that keep overlays in control.

use gpui_kit::component::input::InputState;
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

/// Exact Ctrl+, accelerator for the settings gear. Windows GPUI maps
/// `VK_OEM_COMMA` to the key `","`; auto-repeat and extra modifiers are
/// ignored so only the precise chord opens settings.
fn settings_shortcut_key(modifiers: &Modifiers, key: &str, is_held: bool) -> bool {
    !is_held
        && key == ","
        && modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function
}

/// Pure routing for Ctrl+,: the exact chord must also be free of open
/// Tab-shortcut guards and focused text inputs.
fn settings_shortcut_allowed(
    modifiers: &Modifiers,
    key: &str,
    is_held: bool,
    tab_shortcuts_blocked: bool,
    text_input_focused: bool,
) -> bool {
    settings_shortcut_key(modifiers, key, is_held) && !tab_shortcuts_blocked && !text_input_focused
}

/// Layers that must keep Ctrl+T/W, Ctrl+Tab, Ctrl+1…9 and Ctrl+, for themselves:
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

    /// Global shortcuts (Ctrl+T, Ctrl+W, Ctrl+Tab / Ctrl+Shift+Tab,
    /// Ctrl+1…8, Ctrl+9 and Ctrl+,). Returns `true` when handled. Modal
    /// layers, inline edits and focused text inputs take precedence.
    pub(crate) fn on_tab_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "," {
            let handled = settings_shortcut_allowed(
                &m,
                key,
                event.is_held,
                self.tab_shortcuts_blocked(),
                self.text_input_focused(window, cx),
            );
            if handled {
                self.open_settings_from_gear(window, cx);
            }
            return handled;
        }
        if !m.control || m.alt || m.platform {
            return false;
        }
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

    /// Focused search, path or inline text inputs keep Ctrl+, for themselves.
    fn text_input_focused(&self, window: &Window, cx: &App) -> bool {
        let is_focused =
            |input: &Entity<InputState>| input.read(cx).focus_handle(cx).is_focused(window);
        if is_focused(&self.active.remote_ui.filter_input)
            || is_focused(&self.active.remote_ui.path_input)
        {
            return true;
        }
        self.active
            .remote_ui
            .inline_input
            .as_ref()
            .is_some_and(is_focused)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;

    use super::{
        TabShortcutGuards, cycle_index, settings_shortcut_allowed, settings_shortcut_key,
        shortcut_index,
    };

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
    fn ctrl_comma_is_exact_and_ignores_auto_repeat() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert!(settings_shortcut_key(&ctrl, ",", false));
        assert!(!settings_shortcut_key(&ctrl, ",", true));
        for key in [".", "comma", "j", ""] {
            assert!(!settings_shortcut_key(&ctrl, key, false), "Ctrl+{key}");
        }
        let blocked_modifiers = [
            Modifiers::default(),
            Modifiers { alt: true, ..ctrl },
            Modifiers {
                shift: true,
                ..ctrl
            },
            Modifiers {
                platform: true,
                ..ctrl
            },
            Modifiers {
                function: true,
                ..ctrl
            },
        ];
        for modifiers in blocked_modifiers {
            assert!(
                !settings_shortcut_key(&modifiers, ",", false),
                "{modifiers:?}"
            );
        }
    }

    #[test]
    fn ctrl_comma_yields_to_tab_guards_and_text_input_focus() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert!(settings_shortcut_allowed(&ctrl, ",", false, false, false));
        assert!(!settings_shortcut_allowed(&ctrl, ",", true, false, false));
        assert!(!settings_shortcut_allowed(&ctrl, ",", false, true, false));
        assert!(!settings_shortcut_allowed(&ctrl, ",", false, false, true));
        assert!(!settings_shortcut_allowed(&ctrl, ".", false, false, false));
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
            "ordinary tabs keep Ctrl+T/W, Ctrl+Tab, Ctrl+1..9 and Ctrl+,"
        );
    }
}
