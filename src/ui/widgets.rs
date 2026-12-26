//! Small shared UI pieces for the M1b screens (buttons, checkbox, radio, modal
//! cards) drawn with the RFM Light palette so they match `docs/design/*.png`.

use gpui_kit::component::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;

use super::palette::*;

/// Visual variant of a text button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnKind {
    /// Accent-filled main action (blue #0067C0, white text).
    Primary,
    /// White button with a 1 px #D2D2D2 outline.
    Secondary,
    /// Red filled destructive action.
    Danger,
    /// White button with red outline and red text (06b "更新指纹并继续").
    DangerOutline,
}

/// Builds a labelled button (height and horizontal padding in px). Attach
/// `.on_click(...)` for enabled buttons; use [`btn_disabled`] otherwise.
pub fn btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: BtnKind,
    height: f32,
    pad_x: f32,
) -> Stateful<Div> {
    let label = label.into();
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(height))
        .px(px(pad_x))
        .rounded(px(4.))
        .occlude()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(px(14.))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(label);
    match kind {
        BtnKind::Primary => base
            .bg(rgb(PRIMARY))
            .text_color(rgb(WHITE))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
            .active(|s| s.bg(rgb(PRIMARY_ACTIVE))),
        BtnKind::Secondary => base
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(INPUT_BORDER))
            .text_color(rgb(TEXT))
            .hover(|s| s.bg(rgb(0xF7F7F7)))
            .active(|s| s.bg(rgb(0xF0F0F0))),
        BtnKind::Danger => base
            .bg(rgb(DANGER))
            .text_color(rgb(WHITE))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(DANGER_HOVER)))
            .active(|s| s.bg(rgb(DANGER_ACTIVE))),
        BtnKind::DangerOutline => base
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(DANGER_BORDER))
            .text_color(rgb(DANGER))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(DANGER_BG)))
            .active(|s| s.bg(rgb(0xFBD5D9))),
    }
}

/// Disabled button look (muted surface, grey text, not clickable).
pub fn btn_disabled(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    height: f32,
    pad_x: f32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(height))
        .px(px(pad_x))
        .rounded(px(4.))
        .occlude()
        .whitespace_nowrap()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .bg(rgb(DISABLED_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .text_color(rgb(TEXT_DISABLED))
        .text_size(px(14.))
        .child(label.into())
}

/// Square icon-only button (e.g. "…", close X). No click handler attached.
pub fn icon_btn(
    id: impl Into<ElementId>,
    icon: Icon,
    hit_size: f32,
    icon_size: f32,
    color: u32,
    hover_bg: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(hit_size))
        .rounded(px(4.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .hover(move |s| s.bg(rgb(hover_bg)))
        .child(icon.size(px(icon_size)).text_color(rgb(color)))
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
                .text_size(px(13.))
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
                .text_size(px(14.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .child(label),
        )
}

/// Full-window modal layer: blocks every click behind it (`.occlude()`) and
/// centres its dialog. `dim` adds the #00000033 overlay.
pub fn modal_layer(id: impl Into<ElementId>, dim: bool) -> Stateful<Div> {
    let layer = div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center();
    if dim { layer.bg(rgba(OVERLAY)) } else { layer }
}

/// Small green status dot (sidebar connection item, pill, status bar).
pub fn dot(size: f32, color: u32) -> Div {
    div().size(px(size)).rounded_full().bg(rgb(color))
}
