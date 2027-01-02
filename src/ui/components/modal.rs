//! Modal overlay layer and dialog card shells.

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::ui::style::palette::*;

/// Full-window modal layer: blocks every click behind it (`.occlude()`) and
/// centres its dialog. `dim` adds the #00000033 overlay.
pub(crate) fn modal_layer(id: impl Into<ElementId>, dim: bool) -> Stateful<Div> {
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

/// Standard centred dialog card shell (white, 18 px radius, border + shadow).
pub(crate) fn modal_card(width: f32) -> Div {
    v_flex()
        .w(px(width))
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(18.))
        .shadow_lg()
}
