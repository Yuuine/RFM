//! Unified close confirmation relay and disconnect lifecycle for tabs and windows.

use gpui_kit::*;

use super::AppShell;
use crate::ui::shell::state::Screen;
use crate::ui::shell::tabs::{TabId, tab_title};

/// What a pending close confirmation will do once accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseIntent {
    /// Close one tab (active or background).
    Tab(TabId),
    /// The tab selected at the time of the request.
    Disconnect(TabId),
    /// Close the application window (title-bar X / Alt+F4).
    Window,
    /// Installed build only: the installer will quit the whole application.
    InstallUpdate,
}

/// Pending confirmation before an action that ends running remote consoles
/// (and, for disconnects or updates, unfinished transfers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingCloseConfirm {
    pub(crate) intent: CloseIntent,
    /// Running remote consoles that will be ended.
    pub(crate) consoles: usize,
    /// Unfinished transfer tasks that will be stopped (disconnect or update).
    pub(crate) transfers: usize,
    /// Title of the tab being closed (`Tab` intent only).
    pub(crate) tab_title: Option<String>,
}

impl CloseIntent {
    /// One entry per tab, including the active tab exactly once.
    pub(crate) fn confirmation(
        self,
        activity: impl IntoIterator<Item = (TabId, usize, usize)>,
    ) -> Option<PendingCloseConfirm> {
        let mut consoles = 0;
        let mut transfers = 0;
        for (id, running, unfinished) in activity {
            if matches!(self, Self::Tab(target) | Self::Disconnect(target) if target != id) {
                continue;
            }
            consoles += running;
            if matches!(self, Self::Disconnect(_) | Self::InstallUpdate) {
                transfers += unfinished;
            }
        }
        (consoles != 0 || transfers != 0).then_some(PendingCloseConfirm {
            intent: self,
            consoles,
            transfers,
            tab_title: None,
        })
    }
}

impl AppShell {
    // -- unified close relay -------------------------------------------------

    /// A second request must never overwrite the action being confirmed.
    pub(crate) fn guard_close(&mut self, intent: CloseIntent, cx: &mut Context<Self>) -> bool {
        if self.pending_close_confirm.is_some() {
            return false;
        }
        let slots = std::iter::once(&self.active)
            .chain(self.tabs.iter().filter_map(|entry| entry.slot.as_ref()));
        let mut title = None;
        let activity = slots.map(|slot| {
            if intent == CloseIntent::Tab(slot.id) {
                title = Some(tab_title(&slot.ui));
            }
            let unfinished = if intent == CloseIntent::InstallUpdate
                || intent == CloseIntent::Disconnect(slot.id)
            {
                slot.transfer_snapshot
                    .tasks
                    .iter()
                    .filter(|task| !task.status.is_finished())
                    .count()
            } else {
                0
            };
            (slot.id, slot.ssh.active_console_count(), unfinished)
        });
        let Some(mut confirm) = intent.confirmation(activity) else {
            return true;
        };
        confirm.tab_title = title;
        self.pending_close_confirm = Some(confirm);
        self.close_confirm_focus_pending = true;
        cx.notify();
        false
    }

    /// Confirms the unified close confirmation: dispatches to the pending
    /// action (close tab / disconnect / close window / install update).
    pub(crate) fn confirm_close_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.pending_close_confirm.take() else {
            return;
        };
        self.close_confirm_focus_pending = false;
        match confirm.intent {
            CloseIntent::Tab(id) => self.close_tab_now(id, window, cx),
            CloseIntent::Disconnect(id) => {
                if self.active_tab == id {
                    self.disconnect_now(cx);
                }
            }
            CloseIntent::InstallUpdate => self.begin_update_install(cx),
            CloseIntent::Window => {
                self.disconnect_all();
                window.remove_window();
                return;
            }
        }
        cx.notify();
    }

    /// Dismisses the unified close confirmation without doing anything.
    pub(crate) fn cancel_close_confirm(&mut self, cx: &mut Context<Self>) {
        self.pending_close_confirm = None;
        self.close_confirm_focus_pending = false;
        self.active.remote_ui.focus_root_pending = true;
        cx.notify();
    }

    /// User disconnect (pill menu 断开连接 / reconnect banner 断开): asks for
    /// confirmation when the tab has unfinished transfer tasks or running
    /// remote consoles, then closes the session (stopping those tasks, keeping
    /// `.rfmpart` files and ending the tab's console windows).
    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.active.menu = None;
        let connected = matches!(self.active.ui.screen, Screen::Remote(_))
            || self.active.ui.pending.is_some()
            || self.active.ui.reconnect.is_some();
        if !connected {
            cx.notify();
            return;
        }
        if !self.guard_close(CloseIntent::Disconnect(self.active_tab), cx) {
            return;
        }
        self.disconnect_now(cx);
    }

    /// Actually sends the disconnect command (no confirmation).
    fn disconnect_now(&mut self, cx: &mut Context<Self>) {
        if matches!(self.active.ui.screen, Screen::Remote(_))
            || self.active.ui.pending.is_some()
            || self.active.ui.reconnect.is_some()
        {
            self.active.ssh.disconnect();
        }
        cx.notify();
    }

    /// Best-effort disconnect of every tab on exit (window close /
    /// `--exit-after-ms` / closing the last tab).
    pub(crate) fn disconnect_all(&mut self) {
        if matches!(self.active.ui.screen, Screen::Remote(_)) || self.active.ui.pending.is_some() {
            self.active.ssh.disconnect();
        }
        for entry in &self.tabs {
            if let Some(slot) = &entry.slot
                && (matches!(slot.ui.screen, Screen::Remote(_)) || slot.ui.pending.is_some())
            {
                slot.ssh.disconnect();
            }
        }
    }

    /// Best-effort disconnect on exit (window close / `--exit-after-ms`).
    pub(super) fn disconnect_for_exit(&mut self) {
        self.disconnect_all();
    }
}
