//! Neutral Windows-11-style segmented control (sliding selected pill).

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::ui::font_scale::font_px;
use crate::ui::palette::*;

type SelectCallback<T> = dyn Fn(T, &mut Window, &mut App) + 'static;

/// One option in a [`segmented_control`].
pub(crate) struct SegmentedOption<T> {
    /// Caller-provided stable element id for the option button.
    pub(crate) id: String,
    /// Value reported through the selection callback.
    pub(crate) value: T,
    /// Visible label.
    pub(crate) label: SharedString,
    /// Fixed option width in logical pixels.
    pub(crate) width: f32,
}

/// Renders a segmented control with a light-grey track, white selected pill
/// with a soft shadow, hover state for inactive options and a dimmed,
/// non-interactive disabled state.
pub(crate) fn segmented_control<T: Copy + PartialEq + 'static>(
    options: &[SegmentedOption<T>],
    selected: T,
    enabled: bool,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let mut control = h_flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(9.))
        .bg(rgb(SEGMENTED_TRACK_BG))
        .flex_shrink_0();
    if !enabled {
        control = control.opacity(0.45);
    }
    let on_select: Rc<SelectCallback<T>> = Rc::new(on_select);
    for option in options {
        let active = option.value == selected;
        let mut item = h_flex()
            .id(option.id.clone())
            .w(px(option.width))
            .h(px(26.))
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .text_size(font_px(12.5))
            .font_weight(if active {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgb(TEXT))
            .child(option.label.clone());
        if active {
            item = item.bg(rgb(WHITE)).shadow_sm();
        } else if enabled {
            item = item.hover(|s| s.bg(rgb(SEGMENTED_HOVER_BG)));
        }
        if enabled {
            let on_select = on_select.clone();
            let value = option.value;
            item = item
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| on_select(value, window, cx));
        }
        control = control.child(item);
    }
    control
}
