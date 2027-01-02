//! Soft rounded icon tile used beside settings rows and summary blocks.

use gpui_kit::*;

use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};

/// Neutral light-blue settings-row tile surface (matches the Web prototype).
const SETTINGS_TILE_BG: u32 = 0xF1F6FC;
/// Neutral icon tint inside settings-row tiles.
const SETTINGS_TILE_FG: u32 = 0x536177;

/// Generic soft icon tile with configurable size, radius and tint.
pub(crate) fn icon_tile(
    icon: UiIcon,
    tile_size: f32,
    icon_slot: IconSlot,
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
        .child(render_icon(icon, icon_slot).text_color(rgb(fg)))
}

/// Standard 34 px settings-row icon tile.
pub(crate) fn settings_icon_tile(icon: UiIcon) -> gpui_kit::Div {
    icon_tile(
        icon,
        34.,
        IconSlot::Toolbar,
        9.,
        SETTINGS_TILE_BG,
        SETTINGS_TILE_FG,
    )
}
