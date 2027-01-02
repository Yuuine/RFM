//! New / edit connection dialog (designs 05a and 05b).
//!
//! A 560 px modal card inside the main window:
//!
//! * 05a (password auth, 560×500): 名称 / 主机 + 端口 / 用户名 / 认证方式 /
//!   密码 + 记住密码;
//! * 05b (private-key auth, 560×590): 私钥文件 + 浏览… / 口令 + 记住口令 /
//!   helper text.
//!
//! Validation is in place (Chinese messages from
//! [`ProfileDraft::validate`] under each field; a missing password appears
//! under the password row). "保存并连接" creates or updates the profile,
//! syncs the credential store (`remember_*` flags; switching auth deletes the
//! other secret kind) and starts the connection. Connection failures stay in
//! the dialog as a banner while every input is preserved for a retry; the
//! dialog keeps editing the same profile after the first save.
//!
//! The private-key "浏览…" button uses rfd 0.18 on a background thread with
//! the result polled on the UI thread (Spike S-4): never call the
//! blocking picker on the GPUI thread and never block on the channel.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::{AuthMethodKind, ProfileDraft, ProfileId, SecretInput, ValidationErrors};
use crate::ssh::ConnectCredential;
use crate::ui::components::{
    BtnKind, btn, btn_disabled, checkbox, icon_btn, modal_layer, radio, spinner,
};
use crate::ui::connection::state::{ConnectSource, resolve_dialog_credential};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// How the dialog was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogMode {
    /// "新建连接" → create a profile.
    New,
    /// "编辑连接" → update an existing profile.
    Edit,
    /// Home "连接" without a saved secret → prefilled edit that connects on save.
    Connect,
}

/// Which dialog input emitted an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogField {
    /// 名称.
    Name,
    /// 主机.
    Host,
    /// 端口.
    Port,
    /// 用户名.
    Username,
    /// 私钥文件.
    KeyPath,
    /// 密码.
    Password,
    /// 口令 (private-key passphrase).
    Passphrase,
}

/// State of the open connection dialog. Input entities live in `AppShell`
/// (`AppShell::dialog`); all fields are `pub(crate)` so the controller can
/// prefill automation scenarios.
pub(crate) struct ConnectDialog {
    /// New / edit / connect-on-save.
    pub(crate) mode: DialogMode,
    /// Profile being edited (set after the first save for a new dialog).
    pub(crate) profile_id: Option<ProfileId>,
    /// 名称.
    pub(crate) name: Entity<InputState>,
    /// 主机.
    pub(crate) host: Entity<InputState>,
    /// 端口.
    pub(crate) port: Entity<InputState>,
    /// 用户名.
    pub(crate) username: Entity<InputState>,
    /// 私钥文件路径.
    pub(crate) key_path: Entity<InputState>,
    /// 密码 (masked).
    pub(crate) password: Entity<InputState>,
    /// 口令 (masked).
    pub(crate) passphrase: Entity<InputState>,
    /// Selected authentication method.
    pub(crate) auth_method: AuthMethodKind,
    /// 记住密码 checkbox.
    pub(crate) remember_password: bool,
    /// 记住口令 checkbox.
    pub(crate) remember_passphrase: bool,
    /// Password visibility toggle (eye).
    pub(crate) password_visible: bool,
    /// Passphrase visibility toggle (eye).
    pub(crate) passphrase_visible: bool,
    /// A password is already stored in the credential store for this profile.
    pub(crate) saved_password: bool,
    /// A passphrase is already stored in the credential store for this profile.
    pub(crate) saved_passphrase: bool,
    /// Field errors from `ProfileDraft::validate`.
    pub(crate) errors: ValidationErrors,
    /// Credential error under the password / passphrase field.
    pub(crate) password_error: Option<String>,
    /// Connection / store failure banner.
    pub(crate) form_error: Option<String>,
    /// A connection attempt started from this dialog is in flight.
    pub(crate) connecting: bool,
    /// The native private-key picker is open (rfd background thread).
    pub(crate) file_dialog_pending: bool,
}

