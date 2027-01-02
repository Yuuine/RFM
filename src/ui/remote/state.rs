//! GPUI-side interaction state for the remote view: input handles, scroll
//! handle, resize/drag origins, delete confirmation and loading indicator
//! timing.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::navigation::NavigationCache;
use crate::app::AppShell;
use crate::config::SettingsStore;
use crate::sftp::FsEntry;
use crate::ui::remote::details::DetailsResize;
use crate::ui::remote::files::{Column, RemoteBrowser};
use crate::ui::remote::scroll::ScrollbarDragOrigin;

/// Delay before the loading indicator appears, to avoid flicker.
const LOADING_INDICATOR_DELAY: Duration = Duration::from_millis(100);

/// Origin of a column-resize drag in the list header.
#[derive(Clone, Copy, Debug)]
pub(super) struct ColumnResizeOrigin {
    pub(super) column: Column,
    pub(super) start_x: f32,
    pub(super) start_width: f32,
    pub(super) stored_start_width: f32,
}

/// Pending confirmation of a remote delete.
#[derive(Clone, Debug)]
pub(crate) struct RemoteDeleteConfirm {
    pub(crate) entries: Vec<FsEntry>,
}

/// GPUI-side state of the remote view (inputs, scrolling, editor handles).
pub(crate) struct RemoteUi {
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) path_input: Entity<InputState>,
    pub(crate) inline_input: Option<Entity<InputState>>,
    /// Subscriptions of the persistent filter/path inputs.
    _subscriptions: Vec<Subscription>,
    /// Subscription of the current inline editor (dropped when it closes).
    pub(crate) inline_subscription: Option<Subscription>,
    pub(crate) path_editing: bool,
    pub(crate) path_error: Option<String>,
    /// The candidate bar was dismissed with Esc for the current edit; typing
    /// re-opens it.
    pub(crate) path_suggestions_dismissed: bool,
    pub(crate) inline_focus_pending: bool,
    pub(crate) focus_root_pending: bool,
    pub(crate) scroll: UniformListScrollHandle,
    /// The right-hand details panel is visible for this tab.
    pub(crate) details_open: bool,
    /// In-flight details divider drag; cleared when the panel, session or tab
    /// changes so a drag cannot resume or write into another tab.
    pub(super) details_resize: Option<DetailsResize>,
    loading_since: Option<Instant>,
    pub(super) loading_spinner_shown: bool,
    pub(super) column_resize: Option<ColumnResizeOrigin>,
    /// Active scrollbar thumb drag.
    pub(super) scrollbar_drag: Option<ScrollbarDragOrigin>,
    /// Native file dialog is open (rfd background thread).
    pub(crate) file_dialog_pending: bool,
    /// Bounded, per-tab cache of navigation text metrics and breadcrumb layout.
    pub(super) navigation_cache: RefCell<NavigationCache>,
}

impl RemoteUi {
    pub(crate) fn new(
        filter_input: Entity<InputState>,
        path_input: Entity<InputState>,
        subscriptions: Vec<Subscription>,
        _settings: &SettingsStore,
    ) -> Self {
        Self {
            filter_input,
            path_input,
            inline_input: None,
            _subscriptions: subscriptions,
            inline_subscription: None,
            path_editing: false,
            path_error: None,
            path_suggestions_dismissed: false,
            inline_focus_pending: false,
            focus_root_pending: false,
            scroll: UniformListScrollHandle::new(),
            details_open: false,
            details_resize: None,
            loading_since: None,
            loading_spinner_shown: false,
            column_resize: None,
            scrollbar_drag: None,
            file_dialog_pending: false,
            navigation_cache: RefCell::new(NavigationCache::default()),
        }
    }

    /// Cancels an in-flight details divider drag without changing the panel's
    /// visibility or committed width.
    pub(crate) fn cancel_details_resize(&mut self) {
        self.details_resize = None;
    }

    /// Called by the poll timer: returns `true` when the delayed loading
    /// indicator just became visible.
    pub(crate) fn tick_loading_indicator(&mut self, browser: &RemoteBrowser) -> bool {
        if !browser.loading {
            self.loading_since = None;
            self.loading_spinner_shown = false;
            return false;
        }
        if let Some(since) = self.loading_since
            && !self.loading_spinner_shown
            && since.elapsed() >= LOADING_INDICATOR_DELAY
        {
            self.loading_spinner_shown = true;
            return true;
        }
        false
    }

    pub(super) fn mark_loading_started(&mut self) {
        self.loading_since = Some(Instant::now());
        self.loading_spinner_shown = false;
    }

    pub(super) fn mark_loading_finished(&mut self) {
        self.loading_since = None;
        self.loading_spinner_shown = false;
    }

    pub(super) fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<AppShell>) {
        self.filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.path_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.path_editing = false;
        self.path_error = None;
        self.path_suggestions_dismissed = false;
    }

    pub(super) fn close_inline_input(&mut self) {
        self.inline_input = None;
        self.inline_subscription = None;
        self.inline_focus_pending = false;
    }
}
