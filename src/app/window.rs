//! Main-window options, window geometry persistence, and window-level drag
//! bookkeeping.

use std::time::{Duration, Instant};

use gpui_kit::component::TitleBar;
use gpui_kit::*;

use super::AppShell;
use crate::config::WindowGeometry;
use crate::theme::APP_NAME;
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::palette::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, WINDOW_HEIGHT, WINDOW_WIDTH};

/// Quiet period after the last window bounds change before saving geometry.
const WINDOW_GEOMETRY_DEBOUNCE: Duration = Duration::from_millis(400);

/// Window options for the single application window.
///
/// Uses GPUI Kit's `TitleBar` (client-side decorations): the title bar owns
/// dragging, double-click maximize and the minimize/maximize/close buttons.
/// The native window title is still set for Alt+Tab, the taskbar and smoke
/// checks (`MainWindowTitle`).
pub fn window_options(cx: &mut App) -> WindowOptions {
    window_options_with_geometry(cx, None)
}

/// Main-window options; restores the persisted geometry when it is valid and
/// overlaps a visible display, otherwise centers 1120×720.
pub fn window_options_with_geometry(
    cx: &mut App,
    geometry: Option<WindowGeometry>,
) -> WindowOptions {
    let mut options = TitleBar::window_options();
    options.window_bounds = Some(
        geometry
            .and_then(|geometry| restored_window_bounds(cx, geometry))
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
                    cx,
                ))
            }),
    );
    options.titlebar = Some(TitlebarOptions {
        title: Some(APP_NAME.into()),
        ..TitleBar::title_bar_options()
    });
    options.window_min_size = Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT)));
    options
}

