//! Design checkbox: 13×13 rounded 3 box with an optional white check.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// Design checkbox: 13×13 rounded 3, #0067C0 with a white check when on,
/// 1 px #C8C8C8 outline when off. Attach `.on_click(...)` to toggle.
pub(crate) fn checkbox(
    id: impl Into<ElementId>,
    label: &'static str,
    checked: bool,
) -> Stateful<Div> {
    let box_el = if checked {
        div()
            .size(px(13.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .bg(rgb(PRIMARY))
            .child(
                render_icon(UiIcon::Check, IconSlot::Indicator)
                    .flex_shrink_0()
                    .text_color(rgb(WHITE)),
            )
    } else {
        div()
            .size(px(13.))
            .rounded(px(3.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(CHECKBOX_BORDER))
    };
    h_flex()
        .id(id)
        .items_center()
        .gap(px(8.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(box_el)
        .child(
            div()
                .text_size(font_px(13.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .child(label),
        )
}
