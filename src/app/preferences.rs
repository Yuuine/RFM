//! Persisted preference and pinned-path actions for [`AppShell`].

use std::time::Instant;

use gpui_kit::*;

use super::AppShell;
use crate::config::ListDensity;
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;

impl AppShell {
    /// Turns "记住打开的标签页" on or off. Turning it on captures the current
    /// tab list immediately; turning it off clears the persisted `tabs`.
    pub(crate) fn toggle_remember_tabs(&mut self, cx: &mut Context<Self>) {
        let remember = !self.settings.settings().remember_tabs;
        if !remember {
            self.tabs_save_task = None;
        }
        let snapshot = remember.then(|| self.capture_saved_tabs());
        if let Err(error) = self.settings.update(|settings| {
            settings.remember_tabs = remember;
            settings.tabs = snapshot;
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Whether `path` is pinned for the active remote session's profile.
    pub(crate) fn is_pinned_remote_path(&self, path: &str) -> bool {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return false;
        };
        self.settings
            .settings()
            .pinned_paths
            .iter()
            .any(|entry| entry.profile_id == session.profile_id.as_str() && entry.path == path)
    }

    /// Pins or unpins a remote folder in the sidebar 快捷访问 section.
    pub(crate) fn toggle_pinned_remote_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        let mut path = path.trim().to_string();
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_string();
        }
        if !path.starts_with('/') {
            return;
        }
        let pinned = self
            .settings
            .settings()
            .pinned_paths
            .iter()
            .any(|entry| entry.profile_id == profile_id && entry.path == path);
        let result = self.settings.update(|settings| {
            if pinned {
                settings
                    .pinned_paths
                    .retain(|entry| !(entry.profile_id == profile_id && entry.path == path));
            } else {
                settings.pinned_paths.push(crate::config::PinnedRemotePath {
                    profile_id: profile_id.clone(),
                    path: path.clone(),
                });
            }
        });
        match result {
            Ok(()) => {
                let message = if pinned {
                    "已取消固定到快捷访问"
                } else {
                    "已固定到快捷访问"
                };
                self.toasts.push(
                    if pinned {
                        ToastKind::Info
                    } else {
                        ToastKind::Success
                    },
                    message,
                    Instant::now(),
                );
            }
            Err(error) => {
                self.toasts.push(
                    ToastKind::Warning,
                    format!("无法保存设置：{}", error.user_message()),
                    Instant::now(),
                );
            }
        }
        cx.notify();
    }

    /// Removes a pinned folder from the active profile's 快捷访问 list.
    pub(crate) fn remove_pinned_remote_path(&mut self, path: &str, cx: &mut Context<Self>) {
        let Screen::Remote(session) = &self.active.ui.screen else {
            return;
        };
        let profile_id = session.profile_id.as_str().to_string();
        let mut path = path.trim().to_string();
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_string();
        }
        if let Err(error) = self.settings.update(|settings| {
            settings
                .pinned_paths
                .retain(|entry| !(entry.profile_id == profile_id && entry.path == path));
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        } else {
            self.toasts.push(
                ToastKind::Info,
                "已取消固定到快捷访问".to_string(),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Changes the persisted UI font level (1..=5) and applies it live.
    pub(crate) fn set_font_level(&mut self, level: u8, cx: &mut Context<Self>) {
        let level = crate::config::clamp_font_level(level);
        if self.settings.settings().font_level == level {
            return;
        }
        if let Err(error) = self.settings.update(|settings| settings.font_level = level) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
            return;
        }
        crate::ui::style::font_scale::set_level(level);
        crate::theme::apply_font_scale(cx);
        cx.notify();
    }

    /// Shows or hides the 权限 column in the remote file list.
    pub(crate) fn toggle_show_permission_column(&mut self, cx: &mut Context<Self>) {
        let show = !self.settings.settings().show_permission_column;
        if let Err(error) = self
            .settings
            .update(|settings| settings.show_permission_column = show)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Switches the 权限 column between symbolic rwx and numeric octal.
    pub(crate) fn set_permission_format(
        &mut self,
        format: crate::config::PermissionFormat,
        cx: &mut Context<Self>,
    ) {
        if self.settings.settings().permission_format == format {
            return;
        }
        if let Err(error) = self
            .settings
            .update(|settings| settings.permission_format = format)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Changes the remote list row density, persists it immediately and
    /// repaints so the visible list refreshes at once.
    pub(crate) fn set_list_density(&mut self, density: ListDensity, cx: &mut Context<Self>) {
        let previous = self.settings.settings().list_density;
        if previous != density
            && let Err(error) = self
                .settings
                .update(|settings| settings.list_density = density)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        // `SettingsStore::update` only installs the new value after a
        // successful write, so anchor scrolling against the actual value.
        let applied = self.settings.settings().list_density;
        if applied != previous {
            self.remap_remote_scrolls_for_density(previous.row_height(), applied.row_height());
        }
        cx.notify();
    }

    /// Toggles the persisted "show what's new after update" preference.
    pub(crate) fn toggle_show_whats_new(&mut self, cx: &mut Context<Self>) {
        let show = !self.settings.settings().show_whats_new;
        if let Err(error) = self
            .settings
            .update(|settings| settings.show_whats_new = show)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }
}
