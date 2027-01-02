//! Shared white rounded surface cards.

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::ui::style::palette::*;

/// Standard white rounded card surface with a 1 px border and clipped content.
pub(crate) fn surface_card(id: impl Into<ElementId>) -> Stateful<Div> {
    v_flex()
        .id(id)
        .w_full()
        .rounded(px(14.))
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(BORDER))
        .shadow_sm()
        .overflow_hidden()
}