impl ConnectDialog {
    /// Current form values as a [`ProfileDraft`].
    pub(crate) fn draft(&self, cx: &App) -> ProfileDraft {
        ProfileDraft {
            name: self.name.read(cx).value().to_string(),
            host: self.host.read(cx).value().to_string(),
            port: self.port.read(cx).value().to_string(),
            username: self.username.read(cx).value().to_string(),
            auth_method: self.auth_method,
            key_path: self.key_path.read(cx).value().to_string(),
            remember_password: self.remember_password
                && self.auth_method == AuthMethodKind::Password,
            remember_passphrase: self.remember_passphrase
                && self.auth_method == AuthMethodKind::PrivateKey,
        }
    }
}

fn password_placeholder(saved: bool) -> &'static str {
    if saved {
        "已保存（留空则不修改）"
    } else {
        "请输入密码"
    }
}

fn passphrase_placeholder(saved: bool) -> &'static str {
    if saved {
        "已保存（留空则不修改）"
    } else {
        "私钥口令（无口令可留空）"
    }
}

/// Creates one single-line IME-capable input (GPUI Kit `InputState`).
fn dialog_input(
    window: &mut Window,
    cx: &mut Context<AppShell>,
    value: &str,
    placeholder: &str,
    masked: bool,
) -> Entity<InputState> {
    let value: SharedString = value.to_string().into();
    let placeholder: SharedString = placeholder.to_string().into();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
            .masked(masked)
    })
}

