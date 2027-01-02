//! Connection profile actions and SSH/SFTP engine-event folding.

use std::time::{Duration, Instant};

use gpui_kit::*;

use super::AppShell;
use crate::config::{Profile, ProfileId, format_endpoint};
use crate::logging::{LogLevel, raw_event};
use crate::ssh::{
    ConnectCredential, ConnectRequest, ConnectionState, DisconnectReason, Event, HostKeyDecision,
};
use crate::ui::connection::dialog::DialogMode;
use crate::ui::connection::state::{
    ConnectSource, HomeConnectAction, UiSignal, home_connect_action, should_reopen_connect_dialog,
};
use crate::ui::shell::notifications::ToastKind;

impl AppShell {
    /// Folds one engine event into the UI state and applies the side effects
    /// (dialogs, toasts, `last_used_at`, screen switches).
    pub(crate) fn handle_ssh_event(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_prompt = matches!(event, Event::HostKeyPrompt(_));
        let was_reconnecting = self.active.ui.state == ConnectionState::Reconnecting;
        match &event {
            Event::Reconnect(_) => {
                if !was_reconnecting {
                    self.active.transfer.session_lost();
                }
            }
            Event::Disconnected(info) => {
                if was_reconnecting || !info.reason.is_unexpected() {
                    self.active.transfer.session_closed();
                } else {
                    self.active.transfer.session_lost();
                }
            }
            _ => {}
        }
        let signals = self.active.ui.on_event(&event);
        if let Event::ConsoleFailed(failure) = &event {
            self.toasts.push(
                ToastKind::Error,
                format!(
                    "无法打开远程终端「{}」：{}",
                    failure.title,
                    failure.error.user_message()
                ),
                Instant::now(),
            );
        }
        if is_prompt && self.active.ui.host_key.is_some() {
            self.active.hostkey_focus_pending = true;
        }
        for signal in signals {
            match signal {
                UiSignal::Connected(session) => {
                    self.active.follow_connecting = false;
                    if let Some(receiver) =
                        self.active.ssh.open_transfer_sftp(Duration::from_secs(10))
                    {
                        self.active
                            .transfer
                            .open_channel(session.profile_id.clone(), receiver);
                    }
                    // Remember the most recently connected profile for the
                    // home-list highlight (never auto-connected at startup).
                    let profile_id = session.profile_id.as_str().to_string();
                    let _ = self.settings.update(|settings| {
                        settings.last_profile_id = Some(profile_id);
                    });
                    // US-101: remember when the profile was last connected.
                    if self.store.get(&session.profile_id).is_some()
                        && let Err(error) = self.store.record_last_used(&session.profile_id)
                    {
                        self.toasts.push(
                            ToastKind::Error,
                            format!("无法更新上次连接时间：{}", error.user_message()),
                            Instant::now(),
                        );
                    }
                    self.active.dialog = None;
                    self.active.dialog_subscriptions.clear();
                    self.active.dialog_focus_pending = false;
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.begin_remote_session(&session, window, cx);
                }
                UiSignal::ConnectFailed { failure, source } => {
                    self.active.follow_connecting = false;
                    if should_reopen_connect_dialog(source, &failure.error) {
                        // A home attempt failed because a secret is missing or
                        // unusable (encrypted key without passphrase, stale
                        // passphrase, vanished saved credential): open the
                        // prefilled dialog with the reason in its banner. The
                        // open happens on the next render, which has a Window.
                        self.active.pending_connect_dialog =
                            Some((failure.profile_id.clone(), failure.user_message()));
                    } else {
                        match source {
                            ConnectSource::Dialog => {
                                // Stay in the dialog with every input preserved.
                                if let Some(dialog) = self.active.dialog.as_mut() {
                                    dialog.connecting = false;
                                    dialog.form_error = Some(failure.user_message());
                                } else {
                                    // The dialog was closed by switching tabs;
                                    // report the failure globally.
                                    self.toasts.push(
                                        ToastKind::Error,
                                        failure.user_message(),
                                        Instant::now(),
                                    );
                                }
                            }
                            ConnectSource::Home => {
                                self.toasts.push(
                                    ToastKind::Error,
                                    failure.user_message(),
                                    Instant::now(),
                                );
                            }
                        }
                    }
                }
                UiSignal::Disconnected { info } => {
                    self.active.follow_connecting = false;
                    // Passive end of a live session: back to home + reason.
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.end_remote_session(window, cx);
                    let kind = match &info.reason {
                        DisconnectReason::UserRequested
                        | DisconnectReason::ReplacedByNewConnection => ToastKind::Info,
                        DisconnectReason::Transport(_) => ToastKind::Error,
                        DisconnectReason::KeepaliveTimeout | DisconnectReason::Remote { .. } => {
                            ToastKind::Warning
                        }
                    };
                    self.toasts
                        .push(kind, info.reason.user_message(), Instant::now());
                }
                UiSignal::ReconnectStarted(_snapshot) => {
                    self.active.follow_connecting = false;
                    self.suspend_remote_session_for_reconnect(cx);
                }
                UiSignal::Reconnected(session) => {
                    self.active.follow_connecting = false;
                    if let Some(receiver) =
                        self.active.ssh.open_transfer_sftp(Duration::from_secs(10))
                    {
                        self.active
                            .transfer
                            .open_channel(session.profile_id.clone(), receiver);
                    }
                    self.active.dialog = None;
                    self.active.dialog_subscriptions.clear();
                    self.active.dialog_focus_pending = false;
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.restore_remote_session_after_reconnect(&session, window, cx);
                }
                UiSignal::ReconnectFailed { failure } => {
                    self.active.follow_connecting = false;
                    self.active.transfer.session_closed();
                    self.active.menu = None;
                    self.active.delete_confirm = None;
                    self.active.delete_focus_pending = false;
                    self.end_remote_session(window, cx);
                    let message = failure.user_message();
                    if should_reopen_connect_dialog(ConnectSource::Home, &failure.error) {
                        self.active.pending_connect_dialog =
                            Some((failure.profile_id.clone(), message));
                    } else {
                        self.toasts.push(ToastKind::Error, message, Instant::now());
                    }
                }
            }
        }
        self.schedule_tabs_save(cx);
        cx.notify();
    }