/// Restores a persisted window geometry if it is valid and still visible on
/// at least one display's usable area (otherwise `None` → centered default).
fn restored_window_bounds(cx: &mut App, geometry: WindowGeometry) -> Option<WindowBounds> {
    let geometry = geometry.sanitized()?;
    let screens: Vec<(f32, f32, f32, f32)> = cx
        .displays()
        .iter()
        .map(|display| {
            let bounds = display.visible_bounds();
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
        .collect();
    if !geometry.visible_on(&screens) {
        return None;
    }
    let bounds = Bounds::new(
        point(px(geometry.x), px(geometry.y)),
        size(px(geometry.width), px(geometry.height)),
    );
    Some(if geometry.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

/// Tail-edge deadline for persisting pending window geometry, checked by the
/// existing foreground poll task.
#[derive(Debug, Default)]
pub(super) struct WindowGeometryDebounce {
    due: Option<Instant>,
}

impl WindowGeometryDebounce {
    fn schedule(&mut self, now: Instant) {
        self.due = Some(now + WINDOW_GEOMETRY_DEBOUNCE);
    }

    fn is_scheduled(&self) -> bool {
        self.due.is_some()
    }

    fn take_if_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            true
        } else {
            false
        }
    }

    fn cancel(&mut self) {
        self.due = None;
    }
}

impl AppShell {
    // -- window geometry ---------------------------------------------------

    fn capture_window_geometry(window: &Window) -> Option<WindowGeometry> {
        let bounds = window.window_bounds().get_bounds();
        WindowGeometry {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized: window.is_maximized(),
        }
        .sanitized()
    }

    /// Window bounds changed (move/resize/maximize): remember the latest
    /// exact value and persist it after a short trailing debounce (checked by
    /// the foreground poll task) so dragging does not write on every frame.
    pub(crate) fn on_window_bounds_changed(
        &mut self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if !self.settings.settings().remember_window_geometry {
            return;
        }
        let Some(geometry) = Self::capture_window_geometry(window) else {
            return;
        };
        self.window_geometry_pending = Some(geometry);
        self.window_geometry_debounce.schedule(Instant::now());
    }

    /// Saves pending geometry once the 400 ms tail deadline has elapsed.
    /// Driven by the existing 25 ms foreground poll task; no-op when idle.
    pub(super) fn poll_window_geometry(&mut self) {
        if !self.window_geometry_debounce.is_scheduled() {
            return;
        }
        if self.window_geometry_debounce.take_if_due(Instant::now()) {
            self.flush_window_geometry();
        }
    }

    /// Writes the pending geometry to `settings.json` if it changed.
    pub(crate) fn flush_window_geometry(&mut self) {
        if !self.settings.settings().remember_window_geometry {
            self.window_geometry_pending = None;
            return;
        }
        let Some(geometry) = self.window_geometry_pending.take() else {
            return;
        };
        if self.settings.settings().window == Some(geometry) {
            return;
        }
        let _ = self.settings.update(|settings| {
            settings.window = Some(geometry);
        });
    }

    /// Captures the current bounds and writes them immediately (last tab /
    /// window close) so a change made just before closing is not lost.
    pub(crate) fn remember_window_geometry_now(&mut self, window: &Window) {
        if !self.settings.settings().remember_window_geometry {
            return;
        }
        if let Some(geometry) = Self::capture_window_geometry(window) {
            self.window_geometry_pending = Some(geometry);
        }
        self.window_geometry_debounce.cancel();
        self.flush_window_geometry();
    }

    /// Turns "remember window position and size" on or off from the settings
    /// modal. Turning it on stores the current bounds right away; turning it
    /// off drops any pending write and clears the stored `window` so the next
    /// launch opens centered at the default 1120×720.
    pub(crate) fn toggle_remember_window_geometry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remember = !self.settings.settings().remember_window_geometry;
        if !remember {
            self.window_geometry_pending = None;
        }
        self.window_geometry_debounce.cancel();
        let geometry = if remember {
            Self::capture_window_geometry(window)
        } else {
            None
        };
        if let Err(error) = self.settings.update(|settings| {
            settings.remember_window_geometry = remember;
            settings.window = geometry;
        }) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    /// Per-frame drag bookkeeping, called at the start of every render:
    /// resets the once-per-frame swap lock while a drag runs, and cancels a
    /// drag whose release never reached our mouse-up watcher (for example a
    /// release lost outside the window) by restoring the pre-drag order.
    pub(super) fn frame_drags(&mut self, dragging: bool) {
        if !dragging {
            self.cancel_tab_drag();
            self.pin_drag = None;
            return;
        }
        if let Some(drag) = self.tab_drag.as_mut() {
            drag.moved = false;
        }
        if let Some(drag) = self.pin_drag.as_mut() {
            drag.moved = false;
        }
    }

    /// Left mouse-up while a tab or pin drag is active: keep the order
    /// reached during the drag and persist it once. Pinning/pin reorder state
    /// stays in memory until here, so dragging never writes `settings.json` on
    /// every swap.
    pub(crate) fn finish_drag_drop(&mut self, cx: &mut Context<Self>) {
        if self.tab_drag.is_some() {
            self.finish_tab_drag(cx);
        }
        if let Some(drag) = self.pin_drag.take()
            && drag.changed
            && let Err(error) = self.settings.update(|settings| {
                crate::config::apply_pinned_order(
                    &mut settings.pinned_paths,
                    &drag.profile_id,
                    &drag.order,
                );
            })
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
    }

    /// Global mouse-up watcher for drag reorder: commits the drag exactly
    /// once, wherever the pointer is released (no per-row drop hitboxes).
    pub(super) fn render_drag_end_watch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tab_drag.is_none() && self.pin_drag.is_none() {
            return None;
        }
        let view = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, _cx| {
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        let _ = view.update(cx, |this, cx| {
                            this.finish_drag_drop(cx);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_0()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod ui {
    use super::{WINDOW_GEOMETRY_DEBOUNCE, WindowGeometryDebounce};
    use std::time::{Duration, Instant};

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn window_geometry_debounce_uses_latest_event_for_tail_and_reports_once() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();
        assert!(!debounce.is_scheduled());

        for step in 0..=100 {
            debounce.schedule(start + ms(step * 16));
            assert!(debounce.is_scheduled());
        }
        let last_event = start + ms(100 * 16);
        assert!(!debounce.take_if_due(start + WINDOW_GEOMETRY_DEBOUNCE));
        assert!(!debounce.take_if_due(last_event + ms(399)));
        assert!(debounce.take_if_due(last_event + WINDOW_GEOMETRY_DEBOUNCE));
        assert!(!debounce.is_scheduled());
        assert!(!debounce.take_if_due(last_event + ms(401)));
    }

    #[test]
    fn window_geometry_debounce_resets_deadline_for_a_later_event() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();

        debounce.schedule(start);
        debounce.schedule(start + ms(300));
        assert!(!debounce.take_if_due(start + ms(699)));
        assert!(debounce.take_if_due(start + ms(700)));
        assert!(!debounce.take_if_due(start + ms(701)));

        debounce.schedule(start + ms(1_000));
        debounce.schedule(start + ms(1_400));
        assert!(!debounce.take_if_due(start + ms(1_400)));
        assert!(debounce.take_if_due(start + ms(1_800)));
    }

    #[test]
    fn window_geometry_debounce_cancel_discards_deadline_and_allows_reschedule() {
        let start = Instant::now();
        let mut debounce = WindowGeometryDebounce::default();

        debounce.schedule(start);
        debounce.cancel();
        assert!(!debounce.is_scheduled());
        assert!(!debounce.take_if_due(start + ms(10_000)));

        debounce.schedule(start + ms(20_000));
        assert!(debounce.is_scheduled());
        assert!(debounce.take_if_due(start + ms(20_400)));
    }
}
