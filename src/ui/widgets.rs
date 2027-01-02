//! Low-level shared UI primitives (icons, checkbox/radio, dots) and
//! compatibility re-exports of the reusable component layer in
//! [`crate::ui::components`].

use gpui_kit::component::h_flex;
use gpui_kit::*;

use super::palette::*;
use crate::ui::font_scale::font_px;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};

// Keep existing `crate::ui::widgets::*` imports working; new code should
// prefer `crate::ui::components::*`.
pub(crate) use crate::ui::components::{
    BtnKind, btn, btn_disabled, icon_btn, modal_layer, spinner, switch, yang_btn,
};

/// Design checkbox: 13×13 rounded 3, #0067C0 with a white check when on,
/// 1 px #C8C8C8 outline when off. Attach `.on_click(...)` to toggle.
pub fn checkbox(id: impl Into<ElementId>, label: &'static str, checked: bool) -> Stateful<Div> {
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

/// Design radio button: 14 px circle, 4 px #0067C0 ring when selected,
/// 2 px grey outline when not. Attach `.on_click(...)` to select.
pub fn radio(id: impl Into<ElementId>, label: &'static str, selected: bool) -> Stateful<Div> {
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

/// Small green status dot (sidebar connection item, pill, status bar).
pub fn dot(size: f32, color: u32) -> Div {
    div().size(px(size)).rounded_full().bg(rgb(color))
}
