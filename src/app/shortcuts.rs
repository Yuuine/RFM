//! Root keyboard routing and non-remote drawer shortcut helpers for [`AppShell`].

use gpui_kit::*;

use super::AppShell;
use crate::config::DrawerPage;
use crate::ui::shell::state::Screen;

/// Layers that must keep Ctrl+J for themselves on Home / Settings: focused
/// text inputs, menus, modal dialogs, the font picker, close guard, transfer
/// conflict and inline edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NonRemoteShortcutGuards {
    input_focused: bool,
    menu_open: bool,
    modal_open: bool,
    font_picker_open: bool,
    close_guard_open: bool,
    transfer_conflict_open: bool,
    inline_edit_active: bool,
}

impl NonRemoteShortcutGuards {
    fn any_open(self) -> bool {
        self.input_focused
            || self.menu_open
            || self.modal_open
            || self.font_picker_open
            || self.close_guard_open
            || self.transfer_conflict_open
            || self.inline_edit_active
    }
}

/// Pure routing for the non-remote drawer shortcut: only exact Ctrl+J on
/// Home / Settings without an open layer resolves to the Transfer page, which
/// is then passed to `toggle_drawer_page` (closed opens, Log switches,
/// Transfer collapses).
fn non_remote_drawer_shortcut(
    screen: &Screen,
    key: &str,
    modifiers: &Modifiers,
    guards: NonRemoteShortcutGuards,
) -> Option<DrawerPage> {
    if !matches!(screen, Screen::Home | Screen::Settings) || guards.any_open() {
        return None;
    }
    let ctrl_only = modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function;
    (ctrl_only && key.eq_ignore_ascii_case("j")).then_some(DrawerPage::Transfer)
}

