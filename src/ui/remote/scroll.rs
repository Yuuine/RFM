//! Remote list scrolling, row-density remapping and the overlay scrollbar's
//! geometry, drag interaction and rendering.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::ui::shell::tabs::TabSlot;
use crate::ui::style::palette::*;

/// Scrollbar overlay hit width (fits inside the list's 24 px right padding).
const SCROLLBAR_WIDTH: f32 = 12.0;
/// Scrollbar thumb width at rest / on hover / while dragging.
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const SCROLLBAR_THUMB_WIDTH_ACTIVE: f32 = 8.0;
/// Minimum thumb height so it stays easy to grab on very long lists.
const SCROLLBAR_MIN_THUMB: f32 = 28.0;
/// Horizontal inset of the row selection surface (Playground `.data::before`
/// uses `inset: 1px 9px`). Without the overlay scrollbar it is also the row's
/// right inset; the 1 px surface border is added on top of it.
pub(super) const ROW_INSET: f32 = 9.0;
/// Distance of the overlay scrollbar from the list area's right edge.
const SCROLLBAR_RIGHT_OFFSET: f32 = 4.0;
/// Gap between the overlay scrollbar and the selected-row border.
const SCROLLBAR_ROW_GAP: f32 = 4.0;

/// Right inset of list rows so the selected-row border stays clear of the
/// overlay scrollbar when it is visible.
pub(super) fn row_right_inset(scrollbar_visible: bool) -> f32 {
    if scrollbar_visible {
        SCROLLBAR_RIGHT_OFFSET + SCROLLBAR_WIDTH + SCROLLBAR_ROW_GAP
    } else {
        ROW_INSET
    }
}

/// Width of the list column inside the workspace. The sidebar keeps using the
/// original window width; an open details panel reserves its actual width.
pub(super) fn list_viewport_width(viewport_width: f32, details_width: f32) -> f32 {
    let main_width = (viewport_width - nav_width(viewport_width)).max(0.0);
    let details_width = if details_width.is_finite() {
        details_width.max(0.0)
    } else {
        0.0
    };
    (main_width - details_width).max(0.0)
}

/// Scrollbar-page distance for a list viewport: one viewport minus one row of
/// overlap (the row height follows the selected density).
fn page_scroll_step(viewport: f32, row_height: f32) -> f32 {
    (viewport - row_height).max(row_height)
}

/// Sub-pixel tolerance for treating a scroll offset as at the list's bottom
/// edge; matches the scrollbar visibility tolerance in `scrollbar_geometry`.
const SCROLL_BOTTOM_EPSILON: f32 = 0.5;

/// Converts a list's vertical scroll offset from one row height to another.
///
/// The old offset is split into the first visible row index and its intra-row
/// offset; the intra-row offset is rescaled with the new row height so the
/// same row stays at the top of the viewport. A list that was at its bottom
/// stays at the new bottom, a list that could not scroll stays at the top,
/// and the result is clamped to the new scrollable range.
fn remap_scroll_offset_for_density(
    old_row_height: f32,
    new_row_height: f32,
    old_offset: f32,
    viewport: f32,
    old_content_height: f32,
    new_content_height: f32,
) -> f32 {
    if !old_row_height.is_finite()
        || !new_row_height.is_finite()
        || old_row_height <= 0.0
        || new_row_height <= 0.0
        || !viewport.is_finite()
        || viewport <= 0.0
        || !old_content_height.is_finite()
        || !new_content_height.is_finite()
    {
        return 0.0;
    }
    let old_max_scroll = (old_content_height - viewport).max(0.0);
    let new_max_scroll = (new_content_height - viewport).max(0.0);
    if old_max_scroll <= SCROLL_BOTTOM_EPSILON || new_max_scroll <= SCROLL_BOTTOM_EPSILON {
        return 0.0;
    }
    let old_offset = if old_offset.is_finite() {
        old_offset.clamp(0.0, old_max_scroll)
    } else {
        0.0
    };
    if old_offset >= old_max_scroll - SCROLL_BOTTOM_EPSILON {
        return new_max_scroll;
    }
    let first_row = (old_offset / old_row_height).floor();
    let intra_row = old_offset - first_row * old_row_height;
    let new_offset = first_row * new_row_height + (intra_row / old_row_height) * new_row_height;
    new_offset.clamp(0.0, new_max_scroll)
}