    // -- connection actions -------------------------------------------------

    /// Home "连接" / double-click / menu: connect directly when the matching
    /// secret is saved (`Saved`), try private keys without a saved passphrase
    /// directly (`PrivateKey { passphrase: None }`), and only open the
    /// prefilled dialog when a password is missing.
    pub(crate) fn connect_profile(
        &mut self,
        id: ProfileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.pending.is_some() {
            return;
        }
        let Some(profile) = self.store.get(&id).cloned() else {
            return;
        };
        self.active.menu = None;
        let action = home_connect_action(
            &profile,
            self.store.has_saved_password(&id),
            self.store.has_saved_passphrase(&id),
        );
        match action.direct_credential() {
            Some(credential) => {
                self.begin_connect(&profile, credential, ConnectSource::Home, cx);
            }
            None => {
                debug_assert_eq!(action, HomeConnectAction::OpenDialog);
                self.open_connect_dialog(DialogMode::Connect, Some(id), window, cx);
            }
        }
        cx.notify();
    }

    /// Marks the attempt in the UI state and hands it to the engine.
    pub(crate) fn begin_connect(
        &mut self,
        profile: &Profile,
        credential: ConnectCredential,
        source: ConnectSource,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .active
            .ui
            .start_attempt(profile, profile.display_name(), source)
        {
            return false;
        }
        let request = ConnectRequest::from_profile(profile, credential);
        if !self.active.ssh.connect(request) {
            self.active.ui.cancel_pending();
            let message = "无法启动连接：连接引擎不可用".to_string();
            self.log_event(
                LogLevel::Error,
                "ssh",
                raw_event(
                    "failed",
                    &[
                        ("host", &format_endpoint(&profile.host, profile.port)),
                        ("stage", "preparing"),
                        ("kind", "engine_unavailable"),
                    ],
                ),
            );
            match source {
                ConnectSource::Home => {
                    self.toasts.push(ToastKind::Error, message, Instant::now());
                }
                ConnectSource::Dialog => {
                    if let Some(dialog) = self.active.dialog.as_mut() {
                        dialog.connecting = false;
                        dialog.form_error = Some(message);
                    }
                }
            }
            cx.notify();
            return false;
        }
        cx.notify();
        true
    }

    /// Alias used by the dialog (same behaviour as [`Self::begin_connect`]).
    pub(crate) fn start_connect(
        &mut self,
        profile: &Profile,
        credential: ConnectCredential,
        source: ConnectSource,
        cx: &mut Context<Self>,
    ) -> bool {
        self.begin_connect(profile, credential, source, cx)
    }

    /// Answers the open host-key prompt and forwards the decision to the
    /// engine.
    pub(crate) fn answer_host_key(&mut self, decision: HostKeyDecision, cx: &mut Context<Self>) {
        if self.active.ui.answer_host_key(decision) {
            self.active.ssh.respond_host_key(decision);
            self.active.hostkey_focus_pending = false;
            cx.notify();
        }
    }
}
