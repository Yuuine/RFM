//! Small coloured status dot used by sidebar, tab and status indicators.

use gpui_kit::*;

/// Small green status dot (sidebar connection item, pill, status bar).
pub(crate) fn dot(size: f32, color: u32) -> Div {
    div().size(px(size)).rounded_full().bg(rgb(color))
}
