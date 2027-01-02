//! Button styles: primary/secondary/danger filled buttons, neutral secondary
//! buttons, disabled buttons and square icon buttons.

use gpui_kit::*;

use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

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
        .rounded(px(8.))
        .occlude()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(font_px(13.))
        .font_weight(FontWeight::MEDIUM)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(label);
    match kind {
        BtnKind::Primary => base
            .bg(rgb(PRIMARY))
            .text_color(rgb(WHITE))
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
            .hover(|s| s.bg(rgb(DANGER_HOVER)))
            .active(|s| s.bg(rgb(DANGER_ACTIVE))),
        BtnKind::DangerOutline => base
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(DANGER_BORDER))
            .text_color(rgb(DANGER))
            .hover(|s| s.bg(rgb(DANGER_BG)))
            .active(|s| s.bg(rgb(0xFBD5D9))),
    }
}

/// Secondary neutral button (white surface, hairline outline, medium label):
/// used for update actions, What's New and modal footer buttons.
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
        .rounded(px(8.))
        .occlude()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(font_px(13.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(BORDER))
        .text_color(rgb(TEXT))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .hover(|s| s.bg(rgb(0xF2F7FC)))
        .active(|s| s.bg(rgb(0xE7F0F9)))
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
        .rounded(px(8.))
        .occlude()
        .whitespace_nowrap()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .bg(rgb(DISABLED_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .text_color(rgb(TEXT_DISABLED))
        .text_size(font_px(13.))
        .child(label.into())
}

/// Square icon-only button (e.g. "…", close X). No click handler attached.
pub fn icon_btn(
    id: impl Into<ElementId>,
    icon: UiIcon,
    hit_size: f32,
    icon_slot: IconSlot,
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
        .child(render_icon(icon, icon_slot).text_color(rgb(color)))
}
