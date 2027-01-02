//! Profile duplicate and delete-confirmation actions for [`AppShell`].

use std::time::Instant;

use gpui_kit::*;

use super::AppShell;
use crate::config::ProfileId;
use crate::ui::shell::notifications::ToastKind;

/// Pending delete confirmation.
#[derive(Clone, Debug)]
pub(crate) struct DeleteConfirm {
    pub(crate) profile_id: ProfileId,
    pub(crate) display_name: String,
}

impl AppShell {
    /// 复制配置: duplicates the saved profile; saved secrets are NOT copied
    /// (the copy has the same remember flags but starts without credentials).
    pub(crate) fn duplicate_profile(&mut self, id: &ProfileId, cx: &mut Context<Self>) {
        match self.store.duplicate(id) {
            Ok(copy) => {
                self.toasts.push(
                    ToastKind::Success,
                    format!("已复制配置：{}", copy.display_name()),
                    Instant::now(),
                );
            }
            Err(error) => {
                self.toasts
                    .push(ToastKind::Error, error.user_message(), Instant::now());
            }
        }
        cx.notify();
    }

    /// 删除连接: asks for confirmation first (US-106 AC2).
    pub(crate) fn request_delete(&mut self, id: &ProfileId, cx: &mut Context<Self>) {
        let Some(profile) = self.store.get(id) else {
            return;
        };
        let display_name = profile.display_name();
        self.active.menu = None;
        self.active.delete_confirm = Some(DeleteConfirm {
            profile_id: id.clone(),
            display_name,
        });
        self.active.delete_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.active.delete_confirm = None;
        self.active.delete_focus_pending = false;
        cx.notify();
    }

    /// Confirms the deletion: removes the profile and its saved secrets.
    pub(crate) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.active.delete_confirm.take() else {
            return;
        };
        self.active.delete_focus_pending = false;
        match self.store.delete(&confirm.profile_id) {
            Ok(outcome) => {
                if outcome.credential_warnings.is_empty() {
                    self.toasts.push(
                        ToastKind::Success,
                        format!("已删除连接：{}", confirm.display_name),
                        Instant::now(),
                    );
                } else {
                    self.toasts.push(
                        ToastKind::Warning,
                        format!(
                            "已删除连接，但清理已保存的凭据失败：{}",
                            outcome.credential_warnings.join("；")
                        ),
                        Instant::now(),
                    );
                }
            }
            Err(error) => {
                self.toasts
                    .push(ToastKind::Error, error.user_message(), Instant::now());
            }
        }
        cx.notify();
    }
}
