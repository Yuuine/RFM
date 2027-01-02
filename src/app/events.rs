//! Engine and file-operation event polling for the active and background tabs.

use std::time::Instant;

use gpui_kit::*;

use super::AppShell;
use crate::transfer::TransferEvent;
use crate::ui::shell::state::Screen;
use crate::ui::shell::tabs::TabId;

impl AppShell {
    // -- engine events -----------------------------------------------------

    /// Drains queued engine / file-operation events for every tab, expires
    /// toasts and updates the delayed loading indicator (poll timer).
    pub(super) fn poll_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        let active_id = self.active_tab;
        let ids: Vec<TabId> = self.tabs.iter().map(|entry| entry.id).collect();
        for id in ids {
            if id == active_id {
                changed |= self.drain_active_engine(window, cx);
                continue;
            }
            let Some(index) = self.tabs.iter().position(|entry| entry.id == id) else {
                continue;
            };
            let Some(mut slot) = self.tabs[index].slot.take() else {
                continue;
            };
            std::mem::swap(&mut self.active, &mut slot);
            self.background_poll = true;
            let tab_changed = self.drain_active_engine(window, cx);
            self.background_poll = false;
            std::mem::swap(&mut self.active, &mut slot);
            self.tabs[index].slot = Some(slot);
            changed |= tab_changed;
        }
        if self.toasts.expire(Instant::now()) {
            changed = true;
        }
        if self
            .active
            .remote_ui
            .tick_loading_indicator(&self.active.remote)
        {
            changed = true;
        }
        if self.poll_logs(cx) && self.log_console.open {
            changed = true;
        }
        if self.poll_update(window, cx) {
            changed = true;
        }
        let countdown =
            self.active
                .ui
                .reconnect
                .as_ref()
                .and_then(|snapshot| match snapshot.phase {
                    crate::ssh::ReconnectPhase::Waiting { next_retry_at } => {
                        Some(crate::ui::connection::state::reconnect_remaining_secs(
                            next_retry_at,
                            Instant::now(),
                        ))
                    }
                    crate::ssh::ReconnectPhase::Attempting => None,
                });
        if self.last_reconnect_countdown != countdown {
            if countdown.is_some() || self.last_reconnect_countdown.is_some() {
                changed = true;
            }
            self.last_reconnect_countdown = countdown;
        }
        if changed {
            cx.notify();
        }
    }

    /// Drains the SSH/SFTP events of the slot currently in `self.active`.
    fn drain_active_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        while let Some(event) = self.active.ssh.try_recv_event() {
            changed = true;
            self.handle_ssh_event(event, window, cx);
        }
        while let Some(event) = self.active.fs.try_recv_event() {
            changed = true;
            self.handle_fs_event(event, window, cx);
        }
        while let Some(event) = self.active.transfer.try_recv_event() {
            changed = true;
            match event {
                TransferEvent::Snapshot(snapshot) => {
                    if !self.demo_transfer_locked {
                        self.active.transfer_snapshot = snapshot;
                    }
                }
                TransferEvent::UploadCompleted { remote_dir } => {
                    if matches!(self.active.ui.screen, Screen::Remote(_))
                        && self.active.remote.path == remote_dir
                    {
                        self.request_refresh(cx);
                    }
                }
            }
        }
        if self
            .active
            .remote_ui
            .tick_loading_indicator(&self.active.remote)
        {
            changed = true;
        }
        changed
    }
}
