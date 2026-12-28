//! Low-level shared UI primitives (spinners, icons, checkbox/radio, dots) and
//! compatibility re-exports of the reusable component layer in
//! [`crate::ui::components`].

use std::time::Duration;

use gpui_kit::component::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;

use super::palette::*;
use crate::ui::font_scale::font_px;

// Keep existing `crate::ui::widgets::*` imports working; new code should
// prefer `crate::ui::components::*`.
pub(crate) use crate::ui::components::{
    BtnKind, btn, btn_disabled, icon_btn, modal_layer, switch, yang_btn,
};

/// Duration of one full turn of the in-progress status icons.
const SPINNER_TURN: Duration = Duration::from_millis(900);

/// A status icon that rotates continuously (one turn every 0.9 s, capped at
/// 30 fps) for in-progress states: connecting / authenticating, reconnecting,
/// loading a directory and deleting rows. The caller passes a stable element
/// id so re-renders (including label changes such as 正在连接 → 正在认证) keep
/// the current angle instead of restarting. `with_animation` schedules frames
/// only while the element stays mounted and automatically renders a static
/// frame without requesting frames when reduced motion is enabled.
pub fn spinning_icon(id: impl Into<ElementId>, icon: Icon) -> impl IntoElement {
    icon.with_animation(
        id,
        Animation::new(SPINNER_TURN).repeat().with_max_fps(30.0),
        |icon, delta| icon.transform(Transformation::rotate(percentage(delta.clamp(0., 1.)))),
    )
}

/// Renders a two-colour glyph (main + accent SVG layers) as one sized box.
pub fn layered_glyph(icon: &crate::assets::LayeredIcon, size: f32) -> Div {
    div()
        .relative()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .child(icon.main.clone().size(px(size)))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(icon.accent.clone().size(px(size))),
        )
}

/// Stacked three-colour RFM application icon (used in window title bars).
pub(crate) fn app_icon_logo(size: f32) -> Div {
    let [blue, navy, white] = crate::assets::app_icon_layers();
    div()
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .child(blue.size(px(size)))
        .child(div().absolute().top_0().left_0().child(navy.size(px(size))))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(white.size(px(size))),
        )
}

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
                Icon::new(IconName::Check)
                    .size(px(11.))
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
