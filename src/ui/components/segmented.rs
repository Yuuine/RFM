//! Light gray-blue segmented control with an animated white selected pill.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

type SelectCallback<T> = dyn Fn(T, &mut Window, &mut App) + 'static;

/// Inner padding of the track around the options.
const SEGMENTED_PADDING: f32 = 2.0;
/// Horizontal gap between adjacent options.
const SEGMENTED_GAP: f32 = 2.0;
/// Height of the selected pill and of each option.
const SEGMENTED_HEIGHT: f32 = 24.0;
/// Gap between an option's leading icon and its label.
const SEGMENTED_ICON_GAP: f32 = 5.0;

/// One option in a [`segmented_control`].
pub(crate) struct SegmentedOption<T> {
    /// Caller-provided stable element id for the option button.
    pub(crate) id: String,
    /// Value reported through the selection callback.
    pub(crate) value: T,
    /// Visible label.
    pub(crate) label: SharedString,
    /// Fixed option width in logical pixels.
    pub(crate) width: f32,
    /// Optional leading glyph (used by the drawer 传输/日志 tabs).
    pub(crate) icon: Option<UiIcon>,
}

/// Left offset and width of the selected pill inside the track.
fn selected_pill_geometry<T: Copy + PartialEq>(
    options: &[SegmentedOption<T>],
    selected: T,
) -> Option<(f32, f32)> {
    let mut left = SEGMENTED_PADDING;
    for option in options {
        if option.value == selected {
            return Some((left, option.width));
        }
        left += option.width + SEGMENTED_GAP;
    }
    None
}

/// Renders a segmented control with an active-ink label (settings pages).
pub(crate) fn segmented_control<T: Copy + PartialEq + 'static>(
    options: &[SegmentedOption<T>],
    selected: T,
    enabled: bool,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    segmented_control_colored(options, selected, enabled, TEXT, on_select)
}

/// Renders a segmented control with a caller-provided selected-label colour
/// (used by the blue-active drawer tabs).
pub(crate) fn segmented_control_colored<T: Copy + PartialEq + 'static>(
    options: &[SegmentedOption<T>],
    selected: T,
    enabled: bool,
    active_color: u32,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let mut control = h_flex()
        .relative()
        .items_center()
        .gap(px(SEGMENTED_GAP))
        .p(px(SEGMENTED_PADDING))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(SEGMENTED_TRACK_BG))
        .flex_shrink_0();
    if let (Some((left, width)), Some(first)) =
        (selected_pill_geometry(options, selected), options.first())
    {
        let mut pill = div()
            .absolute()
            .top(px(SEGMENTED_PADDING))
            .h(px(SEGMENTED_HEIGHT))
            .w(px(width))
            .rounded(px(6.))
            .bg(rgb(WHITE))
            .shadow_sm();
        if !enabled {
            pill = pill.opacity(0.55);
        }
        let animation = SpringAnimation::new(SpringConfig::new(3000.0, 110.0, 1.0))
            .to(Pixels::from(left))
            .with_epsilon(0.05);
        control = control.child(pill.with_spring(
            format!("segmented-pill-{}", first.id),
            animation,
            |pill, left| pill.left(left),
        ));
    }
    let on_select: Rc<SelectCallback<T>> = Rc::new(on_select);
    for option in options {
        let active = option.value == selected;
        let fg = if !enabled {
            TEXT_DISABLED
        } else if active {
            active_color
        } else {
            TEXT_SECONDARY
        };
        let mut item = h_flex()
            .id(option.id.clone())
            .w(px(option.width))
            .h(px(SEGMENTED_HEIGHT))
            .items_center()
            .justify_center()
            .gap(px(SEGMENTED_ICON_GAP))
            .rounded(px(6.))
            .text_size(font_px(13.))
            .font_weight(if active {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(rgb(fg));
        if let Some(icon) = option.icon {
            item = item.child(
                render_icon(icon, IconSlot::Inline)
                    .flex_shrink_0()
                    .text_color(rgb(fg)),
            );
        }
        item = item.child(option.label.clone());
        if !active && enabled {
            item = item.hover(|s| s.text_color(rgb(TEXT)));
        }
        if enabled {
            let on_select = on_select.clone();
            let value = option.value;
            item = item
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| on_select(value, window, cx));
        }
        control = control.child(item);
    }
    control
}

#[cfg(test)]
mod tests {
    use super::{SegmentedOption, selected_pill_geometry};

    fn option(id: &str, value: u8, width: f32) -> SegmentedOption<u8> {
        SegmentedOption {
            id: id.to_string(),
            value,
            label: id.into(),
            width,
            icon: None,
        }
    }

    #[test]
    fn selected_pill_tracks_option_widths_and_gaps() {
        let two = [option("a", 0, 58.), option("b", 1, 58.)];
        assert_eq!(selected_pill_geometry(&two, 0), Some((2.0, 58.0)));
        assert_eq!(selected_pill_geometry(&two, 1), Some((62.0, 58.0)));

        let five: Vec<_> = (0..5).map(|i| option("x", i, 44.)).collect();
        assert_eq!(selected_pill_geometry(&five, 0), Some((2.0, 44.0)));
        assert_eq!(selected_pill_geometry(&five, 3), Some((140.0, 44.0)));
        assert_eq!(selected_pill_geometry(&five, 4), Some((186.0, 44.0)));
    }

    #[test]
    fn selected_pill_is_absent_when_value_is_missing() {
        let options = [option("a", 0, 58.)];
        assert_eq!(selected_pill_geometry(&options, 9), None);
        assert_eq!(selected_pill_geometry::<u8>(&[], 0), None);
    }
}
