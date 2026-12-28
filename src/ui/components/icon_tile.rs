//! Soft rounded icon tile used beside settings rows and summary blocks.

use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::assets::ExtraIcon;
use crate::ui::palette::*;

/// Generic soft icon tile with configurable size, radius and tint.
pub(crate) fn icon_tile(
    icon: ExtraIcon,
    tile_size: f32,
    icon_size: f32,
    radius: f32,
    bg: u32,
    fg: u32,
) -> gpui_kit::Div {
    div()
        .size(px(tile_size))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(rgb(bg))
        .child(Icon::new(icon).size(px(icon_size)).text_color(rgb(fg)))
}

/// Standard 34 px settings-row icon tile.
pub(crate) fn settings_icon_tile(icon: ExtraIcon) -> gpui_kit::Div {
    icon_tile(icon, 34., 17., 10., PRIMARY_SOFT, PRIMARY)
}