/// Re-anchors one uniform list after a row-height change and updates GPUI's
/// cached list size in the same step.
///
/// GPUI's `UniformList::prepaint` stores the padded viewport size in
/// `last_item_size.item` (despite the field name) and the full scrollable
/// content size in `last_item_size.contents`. Rendering reads that cached size
/// before prepaint refreshes it, so replacing `contents.height` here makes the
/// next frame compute the scrollbar visibility, geometry and row right inset
/// from the new density immediately instead of showing a stale first frame.
fn remap_list_scroll_for_density(
    scroll: &UniformListScrollHandle,
    old_row_height: f32,
    new_row_height: f32,
    item_count: usize,
) {
    let mut state = scroll.0.borrow_mut();
    let Some(mut size) = state.last_item_size else {
        return;
    };
    let viewport = f32::from(size.item.height);
    let old_content = f32::from(size.contents.height);
    let new_content = new_row_height * item_count as f32;
    let old_offset = -f32::from(state.base_handle.offset().y);
    let new_offset = remap_scroll_offset_for_density(
        old_row_height,
        new_row_height,
        old_offset,
        viewport,
        old_content,
        new_content,
    );
    size.contents.height = px(new_content);
    state.last_item_size = Some(size);
    state.base_handle.set_offset(point(px(0.), px(-new_offset)));
}

/// Number of rows in the list a tab is currently showing: recursive search
/// hits while that view owns the list, otherwise the filtered directory rows.
fn slot_list_item_count(slot: &TabSlot) -> usize {
    if slot.search.recursive_active(&slot.remote.filter) {
        slot.search.visible.len()
    } else {
        slot.remote.visible_len()
    }
}

/// Remaps a tab's current remote list (file list or recursive search results).
fn remap_slot_scroll_for_density(slot: &mut TabSlot, old_row_height: f32, new_row_height: f32) {
    remap_list_scroll_for_density(
        &slot.remote_ui.scroll,
        old_row_height,
        new_row_height,
        slot_list_item_count(slot),
    );
}

/// Origin of a scrollbar thumb drag.
#[derive(Clone, Copy, Debug)]
pub(super) struct ScrollbarDragOrigin {
    start_y: f32,
    start_offset: f32,
    track_height: f32,
    thumb_height: f32,
    max_scroll: f32,
}

/// Pure scrollbar geometry derived from the list viewport and content sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScrollbarGeometry {
    viewport: f32,
    max_scroll: f32,
    offset: f32,
    thumb_top: f32,
    thumb_height: f32,
}

/// Drag payload for the list scrollbar thumb (state lives in `RemoteUi`).
#[derive(Clone)]
pub(super) struct ScrollbarDrag;

