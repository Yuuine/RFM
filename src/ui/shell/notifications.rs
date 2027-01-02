//! Toast notifications: severity, queue and auto-dismiss timing.

use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

/// Auto-dismiss delay of success toasts (3–4 s per the design notes).
pub const TOAST_SUCCESS_MS: u64 = 3_500;
/// Auto-dismiss delay of informational toasts (3–4 s).
pub const TOAST_INFO_MS: u64 = 3_500;
/// Auto-dismiss delay of warning toasts.
pub const TOAST_WARNING_MS: u64 = 6_000;
/// Auto-dismiss delay of error toasts (they can also be closed manually).
pub const TOAST_ERROR_MS: u64 = 6_000;
/// At most this many toasts are kept on screen (oldest are dropped first).
pub const TOAST_MAX_VISIBLE: usize = 4;

/// Toast category; selects icon, colour and auto-dismiss delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Green check: an operation completed.
    Success,
    /// Blue info: a neutral status message.
    Info,
    /// Amber triangle: a warning that does not stop the flow.
    Warning,
    /// Red cross: an error; closable manually and kept for 6 s.
    Error,
}

impl ToastKind {
    /// How long a toast of this kind stays on screen.
    pub fn duration_ms(self) -> u64 {
        match self {
            ToastKind::Success => TOAST_SUCCESS_MS,
            ToastKind::Info => TOAST_INFO_MS,
            ToastKind::Warning => TOAST_WARNING_MS,
            ToastKind::Error => TOAST_ERROR_MS,
        }
    }

    /// Whether the toast shows a manual close button (errors only, per design).
    pub fn closable(self) -> bool {
        matches!(self, ToastKind::Error)
    }
}

/// One queued toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem {
    /// Monotonic id used to dismiss a specific toast.
    pub id: u64,
    /// Category (icon/colour).
    pub kind: ToastKind,
    /// Simplified Chinese message.
    pub message: String,
    /// When the toast disappears on its own.
    pub expires_at: Instant,
    /// Whether a close button is shown.
    pub closable: bool,
}

/// Bottom-right toast queue with time-based expiry (pure, testable).
#[derive(Debug, Default)]
pub struct ToastQueue {
    next_id: u64,
    items: Vec<ToastItem>,
}

impl ToastQueue {
    /// Empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a toast; returns its id. When more than [`TOAST_MAX_VISIBLE`]
    /// toasts are pending, the oldest ones are dropped first.
    pub fn push(&mut self, kind: ToastKind, message: impl Into<String>, now: Instant) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            kind,
            message: message.into(),
            expires_at: now + Duration::from_millis(kind.duration_ms()),
            closable: kind.closable(),
        });
        while self.items.len() > TOAST_MAX_VISIBLE {
            self.items.remove(0);
        }
        id
    }

    /// Removes the toast with `id`; returns `true` when it existed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    /// Drops expired toasts (`now >= expires_at`); returns `true` if any were
    /// removed (the caller should repaint).
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|item| now < item.expires_at);
        self.items.len() != before
    }

    /// Live toasts in insertion order (oldest first).
    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }

    /// Number of live toasts (test oracle for the queue cap / expiry).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` when no toast is queued.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_queue_expires_by_kind_and_respects_manual_close() {
        let t0 = Instant::now();
        let mut q = ToastQueue::new();
        assert!(q.is_empty());
        let success = q.push(ToastKind::Success, "已复制配置", t0);
        let info = q.push(ToastKind::Info, "已断开连接", t0);
        let warning = q.push(ToastKind::Warning, "连接已断开", t0);
        let error = q.push(ToastKind::Error, "连接被拒绝", t0);
        assert_eq!(q.len(), 4);
        assert_eq!(q.items()[0].id, success);
        assert!(!q.items()[0].closable);
        assert!(!q.items()[1].closable);
        assert!(!q.items()[2].closable);
        assert!(q.items()[3].closable, "errors can be closed manually");
        assert_eq!(q.items()[3].id, error);

        // Success/info (3.5 s) expire before warning/error (6 s).
        assert!(!q.expire(t0 + Duration::from_millis(3_499)));
        assert!(q.expire(t0 + Duration::from_millis(3_500)));
        let ids: Vec<u64> = q.items().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![warning, error]);
        assert!(!q.expire(t0 + Duration::from_millis(5_999)));
        assert!(q.expire(t0 + Duration::from_millis(6_000)));
        assert!(q.is_empty());
        assert_eq!(info, 2);

        // Manual dismiss removes only that toast and is idempotent.
        let _a = q.push(ToastKind::Error, "一", t0);
        let b = q.push(ToastKind::Error, "二", t0);
        assert!(q.dismiss(b));
        assert!(!q.dismiss(b));
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn toast_queue_caps_the_visible_toasts_and_keeps_the_newest() {
        let t0 = Instant::now();
        let mut q = ToastQueue::new();
        for i in 0..6 {
            q.push(ToastKind::Info, format!("toast {i}"), t0);
        }
        assert_eq!(q.len(), TOAST_MAX_VISIBLE);
        let messages: Vec<&str> = q.items().iter().map(|t| t.message.as_str()).collect();
        assert_eq!(messages, vec!["toast 2", "toast 3", "toast 4", "toast 5"]);
    }
}
