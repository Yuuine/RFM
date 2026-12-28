//! Animated toggle switch visual (36×20 track, 16 px knob, focus halo).

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::palette::*;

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