impl Render for ScrollbarDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Computes scrollbar thumb geometry for a vertical list. Returns `None` when
/// the content fits in the viewport.
fn scrollbar_geometry(viewport: f32, content: f32, offset: f32) -> Option<ScrollbarGeometry> {
    if !viewport.is_finite() || !content.is_finite() || viewport <= 0.0 {
        return None;
    }
    if content <= viewport + 0.5 {
        return None;
    }
    let max_scroll = content - viewport;
    let offset = if offset.is_finite() {
        offset.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let thumb_height = (viewport * viewport / content).clamp(SCROLLBAR_MIN_THUMB, viewport);
    let travel = (viewport - thumb_height).max(0.0);
    let thumb_top = if max_scroll > 0.0 {
        travel * (offset / max_scroll)
    } else {
        0.0
    };
    Some(ScrollbarGeometry {
        viewport,
        max_scroll,
        offset,
        thumb_top,
        thumb_height,
    })
}

impl AppShell {
    /// Current list scrollbar geometry, or `None` when the list fits without
    /// scrolling (or has not been laid out yet).
    pub(super) fn current_scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        let state = self.active.remote_ui.scroll.0.borrow();
        // `ItemSize::item` is the padded list viewport in GPUI's UniformList
        // (not an individual row); its `contents` is only refreshed during
        // prepaint, so derive the current content height from the active
        // density and row count to keep the first post-change frame accurate.
        let size = state.last_item_size?;
        let row_height = self.settings.settings().list_density.row_height();
        let content_height = row_height * slot_list_item_count(&self.active) as f32;
        scrollbar_geometry(
            f32::from(size.item.height),
            content_height,
            -f32::from(state.base_handle.offset().y),
        )
    }

    /// Re-anchors every open remote tab's visible list after the row density
    /// changed, including retained background tabs and recursive search views.
    pub(crate) fn remap_remote_scrolls_for_density(
        &mut self,
        old_row_height: f32,
        new_row_height: f32,
    ) {
        remap_slot_scroll_for_density(&mut self.active, old_row_height, new_row_height);
        let active_id = self.active.id;
        for entry in &mut self.tabs {
            if entry.id == active_id {
                continue;
            }
            if let Some(slot) = entry.slot.as_mut() {
                remap_slot_scroll_for_density(slot, old_row_height, new_row_height);
            }
        }
    }

    fn set_list_scroll_offset(&mut self, offset: f32, cx: &mut Context<Self>) {
        let state = self.active.remote_ui.scroll.0.borrow();
        state
            .base_handle
            .set_offset(point(px(0.), px(-offset.max(0.))));
        drop(state);
        cx.notify();
    }

    /// Clicks above / below the scrollbar thumb page the list by one viewport
    /// (minus one row of overlap, like Explorer).
    pub(crate) fn page_list_scroll(&mut self, direction: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.current_scrollbar_geometry() else {
            return;
        };
        let row_height = self.settings.settings().list_density.row_height();
        let page = page_scroll_step(metrics.viewport, row_height);
        let target = (metrics.offset + direction * page).clamp(0., metrics.max_scroll);
        if (target - metrics.offset).abs() > 0.01 {
            self.set_list_scroll_offset(target, cx);
        }
    }

    pub(crate) fn begin_scrollbar_drag(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(metrics) = self.current_scrollbar_geometry() else {
            return;
        };
        self.active.remote_ui.scrollbar_drag = Some(ScrollbarDragOrigin {
            start_y: pointer_y,
            start_offset: metrics.offset,
            track_height: metrics.viewport,
            thumb_height: metrics.thumb_height,
            max_scroll: metrics.max_scroll,
        });
        cx.notify();
    }

    pub(crate) fn drag_scrollbar_to(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let Some(origin) = self.active.remote_ui.scrollbar_drag else {
            return;
        };
        let travel = (origin.track_height - origin.thumb_height).max(1.0);
        let delta = pointer_y - origin.start_y;
        let target =
            (origin.start_offset + delta / travel * origin.max_scroll).clamp(0., origin.max_scroll);
        if self
            .current_scrollbar_geometry()
            .is_some_and(|metrics| (target - metrics.offset).abs() > 0.01)
        {
            self.set_list_scroll_offset(target, cx);
        }
    }

    pub(crate) fn finish_scrollbar_drag(&mut self, cx: &mut Context<Self>) {
        if self.active.remote_ui.scrollbar_drag.take().is_some() {
            cx.notify();
        }
    }

    /// Renders the always-visible overlay scrollbar when the list overflows.
    pub(super) fn render_remote_scrollbar(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let metrics = self.current_scrollbar_geometry()?;
        let view = cx.entity();
        let dragging = self.active.remote_ui.scrollbar_drag.is_some();
        let thumb_size = if dragging {
            SCROLLBAR_THUMB_WIDTH_ACTIVE
        } else {
            SCROLLBAR_THUMB_WIDTH
        };
        let thumb_color = if dragging {
            SCROLLBAR_THUMB_ACTIVE
        } else {
            SCROLLBAR_THUMB
        };

        // Clicking above the thumb pages up; clicking below pages down.
        let mut up = div()
            .id("remote-scrollbar-up")
            .w_full()
            .h(px(metrics.thumb_top));
        if metrics.thumb_top > 0.5 {
            let view_up = view.clone();
            up = up
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_up.update(cx, |this, cx| this.page_list_scroll(-1.0, cx));
                });
        }
        let mut down = div()
            .id("remote-scrollbar-down")
            .w_full()
            .flex_1()
            .min_h_0();
        if metrics.thumb_top + metrics.thumb_height < metrics.viewport - 0.5 {
            let view_down = view.clone();
            down = down
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    view_down.update(cx, |this, cx| this.page_list_scroll(1.0, cx));
                });
        }

        let view_down = view.clone();
        let view_up = view.clone();
        let view_up_out = view.clone();
        let mut thumb = div()
            .id("remote-scrollbar-thumb")
            .flex_shrink_0()
            .w(px(thumb_size))
            .h(px(metrics.thumb_height))
            .rounded_full()
            .bg(rgb(thumb_color))
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                let pointer_y = f32::from(event.position.y);
                view_down.update(cx, |this, cx| this.begin_scrollbar_drag(pointer_y, cx));
            })
            .on_drag(ScrollbarDrag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_mouse_up(MouseButton::Left, move |_, _window, cx| {
                view_up.update(cx, |this, cx| this.finish_scrollbar_drag(cx));
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _window, cx| {
                view_up_out.update(cx, |this, cx| this.finish_scrollbar_drag(cx));
            });
        if !dragging {
            thumb = thumb.hover(|style| {
                style
                    .w(px(SCROLLBAR_THUMB_WIDTH_ACTIVE))
                    .bg(rgb(SCROLLBAR_THUMB_HOVER))
            });
        }

        Some(
            v_flex()
                .id("remote-scrollbar")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(SCROLLBAR_RIGHT_OFFSET))
                .w(px(SCROLLBAR_WIDTH))
                .items_center()
                .rounded_full()
                .when(dragging, |el| el.bg(rgb(SCROLLBAR_TRACK_ACTIVE)))
                .child(up)
                .child(thumb)
                .child(down),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{ItemSize, UniformListScrollHandle, point, px};

    use crate::config::{DEFAULT_DETAILS_WIDTH, MAX_DETAILS_WIDTH, MIN_DETAILS_WIDTH};

    use super::{
        ROW_INSET, SCROLLBAR_MIN_THUMB, SCROLLBAR_RIGHT_OFFSET, SCROLLBAR_WIDTH,
        list_viewport_width, page_scroll_step, remap_list_scroll_for_density,
        remap_scroll_offset_for_density, row_right_inset, scrollbar_geometry,
    };

    #[test]
    fn scrollbar_hidden_when_content_fits() {
        assert!(scrollbar_geometry(560.0, 560.0, 0.0).is_none());
        assert!(scrollbar_geometry(560.0, 532.0, 0.0).is_none());
        assert!(scrollbar_geometry(0.0, 100.0, 0.0).is_none());
        assert!(scrollbar_geometry(f32::NAN, 100.0, 0.0).is_none());
    }

    #[test]
    fn scrollbar_thumb_tracks_offset_and_clamps() {
        let top = scrollbar_geometry(560.0, 1120.0, 0.0).unwrap();
        assert_eq!(top.max_scroll, 560.0);
        assert_eq!(top.offset, 0.0);
        assert_eq!(top.thumb_height, 280.0);
        assert_eq!(top.thumb_top, 0.0);

        let half = scrollbar_geometry(560.0, 1120.0, 280.0).unwrap();
        assert_eq!(half.thumb_top, 140.0);

        let bottom = scrollbar_geometry(560.0, 1120.0, 9999.0).unwrap();
        assert_eq!(bottom.offset, 560.0);
        assert_eq!(bottom.thumb_top, 280.0);

        let above = scrollbar_geometry(560.0, 1120.0, -40.0).unwrap();
        assert_eq!(above.offset, 0.0);
        assert_eq!(above.thumb_top, 0.0);
    }

    #[test]
    fn selected_row_border_clears_the_overlay_scrollbar() {
        assert_eq!(row_right_inset(false), ROW_INSET);
        assert!(
            row_right_inset(true) >= SCROLLBAR_RIGHT_OFFSET + SCROLLBAR_WIDTH + 2.0,
            "row border must stay visible to the left of the overlay scrollbar"
        );
    }

    #[test]
    fn scrollbar_thumb_has_minimum_height() {
        let geometry = scrollbar_geometry(560.0, 56_000.0, 0.0).unwrap();
        assert_eq!(geometry.thumb_height, SCROLLBAR_MIN_THUMB);
        let bottom = scrollbar_geometry(560.0, 56_000.0, 55_440.0).unwrap();
        assert_eq!(bottom.thumb_top, 560.0 - SCROLLBAR_MIN_THUMB);
    }

    #[test]
    fn page_scroll_step_follows_density_row_height() {
        assert_eq!(page_scroll_step(350.0, 30.0), 320.0);
        assert_eq!(page_scroll_step(350.0, 35.0), 315.0);
        assert_eq!(page_scroll_step(350.0, 42.0), 308.0);
        assert_eq!(page_scroll_step(28.0, 30.0), 30.0);
    }

    #[test]
    fn density_change_keeps_first_visible_row_and_partial_offset() {
        // 12 complete rows + 10 px into row 12 at 35 px -> same row and 2/7
        // intra-row fraction at 42 px.
        let cropped = remap_scroll_offset_for_density(35.0, 42.0, 430.0, 350.0, 3500.0, 4200.0);
        assert!((cropped - 516.0).abs() < 0.001, "{cropped}");
        assert_eq!((cropped / 42.0).floor(), 12.0);
        assert!(((cropped - 12.0 * 42.0) / 42.0 - 10.0 / 35.0).abs() < 0.001);

        // 42 -> 30: row 7, half a row down (21 px) -> row 7, 15 px down.
        let compact = remap_scroll_offset_for_density(42.0, 30.0, 315.0, 350.0, 4200.0, 3000.0);
        assert!((compact - 225.0).abs() < 0.001, "{compact}");
        assert_eq!((compact / 30.0).floor(), 7.0);
        assert!(((compact - 7.0 * 30.0) / 30.0 - 0.5).abs() < 0.001);

        // A mostly-clipped first row stays the same row when rows shrink.
        let clipped = remap_scroll_offset_for_density(42.0, 30.0, 35.0, 350.0, 4200.0, 3000.0);
        assert!((clipped - 25.0).abs() < 0.001, "{clipped}");
        assert_eq!((clipped / 30.0).floor(), 0.0);
    }

    #[test]
    fn density_change_pins_bottom_to_the_new_bottom() {
        let compact = remap_scroll_offset_for_density(42.0, 30.0, 3850.0, 350.0, 4200.0, 3000.0);
        assert_eq!(compact, 2650.0);

        let comfortable =
            remap_scroll_offset_for_density(30.0, 42.0, 2650.0, 350.0, 3000.0, 4200.0);
        assert_eq!(comfortable, 3850.0);

        // Bottom of a short comfortable list becomes non-scrollable compact.
        let fits = remap_scroll_offset_for_density(42.0, 30.0, 28.0, 350.0, 378.0, 270.0);
        assert_eq!(fits, 0.0);
    }

    #[test]
    fn density_change_clamps_to_the_new_scroll_range() {
        // Row 90 is visible at 42 px, but the remapped offset would exceed
        // compact's smaller maximum scroll offset.
        let clamped = remap_scroll_offset_for_density(42.0, 30.0, 3800.0, 350.0, 4200.0, 3000.0);
        assert_eq!(clamped, 2650.0);
    }

    #[test]
    fn density_change_keeps_non_scrolling_list_at_the_top() {
        // A list that fit before stays at 0 even if the denser mode overflows.
        assert_eq!(
            remap_scroll_offset_for_density(30.0, 42.0, 0.0, 350.0, 300.0, 420.0),
            0.0
        );
        // Stale non-zero offsets on a list that never scrolled are ignored.
        assert_eq!(
            remap_scroll_offset_for_density(30.0, 42.0, 120.0, 350.0, 300.0, 420.0),
            0.0
        );
        // A list that fits after the change always lands at the top.
        assert_eq!(
            remap_scroll_offset_for_density(42.0, 30.0, 28.0, 350.0, 378.0, 270.0),
            0.0
        );
    }

    #[test]
    fn density_change_updates_cached_content_and_offset_for_first_frame() {
        let scroll = UniformListScrollHandle::new();
        {
            let mut state = scroll.0.borrow_mut();
            state.last_item_size = Some(ItemSize {
                item: gpui_kit::size(px(800.0), px(350.0)),
                contents: gpui_kit::size(px(800.0), px(3500.0)),
            });
            state.base_handle.set_offset(point(px(0.0), px(-430.0)));
        }
        remap_list_scroll_for_density(&scroll, 35.0, 42.0, 100);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            // `item` remains the viewport; `contents` is refreshed synchronously.
            assert_eq!(f32::from(cached.item.height), 350.0);
            assert_eq!(f32::from(cached.contents.height), 4200.0);
            assert!((f32::from(state.base_handle.offset().y) + 516.0).abs() < 0.001);
            let geometry = scrollbar_geometry(
                f32::from(cached.item.height),
                f32::from(cached.contents.height),
                -f32::from(state.base_handle.offset().y),
            )
            .expect("scrollbar geometry is ready in the first frame");
            assert!(
                (geometry.offset - 516.0).abs() < 0.001,
                "{}",
                geometry.offset
            );
            assert_eq!(geometry.max_scroll, 3850.0);
        }

        // 9 comfortable rows overflow by 28 px; compact fits and hides the bar.
        {
            let mut state = scroll.0.borrow_mut();
            state.last_item_size = Some(ItemSize {
                item: gpui_kit::size(px(800.0), px(350.0)),
                contents: gpui_kit::size(px(800.0), px(378.0)),
            });
            state.base_handle.set_offset(point(px(0.0), px(-28.0)));
        }
        remap_list_scroll_for_density(&scroll, 42.0, 30.0, 9);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            assert_eq!(f32::from(cached.contents.height), 270.0);
            assert_eq!(f32::from(state.base_handle.offset().y), 0.0);
            assert!(
                scrollbar_geometry(
                    f32::from(cached.item.height),
                    f32::from(cached.contents.height),
                    -f32::from(state.base_handle.offset().y),
                )
                .is_none()
            );
            // Hiding the bar also restores the row's 11 px right inset in that frame.
            assert_eq!(row_right_inset(true) - row_right_inset(false), 11.0);
        }

        // Back to comfortable: the visible geometry is ready without a second frame.
        remap_list_scroll_for_density(&scroll, 30.0, 42.0, 9);
        {
            let state = scroll.0.borrow();
            let cached = state.last_item_size.expect("cached list size");
            assert_eq!(f32::from(cached.contents.height), 378.0);
            let geometry = scrollbar_geometry(
                f32::from(cached.item.height),
                f32::from(cached.contents.height),
                -f32::from(state.base_handle.offset().y),
            )
            .expect("scrollbar is visible again in the first frame");
            assert_eq!(geometry.max_scroll, 28.0);
        }
    }

    #[test]
    fn details_width_keeps_sidebar_on_original_window_width() {
        assert_eq!(list_viewport_width(1120.0, 0.0), 924.0);
        assert_eq!(list_viewport_width(1120.0, DEFAULT_DETAILS_WIDTH), 682.0);
        assert_eq!(list_viewport_width(1080.0, 0.0), 903.0);
        assert_eq!(list_viewport_width(1080.0, DEFAULT_DETAILS_WIDTH), 661.0);
        assert_eq!(list_viewport_width(1040.0, 0.0), 863.0);
        assert_eq!(list_viewport_width(1040.0, DEFAULT_DETAILS_WIDTH), 621.0);
        assert_eq!(list_viewport_width(300.0, DEFAULT_DETAILS_WIDTH), 0.0);
    }

    #[test]
    fn custom_details_width_and_narrow_window_clamp_the_list_viewport() {
        assert_eq!(DEFAULT_DETAILS_WIDTH, 242.0);
        assert_eq!(MIN_DETAILS_WIDTH, 220.0);
        assert_eq!(MAX_DETAILS_WIDTH, 480.0);
        assert_eq!(list_viewport_width(1120.0, MIN_DETAILS_WIDTH), 704.0);
        assert_eq!(list_viewport_width(1120.0, 320.0), 604.0);
        assert_eq!(list_viewport_width(1120.0, MAX_DETAILS_WIDTH), 444.0);
        assert_eq!(list_viewport_width(1040.0, 320.0), 543.0);
        assert_eq!(list_viewport_width(1040.0, MAX_DETAILS_WIDTH), 383.0);
        assert_eq!(list_viewport_width(1040.0, -20.0), 863.0);
        assert_eq!(list_viewport_width(1040.0, f32::NAN), 863.0);
        assert_eq!(list_viewport_width(720.0, DEFAULT_DETAILS_WIDTH), 301.0);
        assert_eq!(list_viewport_width(720.0, MAX_DETAILS_WIDTH), 63.0);
        assert_eq!(list_viewport_width(600.0, MAX_DETAILS_WIDTH), 0.0);
    }
}