impl AppShell {
    /// Root key handler: Esc closes the top-most layer (menu → host-key →
    /// delete confirm → connection dialog), Enter is handled by inputs and
    /// the focused default buttons.
    pub(crate) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending_close_confirm.is_some() {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                self.cancel_close_confirm(cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.on_update_prompt_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        // On the settings tab, Tab / Shift+Tab move keyboard focus between the
        // focusable setting rows (GPUI tab stops).
        if matches!(self.active.ui.screen, Screen::Settings) && event.keystroke.key == "tab" {
            let modifiers = event.keystroke.modifiers;
            if !modifiers.control && !modifiers.alt && !modifiers.platform {
                if modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        if self.handle_new_menu_key(event, window, cx)
            || self.handle_toolbar_menu_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.on_tab_shortcut(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            self.handle_escape(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.on_remote_shortcut(event, window, cx)
            || self.on_non_remote_shortcut(event, window, cx)
        {
            cx.stop_propagation();
        }
    }

    /// Non-remote pages (Home / Settings) share the Ctrl+J drawer toggle from
    /// the Web shortcuts. Remote tabs and reconnect banners are handled by
    /// `ui/remote/mod.rs`; this returns `false` there so a key is never processed
    /// twice.
    fn on_non_remote_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.active.ui.screen, Screen::Home | Screen::Settings) {
            return false;
        }
        let focused_input = window
            .focused(cx)
            .is_some_and(|focused| !self.non_remote_shortcut_focus_allowed(&focused));
        let guards = NonRemoteShortcutGuards {
            input_focused: focused_input,
            menu_open: self.active.menu.is_some() || self.log_console.filter_menu_open,
            modal_open: self.active.dialog.is_some()
                || self.active.ui.host_key.is_some()
                || self.active.delete_confirm.is_some()
                || self.active.remote_delete.is_some()
                || self.active.paste_confirm.is_some(),
            font_picker_open: self.font_picker.is_some(),
            close_guard_open: self.pending_close_confirm.is_some(),
            transfer_conflict_open: self.active.transfer_snapshot.pending_conflict.is_some(),
            inline_edit_active: self.active.remote.inline_edit.is_some()
                || self.active.remote.pending_new_folder.is_some()
                || self.active.remote.pending_new_file.is_some()
                || self.active.remote_ui.inline_input.is_some()
                || self.active.remote_ui.path_editing,
        };
        let Some(page) = non_remote_drawer_shortcut(
            &self.active.ui.screen,
            &event.keystroke.key,
            &event.keystroke.modifiers,
            guards,
        ) else {
            return false;
        };
        self.toggle_drawer_page(page, window, cx);
        true
    }

    /// Only the root view, settings controls (navigation, switch rows and
    /// update actions) and the update prompt are non-text focus targets on
    /// Home / Settings; any other focused handle is treated as an input so
    /// Ctrl+J never steals typing (and update notices never appear while typing).
    pub(super) fn non_remote_shortcut_focus_allowed(&self, focused: &FocusHandle) -> bool {
        focused == &self.root_focus
            || focused == &self.settings_show_hidden_focus
            || focused == &self.settings_remember_focus
            || focused == &self.settings_remember_tabs_focus
            || focused == &self.settings_show_permission_focus
            || focused == &self.settings_show_whats_new_focus
            || focused == &self.settings_auto_check_focus
            || focused == &self.update_prompt_focus
            || self.settings_focus.contains(focused)
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel_active_conflict(cx) {
            return;
        }
        if self.font_picker.take().is_some() {
            cx.notify();
            return;
        }
        if self.log_console.filter_menu_open {
            self.log_console.filter_menu_open = false;
            cx.notify();
            return;
        }
        if self.active.menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.active.ui.host_key.is_some() {
            self.cancel_host_key(cx);
            return;
        }
        if self.active.delete_confirm.is_some() {
            self.cancel_delete(cx);
            return;
        }
        if self.active.remote_delete.is_some() {
            self.cancel_remote_delete(window, cx);
            return;
        }
        if self.active.paste_confirm.is_some() {
            self.cancel_paste(window, cx);
            return;
        }
        if self.active.dialog.is_some() {
            self.close_connect_dialog(cx);
            return;
        }
        if self.close_log_console(cx) {
            return;
        }
        self.remote_escape(window, cx);
    }
}

#[cfg(test)]
mod ui {
    use super::{NonRemoteShortcutGuards, non_remote_drawer_shortcut};
    use crate::config::{DrawerPage, ProfileId};
    use crate::ui::shell::state::{PendingRemote, RemoteSession, Screen};
    use gpui_kit::Modifiers;

    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }

    fn guards() -> NonRemoteShortcutGuards {
        NonRemoteShortcutGuards::default()
    }

    fn remote_screen() -> Screen {
        Screen::Remote(RemoteSession {
            profile_id: ProfileId::from("automation-connected"),
            display_name: "linux-lab".to_string(),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            home_dir: "/home/user".to_string(),
        })
    }

    fn pending_remote_screen() -> Screen {
        Screen::RemotePending(PendingRemote {
            profile_id: ProfileId::from("automation-connected"),
            display_name: "linux-lab".to_string(),
            endpoint: "192.0.2.10:22".to_string(),
        })
    }

    #[test]
    fn non_remote_ctrl_j_targets_transfer_drawer_on_home_and_settings() {
        for screen in [Screen::Home, Screen::Settings] {
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "j", &ctrl(), guards()),
                Some(DrawerPage::Transfer)
            );
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "J", &ctrl(), guards()),
                Some(DrawerPage::Transfer)
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_requires_exact_control_modifier() {
        let screens = [Screen::Home, Screen::Settings];
        let blocked_modifiers = [
            Modifiers::default(),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
            Modifiers {
                function: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                ..ctrl()
            },
            Modifiers {
                shift: true,
                ..ctrl()
            },
            Modifiers {
                platform: true,
                ..ctrl()
            },
            Modifiers {
                function: true,
                ..ctrl()
            },
            Modifiers::command(),
        ];
        for screen in &screens {
            for modifiers in &blocked_modifiers {
                assert_eq!(
                    non_remote_drawer_shortcut(screen, "j", modifiers, guards()),
                    None,
                    "{screen:?} {modifiers:?}"
                );
            }
            for key in ["k", "f", "enter", "escape"] {
                assert_eq!(
                    non_remote_drawer_shortcut(screen, key, &ctrl(), guards()),
                    None,
                    "Ctrl+{key} must not toggle the transfer drawer"
                );
            }
            assert_eq!(
                non_remote_drawer_shortcut(screen, "escape", &Modifiers::default(), guards()),
                None,
                "Esc stays available to the root escape handler"
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_is_ignored_on_remote_and_other_pages() {
        for screen in [remote_screen(), pending_remote_screen(), Screen::WhatsNew] {
            assert_eq!(
                non_remote_drawer_shortcut(&screen, "j", &ctrl(), guards()),
                None,
                "{screen:?}"
            );
        }
    }

    #[test]
    fn non_remote_ctrl_j_yields_to_inputs_menus_modals_and_protection() {
        let flags = [
            (
                "input",
                NonRemoteShortcutGuards {
                    input_focused: true,
                    ..guards()
                },
            ),
            (
                "menu",
                NonRemoteShortcutGuards {
                    menu_open: true,
                    ..guards()
                },
            ),
            (
                "modal",
                NonRemoteShortcutGuards {
                    modal_open: true,
                    ..guards()
                },
            ),
            (
                "font picker",
                NonRemoteShortcutGuards {
                    font_picker_open: true,
                    ..guards()
                },
            ),
            (
                "close guard",
                NonRemoteShortcutGuards {
                    close_guard_open: true,
                    ..guards()
                },
            ),
            (
                "transfer conflict",
                NonRemoteShortcutGuards {
                    transfer_conflict_open: true,
                    ..guards()
                },
            ),
            (
                "inline edit",
                NonRemoteShortcutGuards {
                    inline_edit_active: true,
                    ..guards()
                },
            ),
        ];
        for screen in [Screen::Home, Screen::Settings] {
            for (name, blocked) in flags {
                assert_eq!(
                    non_remote_drawer_shortcut(&screen, "j", &ctrl(), blocked),
                    None,
                    "{name} must keep Ctrl+J"
                );
            }
        }
    }
}
