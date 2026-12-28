//! Small shared UI pieces for the M1b screens (buttons, checkbox, radio, modal
//! cards) drawn with the RFM Light palette.

use std::time::Duration;

use gpui_kit::component::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::palette::*;
use crate::ui::font_scale::font_px;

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
        .rounded(px(10.))
        .occlude()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(font_px(13.))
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
            .border_color(rgb(BORDER))
            .text_color(rgb(TEXT))
            .hover(|s| s.bg(rgb(0xF2F7FC)))
            .active(|s| s.bg(rgb(0xE7F0F9))),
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

/// "阳印" text button: white surface, primary-coloured outline and text.
/// Low-emphasis companion to the filled (阴印) primary button, used for text
/// actions and links on the About & Updates / What's New pages.
pub fn yang_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    height: f32,
    pad_x: f32,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(height))
        .px(px(pad_x))
        .rounded(px(10.))
        .occlude()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(font_px(13.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(PRIMARY_BORDER))
        .text_color(rgb(PRIMARY))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .hover(|s| {
            s.bg(rgb(PRIMARY_SOFT))
                .border_color(rgb(PRIMARY_HOVER))
                .text_color(rgb(PRIMARY_HOVER))
        })
        .active(|s| {
            s.bg(rgb(0xD6E8FB))
                .border_color(rgb(PRIMARY_ACTIVE))
                .text_color(rgb(PRIMARY_ACTIVE))
        })
        .child(label)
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
        .rounded(px(10.))
        .occlude()
        .whitespace_nowrap()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .bg(rgb(DISABLED_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .text_color(rgb(TEXT_DISABLED))
        .text_size(font_px(14.))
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
        .rounded(px(9.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .hover(move |s| s.bg(rgb(hover_bg)))
        .child(icon.size(px(icon_size)).text_color(rgb(color)))
}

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

/// Mixes two `0xRRGGBB` colours by `t` (0.0 → `a`, 1.0 → `b`).
fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let from = ((a >> shift) & 0xFF) as f32;
        let to = ((b >> shift) & 0xFF) as f32;
        ((from + (to - from) * t).round().clamp(0., 255.) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Visual toggle switch (36×20 track, 16 px white knob, 2 px focus halo).
/// The surrounding settings row owns the click / keyboard handling; this
/// element only renders the current state and animates between off and on
/// (about 140 ms ease-out) when `checked` changes.
pub fn switch(id: &'static str, checked: bool, focused: bool) -> impl IntoElement {
    const TRACK_OFF: u32 = 0xD6D6D6;
    let (from_left, to_left) = if checked {
        (2.0_f32, 18.0_f32)
    } else {
        (18.0_f32, 2.0_f32)
    };
    let (from_bg, to_bg) = if checked {
        (TRACK_OFF, PRIMARY)
    } else {
        (PRIMARY, TRACK_OFF)
    };
    let track = div()
        .relative()
        .w(px(36.))
        .h(px(20.))
        .rounded_full()
        .with_animation(
            format!("switch-{id}-{checked}"),
            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
            move |track, delta| {
                let t = delta.clamp(0., 1.);
                track.bg(rgb(mix_rgb(from_bg, to_bg, t))).child(
                    div()
                        .absolute()
                        .left(px(from_left + (to_left - from_left) * t))
                        .top(px(2.))
                        .size(px(16.))
                        .rounded_full()
                        .bg(rgb(WHITE)),
                )
            },
        );
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(40.))
        .h(px(24.))
        .rounded_full()
        .when(focused, |el| {
            el.bg(rgb(PRIMARY_SOFT))
                .border_1()
                .border_color(rgb(PRIMARY))
        })
        .child(track)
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