impl AppShell {
    /// Opens the modal for a new profile, an existing profile (edit) or a
    /// prefilled connect-on-save (home "连接" without a saved secret).
    pub(crate) fn open_connect_dialog(
        &mut self,
        mode: DialogMode,
        profile_id: Option<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = match mode {
            DialogMode::New => None,
            DialogMode::Edit | DialogMode::Connect => {
                match profile_id
                    .as_ref()
                    .and_then(|id| self.store.get(id))
                    .cloned()
                {
                    Some(profile) => Some(profile),
                    None => return,
                }
            }
        };

        // Replace any previous dialog (and its input subscriptions).
        self.active.dialog = None;
        self.active.dialog_subscriptions.clear();
        self.active.menu = None;

        let mut draft = profile
            .as_ref()
            .map(ProfileDraft::from_profile)
            .unwrap_or_default();
        // Design 05a: "记住密码" is checked by default for a new profile.
        if mode == DialogMode::New {
            draft.remember_password = true;
        }
        let saved_password = profile
            .as_ref()
            .is_some_and(|profile| self.store.has_saved_password(&profile.id));
        let saved_passphrase = profile
            .as_ref()
            .is_some_and(|profile| self.store.has_saved_passphrase(&profile.id));

        let name = dialog_input(
            window,
            cx,
            &draft.name,
            "可选，用于在列表中区分不同连接",
            false,
        );
        let host = dialog_input(
            window,
            cx,
            &draft.host,
            "例如：192.0.2.10 或 server.example.com",
            false,
        );
        let port = dialog_input(window, cx, &draft.port, "22", false);
        let username = dialog_input(window, cx, &draft.username, "例如：user", false);
        let key_path = dialog_input(
            window,
            cx,
            &draft.key_path,
            r"例如：C:\Users\user\.ssh\id_ed25519",
            false,
        );
        let password = dialog_input(window, cx, "", password_placeholder(saved_password), true);
        let passphrase = dialog_input(
            window,
            cx,
            "",
            passphrase_placeholder(saved_passphrase),
            true,
        );

        let subscriptions = vec![
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Name, event, window, cx)
            }),
            cx.subscribe_in(&host, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Host, event, window, cx)
            }),
            cx.subscribe_in(&port, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Port, event, window, cx)
            }),
            cx.subscribe_in(&username, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Username, event, window, cx)
            }),
            cx.subscribe_in(&key_path, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::KeyPath, event, window, cx)
            }),
            cx.subscribe_in(&password, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Password, event, window, cx)
            }),
            cx.subscribe_in(&passphrase, window, |this, _, event, window, cx| {
                this.on_dialog_input_event(DialogField::Passphrase, event, window, cx)
            }),
        ];

        self.active.dialog = Some(ConnectDialog {
            mode,
            profile_id: profile.as_ref().map(|profile| profile.id.clone()),
            name,
            host,
            port,
            username,
            key_path,
            password,
            passphrase,
            auth_method: draft.auth_method,
            remember_password: draft.remember_password,
            remember_passphrase: draft.remember_passphrase,
            password_visible: false,
            passphrase_visible: false,
            saved_password,
            saved_passphrase,
            errors: ValidationErrors::default(),
            password_error: None,
            form_error: None,
            connecting: false,
            file_dialog_pending: false,
        });
        self.active.dialog_subscriptions = subscriptions;
        self.active.dialog_focus_pending = true;
        cx.notify();
    }

    /// Closes the dialog; cancelling while a dialog-originated attempt is in
    /// flight aborts that attempt (the late `ConnectFailed(Cancelled)` is
    /// ignored because the pending attempt is dropped first).
    pub(crate) fn close_connect_dialog(&mut self, cx: &mut Context<Self>) {
        let was_connecting = self
            .active
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.connecting);
        self.active.dialog = None;
        self.active.dialog_subscriptions.clear();
        self.active.dialog_focus_pending = false;
        if was_connecting
            && matches!(
                self.active
                    .ui
                    .pending
                    .as_ref()
                    .map(|pending| pending.source),
                Some(ConnectSource::Dialog)
            )
        {
            self.active.ui.cancel_pending();
            self.active.ssh.disconnect();
        }
        cx.notify();
    }

    /// Input events: Enter submits; editing a field clears its error.
    pub(crate) fn on_dialog_input_event(
        &mut self,
        field: DialogField,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let Some(dialog) = self.active.dialog.as_mut() else {
                    return;
                };
                match field {
                    DialogField::Host => dialog.errors.host = None,
                    DialogField::Port => dialog.errors.port = None,
                    DialogField::Username => dialog.errors.username = None,
                    DialogField::KeyPath => dialog.errors.key_path = None,
                    DialogField::Password | DialogField::Passphrase => dialog.password_error = None,
                    DialogField::Name => {}
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.submit_dialog(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    /// Switches 密码 / 私钥. The other kind's saved secret is removed by
    /// `sync_credentials` when the form is saved.
    pub(crate) fn set_dialog_auth(&mut self, method: AuthMethodKind, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_mut() else {
            return;
        };
        if dialog.connecting || dialog.file_dialog_pending || dialog.auth_method == method {
            return;
        }
        dialog.auth_method = method;
        dialog.errors = ValidationErrors::default();
        dialog.password_error = None;
        dialog.form_error = None;
        cx.notify();
    }

    /// Toggles 记住密码.
    pub(crate) fn toggle_dialog_remember_password(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_mut() else {
            return;
        };
        if dialog.connecting || dialog.file_dialog_pending {
            return;
        }
        dialog.remember_password = !dialog.remember_password;
        cx.notify();
    }

    /// Toggles 记住口令.
    pub(crate) fn toggle_dialog_remember_passphrase(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_mut() else {
            return;
        };
        if dialog.connecting || dialog.file_dialog_pending {
            return;
        }
        dialog.remember_passphrase = !dialog.remember_passphrase;
        cx.notify();
    }

    /// Eye button: flips masking on the password (`password = true`) or the
    /// passphrase input.
    pub(crate) fn toggle_dialog_secret(
        &mut self,
        password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.active.dialog.as_mut() else {
            return;
        };
        if dialog.connecting {
            return;
        }
        if password {
            dialog.password_visible = !dialog.password_visible;
            let visible = dialog.password_visible;
            dialog
                .password
                .update(cx, |state, cx| state.set_masked(!visible, window, cx));
        } else {
            dialog.passphrase_visible = !dialog.passphrase_visible;
            let visible = dialog.passphrase_visible;
            dialog
                .passphrase
                .update(cx, |state, cx| state.set_masked(!visible, window, cx));
        }
        cx.notify();
    }

    /// 浏览…: native file picker on a background thread.
    pub(crate) fn browse_private_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_ref() else {
            return;
        };
        if dialog.connecting || dialog.file_dialog_pending {
            return;
        }
        let current = dialog.key_path.read(cx).value().to_string();
        let mut file_dialog = rfd::FileDialog::new()
            .set_title("选择私钥文件")
            .set_parent(&*window);
        if let Some(dir) = initial_key_dir(&current) {
            file_dialog = file_dialog.set_directory(dir);
        }

        let (tx, rx) = mpsc::channel::<Option<PathBuf>>();
        let spawned = std::thread::Builder::new()
            .name("rfm-rfd".into())
            .spawn(move || {
                let picked = file_dialog.pick_file();
                let _ = tx.send(picked);
            });
        if let Err(error) = spawned {
            if let Some(dialog) = self.active.dialog.as_mut() {
                dialog.form_error = Some(format!("无法打开文件选择对话框：{error}"));
            }
            cx.notify();
            return;
        }
        if let Some(dialog) = self.active.dialog.as_mut() {
            dialog.file_dialog_pending = true;
        }
        cx.notify();

        let view = cx.entity();
        let tab_id = self.active.id;
        cx.spawn_in(window, async move |_this, cx| {
            loop {
                match rx.try_recv() {
                    Ok(picked) => {
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active.id != tab_id {
                                    return;
                                }
                                let Some(dialog) = this.active.dialog.as_mut() else {
                                    return;
                                };
                                if !dialog.file_dialog_pending {
                                    // A picker from a dialog that was closed
                                    // by switching tabs: ignore its result.
                                    return;
                                }
                                dialog.file_dialog_pending = false;
                                if let Some(path) = picked {
                                    dialog.errors.key_path = None;
                                    dialog.form_error = None;
                                    let text = path.display().to_string();
                                    dialog
                                        .key_path
                                        .update(cx, |state, cx| state.set_value(text, window, cx));
                                }
                                cx.notify();
                            });
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = cx.update(|_window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active.id == tab_id
                                    && let Some(dialog) = this.active.dialog.as_mut()
                                {
                                    dialog.file_dialog_pending = false;
                                    cx.notify();
                                }
                            });
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// Runs field validation without saving (used by the automation scenario
    /// that shows the in-place error state).
    pub(crate) fn apply_dialog_validation(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_ref() else {
            return;
        };
        let errors = dialog.draft(cx).validate().err().unwrap_or_default();
        if let Some(dialog) = self.active.dialog.as_mut() {
            dialog.errors = errors;
            dialog.password_error = None;
        }
        cx.notify();
    }

    /// "保存并连接" / Enter: validate → persist profile → sync credentials →
    /// connect. Any failure stays in the dialog with inputs preserved.
    pub(crate) fn submit_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.active.dialog.as_ref() else {
            return;
        };
        if dialog.connecting || dialog.file_dialog_pending || self.active.ui.pending.is_some() {
            return;
        }
        let draft = dialog.draft(cx);
        let password = dialog.password.read(cx).value().to_string();
        let passphrase = dialog.passphrase.read(cx).value().to_string();
        let mode = dialog.mode;
        let profile_id = dialog.profile_id.clone();
        let has_saved = match draft.auth_method {
            AuthMethodKind::Password => dialog.saved_password,
            AuthMethodKind::PrivateKey => dialog.saved_passphrase,
        };
        let kind = draft.auth_method;

        // 1. Field validation (Chinese messages under each field).
        let validated = match draft.validate() {
            Ok(validated) => validated,
            Err(errors) => {
                if let Some(dialog) = self.active.dialog.as_mut() {
                    dialog.errors = errors;
                    dialog.password_error = None;
                    dialog.form_error = None;
                }
                cx.notify();
                return;
            }
        };

        // 2. Credential decision before any write: a missing password must
        // not create a profile.
        let (secret, remember) = match kind {
            AuthMethodKind::Password => (password.as_str(), validated.remember_password),
            AuthMethodKind::PrivateKey => (passphrase.as_str(), validated.remember_passphrase),
        };
        let credential: ConnectCredential =
            match resolve_dialog_credential(kind, secret, remember, has_saved) {
                Ok(credential) => credential,
                Err(message) => {
                    if let Some(dialog) = self.active.dialog.as_mut() {
                        dialog.errors = ValidationErrors::default();
                        dialog.password_error = Some(message.to_string());
                        dialog.form_error = None;
                    }
                    cx.notify();
                    return;
                }
            };

        // 3. Create or update the profile (a new dialog edits the new profile
        // from the second submit on, so a retry never duplicates it).
        let existing = profile_id
            .as_ref()
            .filter(|id| self.store.get(id).is_some())
            .cloned();
        let stored = match existing {
            Some(profile_id) => self.store.update(&profile_id, validated),
            None => self.store.create(validated),
        };
        let profile = match stored {
            Ok(profile) => profile,
            Err(error) => {
                if let Some(dialog) = self.active.dialog.as_mut() {
                    dialog.errors = ValidationErrors::default();
                    dialog.password_error = None;
                    dialog.form_error = Some(error.user_message());
                }
                cx.notify();
                return;
            }
        };

        // 4. Sync the credential store (also deletes the other secret kind
        // when the auth method changed). A keyring failure is reported as a
        // toast and does not block connecting with the typed credential.
        let secrets = SecretInput {
            password: if kind == AuthMethodKind::Password && !password.is_empty() {
                Some(password)
            } else {
                None
            },
            passphrase: if kind == AuthMethodKind::PrivateKey && !passphrase.is_empty() {
                Some(passphrase)
            } else {
                None
            },
        };
        if let Err(error) = self.store.sync_credentials(&profile, &secrets) {
            self.toasts.push(
                ToastKind::Error,
                error.user_message().to_string(),
                Instant::now(),
            );
        }

        // 5. The dialog now edits the saved profile; keep every typed value.
        let saved_password = self.store.has_saved_password(&profile.id);
        let saved_passphrase = self.store.has_saved_passphrase(&profile.id);
        if let Some(dialog) = self.active.dialog.as_mut() {
            dialog.mode = match mode {
                DialogMode::New => DialogMode::Edit,
                other => other,
            };
            dialog.profile_id = Some(profile.id.clone());
            dialog.errors = ValidationErrors::default();
            dialog.password_error = None;
            dialog.form_error = None;
            dialog.saved_password = saved_password;
            dialog.saved_passphrase = saved_passphrase;
            dialog.connecting = true;
            let password_hint = password_placeholder(saved_password);
            let passphrase_hint = passphrase_placeholder(saved_passphrase);
            dialog.password.update(cx, |state, cx| {
                state.set_placeholder(password_hint, window, cx)
            });
            dialog.passphrase.update(cx, |state, cx| {
                state.set_placeholder(passphrase_hint, window, cx)
            });
        }

        // 6. Connect; failures arrive through `handle_ssh_event` and stay in
        // the dialog banner.
        if !self.start_connect(&profile, credential, ConnectSource::Dialog, cx)
            && let Some(dialog) = self.active.dialog.as_mut()
        {
            dialog.connecting = false;
        }
        cx.notify();
    }

    /// Renders the modal (overlay + 560 px card) when a dialog is open.
    pub(crate) fn render_connect_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active.dialog_focus_pending {
            self.active.dialog_focus_pending = false;
            if let Some(dialog) = &self.active.dialog {
                let target = if dialog.mode == DialogMode::Connect {
                    match dialog.auth_method {
                        AuthMethodKind::Password => dialog.password.clone(),
                        AuthMethodKind::PrivateKey => dialog.passphrase.clone(),
                    }
                } else {
                    dialog.name.clone()
                };
                window.on_next_frame(move |window, cx| {
                    target.update(cx, |state, cx| state.focus(window, cx));
                });
            }
        }

        let pending_label = self
            .active
            .ui
            .pending
            .as_ref()
            .filter(|pending| pending.source == ConnectSource::Dialog)
            .map(|pending| pending.progress_label());
        let dialog = self.active.dialog.as_ref()?;
        let view = cx.entity();
        let connecting = dialog.connecting;
        let is_private_key = dialog.auth_method == AuthMethodKind::PrivateKey;
        let title: String = match dialog.mode {
            DialogMode::New => "新建连接".to_string(),
            DialogMode::Edit => "编辑连接".to_string(),
            DialogMode::Connect => dialog
                .profile_id
                .as_ref()
                .and_then(|id| self.store.get(id))
                .map(|profile| format!("连接到 {}", profile.display_name()))
                .unwrap_or_else(|| "连接到远程主机".to_string()),
        };

        // ---- header (rel y 18..44) -------------------------------------
        let view_close = view.clone();
        let header = h_flex()
            .items_center()
            .justify_between()
            .pt(px(18.))
            .px(px(24.))
            .h(px(44.))
            .child(
                div()
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(title),
            )
            .child(
                icon_btn(
                    "dialog-close",
                    UiIcon::Close,
                    28.,
                    IconSlot::Menu,
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .rounded(px(8.))
                .on_click(move |_, _window, cx| {
                    view_close.update(cx, |this, cx| this.close_connect_dialog(cx));
                }),
            );

        // ---- rows 1..3: 名称 / 主机+端口 / 用户名 --------------------------
        let name_row = dialog_input_row(
            "名称",
            dialog_input_el("dialog-name", &dialog.name, false, connecting, None),
        );
        // 主机 + 端口 share a row, but each error stays under its own input.
        let host_col = v_flex().flex_1().min_w_0().child(dialog_input_el(
            "dialog-host",
            &dialog.host,
            dialog.errors.host.is_some(),
            connecting,
            None,
        ));
        let host_col = match dialog.errors.host.as_deref() {
            Some(message) => host_col.child(input_error(message)),
            None => host_col,
        };
        let port_col = v_flex().w(px(132.)).flex_shrink_0().child(dialog_input_el(
            "dialog-port",
            &dialog.port,
            dialog.errors.port.is_some(),
            connecting,
            None,
        ));
        let port_col = match dialog.errors.port.as_deref() {
            Some(message) => port_col.child(input_error(message)),
            None => port_col,
        };
        let host_label = div()
            .w(px(92.))
            .flex_shrink_0()
            .h(px(36.))
            .flex()
            .items_center()
            .text_size(font_px(14.))
            .line_height(font_px(20.))
            .text_color(rgb(TEXT))
            .child("主机");
        let host_row = h_flex().items_start().w_full().child(host_label).child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .gap(px(13.))
                .child(host_col)
                .child(port_col),
        );
        let username_row = dialog_input_row(
            "用户名",
            dialog_input_el(
                "dialog-username",
                &dialog.username,
                dialog.errors.username.is_some(),
                connecting,
                None,
            ),
        );

        // ---- row 4: 认证方式 ---------------------------------------------
        let view_pw = view.clone();
        let view_key = view.clone();
        let auth_row = h_flex()
            .items_center()
            .w_full()
            .mt(px(18.))
            .h(px(36.))
            .child(field_label("认证方式"))
            .child(
                h_flex()
                    .items_center()
                    .flex_1()
                    .child(
                        radio("dialog-auth-password", "密码", !is_private_key).on_click(
                            move |_, _window, cx| {
                                view_pw.update(cx, |this, cx| {
                                    this.set_dialog_auth(AuthMethodKind::Password, cx)
                                });
                            },
                        ),
                    )
                    .child(
                        radio("dialog-auth-privatekey", "私钥", is_private_key)
                            .ml(px(38.))
                            .on_click(move |_, _window, cx| {
                                view_key.update(cx, |this, cx| {
                                    this.set_dialog_auth(AuthMethodKind::PrivateKey, cx)
                                });
                            }),
                    ),
            );

        // ---- form fields --------------------------------------------------
        let mut form = v_flex()
            .w_full()
            .px(px(24.))
            .child(with_error(22., name_row, None));
        form = form.child(with_error(18., host_row, None));
        form = form.child(with_error(
            18.,
            username_row,
            dialog.errors.username.as_deref(),
        ));
        form = form.child(auth_row);

        if !is_private_key {
            // 05a: 密码 + eye, 记住密码 checkbox.
            let eye_icon = if dialog.password_visible {
                UiIcon::EyeOff
            } else {
                UiIcon::Eye
            };
            let view_eye = view.clone();
            let eye = icon_btn(
                "dialog-password-eye",
                eye_icon,
                24.,
                IconSlot::Menu,
                TEXT_SECONDARY,
                0xF0F0F0,
            )
            .on_click(move |_, window, cx| {
                view_eye.update(cx, |this, cx| this.toggle_dialog_secret(true, window, cx));
            })
            .into_any_element();
            let password_row = dialog_input_row(
                "密码",
                dialog_input_el(
                    "dialog-password",
                    &dialog.password,
                    dialog.password_error.is_some(),
                    connecting,
                    Some(eye),
                ),
            );
            form = form.child(with_error(
                18.,
                password_row,
                dialog.password_error.as_deref(),
            ));

            let view_remember = view.clone();
            form = form.child(
                h_flex().items_center().mt(px(12.)).pl(px(92.)).child(
                    checkbox(
                        "dialog-remember-password",
                        "记住密码（保存到 Windows 凭据管理器）",
                        dialog.remember_password,
                    )
                    .on_click(move |_, _window, cx| {
                        view_remember
                            .update(cx, |this, cx| this.toggle_dialog_remember_password(cx));
                    }),
                ),
            );
        } else {
            // 05b: 私钥文件 + 浏览…, 口令 + eye, 记住口令, helper text.
            let browse = if connecting {
                btn_disabled("dialog-browse", "浏览…", 36., 12.)
                    .min_w(px(84.))
                    .flex_shrink_0()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::MEDIUM)
            } else {
                let view_browse = view.clone();
                btn("dialog-browse", "浏览…", BtnKind::Secondary, 36., 12.)
                    .min_w(px(84.))
                    .flex_shrink_0()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(move |_, window, cx| {
                        view_browse.update(cx, |this, cx| this.browse_private_key(window, cx));
                    })
            };
            let key_row = h_flex()
                .items_center()
                .w_full()
                .child(field_label("私钥文件"))
                .child(
                    h_flex()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .gap(px(10.))
                        .child(
                            dialog_input_el(
                                "dialog-key-path",
                                &dialog.key_path,
                                dialog.errors.key_path.is_some(),
                                connecting,
                                None,
                            )
                            .flex_1()
                            .min_w_0(),
                        )
                        .child(browse),
                );
            form = form.child(with_error(18., key_row, dialog.errors.key_path.as_deref()));

            let eye_icon = if dialog.passphrase_visible {
                UiIcon::EyeOff
            } else {
                UiIcon::Eye
            };
            let view_eye = view.clone();
            let eye = icon_btn(
                "dialog-passphrase-eye",
                eye_icon,
                24.,
                IconSlot::Menu,
                TEXT_SECONDARY,
                0xF0F0F0,
            )
            .on_click(move |_, window, cx| {
                view_eye.update(cx, |this, cx| this.toggle_dialog_secret(false, window, cx));
            })
            .into_any_element();
            let passphrase_row = dialog_input_row(
                "口令",
                dialog_input_el(
                    "dialog-passphrase",
                    &dialog.passphrase,
                    dialog.password_error.is_some(),
                    connecting,
                    Some(eye),
                ),
            );
            form = form.child(with_error(
                18.,
                passphrase_row,
                dialog.password_error.as_deref(),
            ));

            let view_remember = view.clone();
            form = form.child(
                h_flex().items_center().mt(px(12.)).pl(px(92.)).child(
                    checkbox(
                        "dialog-remember-passphrase",
                        "记住口令",
                        dialog.remember_passphrase,
                    )
                    .on_click(move |_, _window, cx| {
                        view_remember
                            .update(cx, |this, cx| this.toggle_dialog_remember_passphrase(cx));
                    }),
                ),
            );
            form = form.child(
                div()
                    .mt(px(10.))
                    .pl(px(92.))
                    .text_size(font_px(12.))
                    .line_height(font_px(16.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("支持 RSA / ECDSA / Ed25519（OpenSSH 格式，可带口令）"),
            );
        }

        // Connection failure banner (stays in the dialog; inputs preserved).
        if let Some(message) = dialog.form_error.as_ref() {
            form = form.child(
                h_flex()
                    .items_center()
                    .mt(px(16.))
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(8.))
                    .rounded(px(10.))
                    .bg(rgb(DANGER_BG))
                    .border_1()
                    .border_color(rgb(0xF1B8B4))
                    .child(
                        render_icon(UiIcon::Alert, IconSlot::Menu)
                            .flex_shrink_0()
                            .text_color(rgb(DANGER)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(font_px(13.))
                            .line_height(font_px(18.))
                            .text_color(rgb(DANGER))
                            .child(message.clone()),
                    ),
            );
        }

        // ---- footer: cancel / save & connect ------------------------------
        let view_cancel = view.clone();
        let cancel = btn("dialog-cancel", "取消", BtnKind::Secondary, 36., 20.)
            .min_w(px(84.))
            .text_size(font_px(14.))
            .font_weight(FontWeight::MEDIUM)
            .on_click(move |_, _window, cx| {
                view_cancel.update(cx, |this, cx| this.close_connect_dialog(cx));
            });
        let primary = if connecting {
            btn_disabled("dialog-save", "保存并连接", 36., 20.)
                .min_w(px(84.))
                .text_size(font_px(14.))
                .font_weight(FontWeight::MEDIUM)
        } else {
            let view_save = view.clone();
            btn("dialog-save", "保存并连接", BtnKind::Primary, 36., 20.)
                .min_w(px(84.))
                .text_size(font_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .on_click(move |_, window, cx| {
                    view_save.update(cx, |this, cx| this.submit_dialog(window, cx));
                })
        };
        let status = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(7.))
            .when_some(
                if connecting { pending_label } else { None },
                |row, label| {
                    row.child(spinner("spinner-connect-status", 14., rgb(PRIMARY)))
                        .child(
                            div()
                                .text_size(font_px(13.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(label),
                        )
                },
            );
        let footer = h_flex()
            .items_center()
            .w_full()
            .px(px(24.))
            .pt(px(18.))
            .pb(px(22.))
            .child(status)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(cancel)
                    .child(primary),
            );

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .overflow_hidden()
            .child(header)
            .child(form)
            .child(footer);

        Some(
            modal_layer("connect-modal", true)
                .child(card)
                .into_any_element(),
        )
    }
}

/// 92 px label column shared by the form rows (x 24..116 inside the dialog).
fn field_label(text: &'static str) -> Div {
    div()
        .w(px(92.))
        .flex_shrink_0()
        .text_size(font_px(14.))
        .line_height(font_px(20.))
        .text_color(rgb(TEXT))
        .child(text)
}

/// Label + control row (control starts at the 420 px form column).
fn dialog_input_row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .items_center()
        .w_full()
        .child(field_label(label))
        .child(div().flex_1().min_w_0().child(control))
}

/// Inline error directly under one input (the host / port columns).
fn input_error(message: &str) -> Div {
    div()
        .mt(px(4.))
        .text_size(font_px(12.))
        .line_height(font_px(16.))
        .text_color(rgb(DANGER))
        .child(message.to_string())
}

/// Inline field error shown under the control, aligned with the input column.
fn error_line(message: &str) -> Div {
    div()
        .pl(px(92.))
        .mt(px(4.))
        .text_size(font_px(12.))
        .line_height(font_px(16.))
        .text_color(rgb(DANGER))
        .child(message.to_string())
}

/// Field group with top margin and an optional inline error line.
fn with_error(margin_top: f32, row: Div, error: Option<&str>) -> Div {
    let mut column = v_flex().w_full().mt(px(margin_top)).child(row);
    if let Some(message) = error {
        column = column.child(error_line(message));
    }
    column
}

/// Styled GPUI Kit text input (36 px high, 10 px radius, IME capable).
fn dialog_input_el(
    id: &'static str,
    state: &Entity<InputState>,
    error: bool,
    disabled: bool,
    suffix: Option<AnyElement>,
) -> Input {
    // `Input::h` (inherent) only stores the multi-line height, so the 36 px
    // single-line height is set through `Styled::h` explicitly.
    let input = Input::new(state)
        .id(id)
        .w_full()
        .rounded(px(10.))
        .bg(rgb(WHITE))
        .border_color(rgb(if error { DANGER } else { INPUT_BORDER }))
        .text_color(rgb(TEXT))
        .text_size(font_px(14.))
        // gpui-component's Input defaults to a 1.25rem line box; Microsoft
        // YaHei UI's line metrics/underscore extend past it and get clipped at
        // certain fractional window heights. Give the single-line box ~1.57em.
        .line_height(font_px(22.))
        .disabled(disabled);
    let mut input = Styled::h(input, px(36.));
    if let Some(suffix) = suffix {
        input = input.suffix(suffix);
    }
    input
}

/// Starting folder for the private-key picker: the parent of the typed path
/// when it exists, otherwise `%USERPROFILE%\.ssh` when present.
fn initial_key_dir(current: &str) -> Option<PathBuf> {
    let current = current.trim();
    if !current.is_empty()
        && let Some(parent) = Path::new(current).parent()
        && parent.is_dir()
    {
        return Some(parent.to_path_buf());
    }
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let ssh = home.join(".ssh");
    ssh.is_dir().then_some(ssh)
}
