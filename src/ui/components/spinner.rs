//! Unified in-progress spinner: a rotating ring (270° arc).

use std::time::Duration;

use gpui_kit::component::{IconName, IconNamed};
use gpui_kit::*;

/// One full turn of the outer ring.
const SPINNER_TURN: Duration = Duration::from_millis(900);

/// Unified loading spinner: a rotating ring (270° arc). Use it for every
/// in-progress state (connecting, reconnecting, loading, searching, deleting,
/// checking updates).
///
/// The ring is driven by GPUI's timed SVG transformation, so the renderer
/// advances its rotation on the shared animation clock without rebuilding the
/// view or needing per-frame renders; the angle also stays continuous across
/// re-renders. Reduced motion keeps the static starting frame. `id` identifies
/// the element (stable across re-renders, e.g. `spinner-deleting-{index}`).
pub fn spinner(id: impl Into<ElementId>, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    let color = color.into();
    let ring = svg()
        .path(IconName::LoaderCircle.path())
        .flex_shrink_0()
        .size(px(size))
        .text_color(color)
        .with_timed_transformation(
            TimedTransformation::rotation(SPINNER_TURN, Transformation::default())
                .with_max_fps(30.),
        );
    div().id(id).flex_shrink_0().size(px(size)).child(ring)
}
