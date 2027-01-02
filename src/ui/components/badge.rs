//! Small rounded status/metadata badge.

use gpui_kit::*;

use crate::ui::style::font_scale::font_px;

/// Renders a compact status badge (e.g. 当前版本 / 预发布 / 标签).
pub(crate) fn badge(label: impl Into<SharedString>, fg: u32, bg: u32, border: u32) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(22.))
        .px(px(8.))
        .rounded_full()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border))
        .text_size(font_px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .whitespace_nowrap()
        .child(label.into())
}
