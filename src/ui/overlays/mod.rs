//! Overlays: toasts (11-toasts.png), context menus (13-context-menus.png),
//! software-update notices/dialogs and the delete-connection or close
//! confirmations.
//!
//! Rendering and logic are split by responsibility: `toast` owns the
//! bottom-right notification stack, `update_prompt` owns the bottom-right
//! update notice and centred update dialog, `menu` owns context/toolbar/breadcrumb
//! menu rendering and placement (including `menu::click_position` anchoring),
//! and `confirm` owns the delete-connection, remote-delete and close
//! confirmation modals.
//!
//! Toasts stack bottom-right above the status bar, or above the open bottom
//! drawer when it is visible. Success / info auto-dismiss after a short delay,
//! warnings and errors stay longer; only errors carry a close button (the
//! queue and expiry live in [`crate::ui::shell::notifications::ToastQueue`],
//! drained by the poll timer).
//!
//! The context menu is used by the home cards ("…" and right-click) and by
//! the remote connection pill. It is clamped to the window and closes on an
//! outside click or Esc.

mod confirm;
pub(super) mod menu;
mod toast;
mod update_prompt;
pub(crate) use update_prompt::UpdatePromptUi;
