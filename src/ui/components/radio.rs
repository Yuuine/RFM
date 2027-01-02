//! Design radio button: a 14 px circle with a selected primary ring.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// Design radio button: 14 px circle, 4 px #0067C0 ring when selected,
/// 2 px grey outline when not. Attach `.on_click(...)` to select.
pub(crate) fn radio(
    id: impl Into<ElementId>,
    label: &'static str,
    selected: bool,
) -> Stateful<Div> {
    let circle = if selected {
        div()
            .size(px(14.))
            .rounded_full()
            .bg(rgb(WHITE))
            .border_4()
            .border_color(rgb(PRIMARY))
    } else {
        div()
            .size(px(14.))
            .rounded_full()
            .bg(rgb(WHITE))
            .border_2()
            .border_color(rgb(0x8A8A8A))
    };
    h_flex()
        .id(id)
        .items_center()
        .gap(px(8.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(circle)
        .child(
            div()
                .text_size(font_px(14.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .child(label),
        )
}
